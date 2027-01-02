#[cfg(windows)]
use crate::shell;
use crate::{
    Desktop, Engine, settings,
    state::{EngineFailure, EnginePhase},
};
use eframe::egui;
use std::{
    sync::mpsc::TryRecvError,
    sync::{Arc, Mutex, mpsc},
    thread,
    time::Duration,
};

fn window_icon() -> Option<egui::IconData> {
    let image = image::load_from_memory(include_bytes!("../../assets/icon/tianruo-ocr-256.png"))
        .ok()?
        .into_rgba8();
    let (width, height) = image.dimensions();
    Some(egui::IconData {
        rgba: image.into_raw(),
        width,
        height,
    })
}

pub(crate) fn run() -> eframe::Result {
    let capture_available = if cfg!(windows) {
        match tianruo_windows_platform::set_per_monitor_v2_dpi_awareness() {
            Ok(()) => true,
            Err(_) => tianruo_windows_platform::dpi_awareness_is_per_monitor_v2(),
        }
    } else {
        false
    };
    let mut viewport = egui::ViewportBuilder::default()
        .with_drag_and_drop(true)
        .with_inner_size(crate::theme::WINDOW_DEFAULT)
        .with_min_inner_size(crate::theme::WINDOW_MIN);
    if let Some(icon) = window_icon() {
        viewport = viewport.with_icon(std::sync::Arc::new(icon));
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "天若 OCR",
        options,
        Box::new(move |cc| {
            crate::theme::apply(&cc.egui_ctx);
            Ok(Box::new(Desktop::start(capture_available)))
        }),
    )
}

impl Desktop {
    pub(crate) fn start(capture_available: bool) -> Self {
        let mut app = Self {
            capture_available,
            phase: EnginePhase::Loading,
            ..Default::default()
        };
        app.accept_settings_report(settings::Settings::load_report());
        #[cfg(not(test))]
        {
            app.translate_secret = tianruo_windows_platform::credentials::load_secret(
                tianruo_windows_platform::credentials::TRANSLATE_TARGET,
            )
            .ok()
            .flatten();
        }
        #[cfg(windows)]
        {
            app.shell = shell::Shell::start();
            #[cfg(not(test))]
            app.begin_update_check();
        }
        app.reload_engine(Engine::load);
        app
    }

    #[cfg(test)]
    pub(crate) fn from_engine(
        capture_available: bool,
        engine: Result<Engine, Box<dyn std::error::Error>>,
    ) -> Self {
        let mut app = Self {
            capture_available,
            phase: EnginePhase::Loading,
            ..Default::default()
        };
        match engine {
            Ok(engine) => {
                assert!(app.phase.transition_to(EnginePhase::Ready));
                app.engine = Some(engine);
            }
            Err(error) => app.engine_failed(EngineFailure::LoadFailed {
                detail: error.to_string(),
            }),
        }
        app
    }
    pub(crate) fn reload_engine(
        &mut self,
        load: impl FnOnce(&settings::Settings) -> Result<Engine, EngineFailure> + Send + 'static,
    ) {
        self.reload_engine_with_spawn(load, |job| {
            thread::Builder::new()
                .name("tianruo-engine".into())
                .spawn(job)
                .map(|_| ())
        });
    }
    pub(crate) fn reload_engine_with_spawn(
        &mut self,
        load: impl FnOnce(&settings::Settings) -> Result<Engine, EngineFailure> + Send + 'static,
        spawn: impl FnOnce(Box<dyn FnOnce() + Send>) -> std::io::Result<()>,
    ) {
        if self.engine_load.is_some() {
            return;
        }
        let next = if matches!(self.phase, EnginePhase::Loading) {
            EnginePhase::Loading
        } else {
            EnginePhase::Reloading
        };
        if !self.phase.transition_to(next) {
            return;
        }
        self.cancel_ocr();
        self.last_completion = None;
        self.detail_open = false;
        let settings = self.settings.clone();
        let (tx, result) = mpsc::channel();
        // 移交槽保留旧 worker 所有权：spawn 失败时取回；成功后只在后台 shutdown/join。
        // 旧推理真正退出后才调用 load 创建新 worker，UI 从不等待 join。
        let retiring = Arc::new(Mutex::new(self.engine.take()));
        let background = Arc::clone(&retiring);
        match spawn(Box::new(move || {
            let previous = background
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take();
            if let Some(engine) = previous
                && let Err(panic) = engine.worker.shutdown()
            {
                let detail = panic
                    .downcast_ref::<&str>()
                    .copied()
                    .or_else(|| panic.downcast_ref::<String>().map(String::as_str))
                    .unwrap_or("未提供详情");
                let _ = tx.send(Err(EngineFailure::LoadFailed {
                    detail: format!("旧识别线程退出失败：{detail}"),
                }));
                return;
            }
            let _ = tx.send(load(&settings));
        })) {
            Ok(_) => self.engine_load = Some(result),
            Err(error) => {
                self.engine = retiring
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .take();
                self.engine_failed(EngineFailure::LoadFailed {
                    detail: format!("无法启动初始化线程：{error}"),
                });
            }
        }
    }
    pub(crate) fn poll_engine(&mut self, ctx: &egui::Context) {
        let Some(result) = &self.engine_load else {
            return;
        };
        if self.pending.is_none() {
            self.queued_drop = None;
        }
        match result.try_recv() {
            Ok(Ok(engine)) => {
                self.engine_load = None;
                if !self.phase.transition_to(EnginePhase::Ready) {
                    return;
                }
                self.engine = Some(engine);
                if let Some(path) = self.queued_drop.take() {
                    self.decode_image(&path);
                }
                #[cfg(windows)]
                if self.can_capture() {
                    self.shell.enable_hotkey();
                }
            }
            Ok(Err(error)) => self.engine_failed(error),
            Err(TryRecvError::Disconnected) => self.engine_failed(EngineFailure::LoadFailed {
                detail: "初始化线程已停止".into(),
            }),
            Err(TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(50)),
        }
    }
    pub(crate) fn engine_failed(&mut self, failure: EngineFailure) {
        if !self.phase.transition_to(EnginePhase::Failed(failure)) {
            return;
        }
        self.engine_load = None;
        self.queued_drop = None;
        self.pending = None;
        self.decoding = None;
        self.recognizing = false;
        self.progress_percent = None;
        self.retry_image = None;
        self.retry_path = None;
        if self.table_request.take().is_some() {
            self.table_pending_path = None;
            self.table_error = Some("OCR 引擎加载失败，无法识别表格".into());
        }
    }
    pub(crate) fn worker_stopped(&mut self, detail: &str) {
        if !self.phase.worker_stopped(detail) {
            return;
        }
        // 保留故障资源到下一次后台重载，不能把非阻塞 Drop 当作线程退出。
        self.pending = None;
        self.decoding = None;
        self.queued_drop = None;
        self.recognizing = false;
        self.progress_percent = None;
        self.retry_image = None;
        self.retry_path = None;
        if self.table_request.take().is_some() {
            self.table_pending_path = None;
            self.table_error = Some(format!("表格识别线程已停止：{detail}"));
        }
    }
}
