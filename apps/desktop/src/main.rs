#![cfg_attr(
    all(target_os = "windows", not(debug_assertions), not(test)),
    windows_subsystem = "windows"
)]

mod capture;
mod editor;
mod history;
mod image_load;
mod legacy_config;
mod panels;
mod settings;
#[cfg(any(windows, test))]
mod shell;
mod state;
mod theme;
mod widgets;

use eframe::egui;
use history::{HistoryAction, HistoryEntry};
use state::{
    CompletionView, EngineFailure, EnginePhase, FeedbackInput, FeedbackModel, OutcomeKind,
};
use std::{
    collections::VecDeque,
    env,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver, TryRecvError},
    },
    thread,
    time::{Duration, Instant},
};
use tianruo_core::{
    Generation, ImageInput, OcrCompletion, OcrEvent, OcrMetrics, OcrOptions, OcrRequest, OcrWorker,
};
use tianruo_paddle_ocr::{ModelSize, PaddleOcr, read_image};

fn main() -> eframe::Result {
    let capture_available = if cfg!(windows) {
        match tianruo_windows_platform::set_per_monitor_v2_dpi_awareness() {
            Ok(()) => true,
            Err(_) => tianruo_windows_platform::dpi_awareness_is_per_monitor_v2(),
        }
    } else {
        false
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_drag_and_drop(true)
            // 尺寸为逻辑点，egui 会按 pixels_per_point 放大，无需手工乘 DPI。
            .with_inner_size(theme::WINDOW_DEFAULT)
            .with_min_inner_size(theme::WINDOW_MIN),
        ..Default::default()
    };
    eframe::run_native(
        "天若 OCR",
        options,
        Box::new(move |cc| {
            // 创建窗口时注入一次，确保第一帧即使用浅色主题。
            theme::apply(&cc.egui_ctx);
            Ok(Box::new(Desktop::start(capture_available)))
        }),
    )
}

struct Engine {
    size: ModelSize,
    threads: usize,
    options: OcrOptions,
    worker: OcrWorker,
}

fn check_model_files(
    root: &Path,
    size: ModelSize,
    orientation: Option<&Path>,
) -> Result<(), EngineFailure> {
    let detector = PathBuf::from(size.directory_name("det"));
    let recognizer = PathBuf::from(size.directory_name("rec"));
    let mut required = vec![
        detector.join("inference.onnx"),
        recognizer.join("inference.onnx"),
        recognizer.join("inference.yml"),
    ];
    if let Some(path) = orientation {
        // 方向模型来自独立配置，按原工作目录解析，避免重复拼接模型根目录。
        required.push(if path.is_absolute() {
            path.to_owned()
        } else {
            env::current_dir()
                .map_err(|error| EngineFailure::LoadFailed {
                    detail: error.to_string(),
                })?
                .join(path)
        });
    }
    EngineFailure::check_files(root, &required, Path::is_file).map_err(|failure| {
        if let EngineFailure::ModelMissing { root, missing } = failure {
            EngineFailure::ModelMissing {
                missing: missing.into_iter().map(|path| root.join(path)).collect(),
                root,
            }
        } else {
            failure
        }
    })
}

impl Engine {
    fn load(settings: &settings::Settings) -> Result<Self, EngineFailure> {
        let (size, root) = EngineFailure::from_load_result(settings.model())?;
        let orientation = env::var_os("TIANRUO_TEXTLINE_ORIENTATION_MODEL").map(PathBuf::from);
        check_model_files(&root, size, orientation.as_deref())?;
        // 分类来自明确调用阶段，不能从错误文字猜测运行库与模型错误。
        tianruo_paddle_ocr::initialize_runtime().map_err(EngineFailure::runtime)?;
        let backend = EngineFailure::from_load_result(PaddleOcr::load_with_orientation(
            root,
            size,
            settings.cpu_threads,
            orientation.as_deref(),
        ))?;
        Ok(Self {
            size,
            threads: settings.cpu_threads,
            options: backend.options(),
            worker: EngineFailure::from_load_result(OcrWorker::spawn(backend))?,
        })
    }
}

struct Desktop {
    #[cfg(windows)]
    shell: shell::Shell,
    phase: EnginePhase,
    engine: Option<Engine>,
    engine_load: Option<Receiver<Result<Engine, EngineFailure>>>,
    queued_drop: Option<PathBuf>,
    loader: Option<image_load::Loader>,
    decoding: Option<Receiver<Result<ImageInput, String>>>,
    capture: capture::Capture,
    capture_available: bool,
    generation: u64,
    pending: Option<Generation>,
    text: String,
    reset_editor: bool,
    history: VecDeque<HistoryEntry>,
    show_history: bool,
    hovering_files: bool,
    editor_open: bool,
    search: editor::Search,
    settings: settings::Settings,
    layer: state::Layer,
    settings_draft: settings::Settings,
    settings_errors: Vec<settings::FieldError>,
    #[cfg(test)]
    settings_save_path: Option<PathBuf>,
    toast: widgets::ToastState,
    settings_status: Option<String>,
    legacy_path: String,
    legacy_preview: legacy_config::Preview,
    last_completion: Option<CompletionView>,
    progress_percent: Option<f32>,
    recognizing: bool,
    retry_image: Option<ImageInput>,
    retry_path: Option<PathBuf>,
    detail_open: bool,
    operation_alerts: Vec<state::AlertModel>,
    dismissed_warnings: Vec<String>,
}

impl Default for Desktop {
    fn default() -> Self {
        Self {
            #[cfg(windows)]
            shell: shell::Shell::default(),
            phase: EnginePhase::Failed(EngineFailure::LoadFailed {
                detail: String::new(),
            }),
            engine: None,
            engine_load: None,
            queued_drop: None,
            loader: None,
            decoding: None,
            capture: capture::Capture::default(),
            capture_available: false,
            generation: 0,
            pending: None,
            text: String::new(),
            reset_editor: false,
            history: VecDeque::new(),
            show_history: false,
            hovering_files: false,
            editor_open: false,
            search: editor::Search::default(),
            settings: settings::Settings::default(),
            layer: state::Layer::None,
            settings_draft: settings::Settings::default(),
            settings_errors: Vec::new(),
            #[cfg(test)]
            settings_save_path: None,
            toast: widgets::ToastState::default(),
            settings_status: None,
            legacy_path: String::new(),
            legacy_preview: legacy_config::Preview::default(),
            last_completion: None,
            progress_percent: None,
            recognizing: false,
            retry_image: None,
            retry_path: None,
            detail_open: false,
            operation_alerts: Vec::new(),
            dismissed_warnings: Vec::new(),
        }
    }
}

impl Desktop {
    fn start(capture_available: bool) -> Self {
        let mut app = Self {
            capture_available,
            phase: EnginePhase::Loading,
            ..Default::default()
        };
        app.accept_settings_report(settings::Settings::load_report());
        #[cfg(windows)]
        {
            app.shell = shell::Shell::start();
        }
        app.reload_engine(Engine::load);
        app
    }

    #[cfg(test)]
    fn from_engine(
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

    fn reload_engine(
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

    fn reload_engine_with_spawn(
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

    fn poll_engine(&mut self, ctx: &egui::Context) {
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

    fn engine_failed(&mut self, failure: EngineFailure) {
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
    }

    fn worker_stopped(&mut self, detail: &str) {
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
    }

    fn can_capture(&self) -> bool {
        self.capture_available
            && matches!(self.phase, EnginePhase::Ready)
            && self.engine.is_some()
            && matches!(self.capture, capture::Capture::Idle)
    }

    fn start_capture(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        if self.layer != state::Layer::None {
            return;
        }
        if !self.can_capture() {
            return;
        }
        self.cancel_ocr();
        match capture::Capture::start(ctx, frame) {
            Ok(capture) => {
                self.capture = capture;
                self.last_completion = None;
            }
            Err(error) => self.operation_failed(format!("截图失败：{error}")),
        }
    }

    fn begin_request(&mut self) {
        self.cancel_ocr();
        self.generation += 1;
        self.pending = Some(Generation(self.generation));
        self.last_completion = None;
        self.detail_open = false;
    }

    /// 取消只清当前请求，已有文本与历史保持原样。
    fn cancel_ocr(&mut self) {
        if let (Some(engine), Some(generation)) = (&self.engine, self.pending) {
            engine.worker.cancel(generation);
        }
        self.pending = None;
        self.decoding = None;
        self.queued_drop = None;
        self.progress_percent = None;
        self.recognizing = false;
        self.retry_image = None;
        self.retry_path = None;
        self.last_completion = Some(CompletionView::from_completion(Err(
            &tianruo_core::OcrError::Cancelled,
        )));
    }

    fn drop_image(&mut self, path: &Path) {
        if matches!(self.phase, EnginePhase::Failed(_)) {
            return;
        }
        self.begin_request();
        self.retry_path = Some(path.to_owned());
        if matches!(self.phase, EnginePhase::Loading | EnginePhase::Reloading) {
            self.queued_drop = Some(path.to_owned());
            return;
        }
        self.decode_image(path);
    }

    /// 图片入口复用拖入文件的读取和请求代次处理。
    fn pick_image(&mut self) {
        self.on_pick_image(tianruo_windows_platform::pick_image_file(None));
    }

    /// 取消选择不修改已有内容；选择失败使用现有错误反馈。
    fn on_pick_image(&mut self, result: Result<Option<PathBuf>, tianruo_core::OcrError>) {
        match result {
            Ok(Some(path)) => self.drop_image(&path),
            Ok(None) => {}
            Err(error) => self.operation_failed(format!("无法选择图片：{error}")),
        }
    }

    /// 截图提示沿用托盘热键信息，按钮的可查询名称保持固定。
    fn capture_tooltip(&self) -> String {
        #[cfg(windows)]
        {
            self.shell.capture_label()
        }
        #[cfg(not(windows))]
        {
            "截图识别（仅 Windows）".into()
        }
    }

    /// 每帧供头部和反馈区共用的快照，所有阶段和完成分类仍来自 state。
    fn feedback_model(&self) -> FeedbackModel {
        let mut warnings = Vec::new();
        #[cfg(windows)]
        {
            warnings.extend(self.shell.warnings.iter().cloned());
            if !self.capture_available {
                warnings.push(state::DPI_WARNING.into());
            }
        }
        warnings.retain(|warning| !self.dismissed_warnings.contains(warning));
        let size = self.engine.as_ref().map_or_else(
            || self.settings.model().ok().map(|value| value.0),
            |engine| Some(engine.size),
        );
        let tier = match size {
            Some(ModelSize::Tiny) => "轻量 tiny",
            Some(ModelSize::Small) => "均衡 small",
            Some(ModelSize::Medium) => "精准 medium",
            None => "未配置",
        };
        let mut model = FeedbackModel::derive(&FeedbackInput {
            phase: &self.phase,
            recognizing: self.pending.is_some() && self.recognizing,
            reading_image: self.pending.is_some() && self.decoding.is_some(),
            cancellation_supported: true,
            last_completion: self.last_completion.as_ref(),
            warnings: &warnings,
            model_name: "PP-OCRv6",
            model_tier: tier,
            threads: self
                .engine
                .as_ref()
                .map_or(self.settings.cpu_threads, |engine| engine.threads),
            capture_available: self.capture_available,
            has_text: !self.text.is_empty(),
            progress_percent: self.progress_percent,
        });
        if self.retry_image.is_none() && self.retry_path.is_none() {
            for alert in &mut model.alerts {
                alert
                    .actions
                    .retain(|action| *action != state::AlertAction::RetryRequest);
            }
        }
        model.alerts.extend(self.operation_alerts.iter().cloned());
        if let Some(path) = &self.queued_drop {
            model.alerts.push(state::AlertModel {
                severity: state::AlertSeverity::Info,
                title: None,
                body: format!("模型加载完成后自动识别：{}", path.display()),
                mono_paths: Vec::new(),
                actions: Vec::new(),
                dismissible: false,
            });
        }
        model
    }

    fn operation_failed(&mut self, message: String) {
        self.operation_alerts.push(state::AlertModel {
            severity: state::AlertSeverity::Danger,
            title: None,
            body: message,
            mono_paths: Vec::new(),
            actions: Vec::new(),
            dismissible: true,
        });
    }

    fn handle_feedback_action(
        &mut self,
        action: Option<panels::feedback::FeedbackAction>,
        model: &FeedbackModel,
    ) {
        use panels::feedback::FeedbackAction;
        match action {
            Some(FeedbackAction::RetryLoad) => self.reload_engine(Engine::load),
            Some(FeedbackAction::CancelRecognition) => self.cancel_ocr(),
            Some(FeedbackAction::RetryRequest) => {
                if let Some(image) = self.retry_image.take() {
                    self.begin_request();
                    self.submit_image(image);
                } else if let Some(path) = self.retry_path.clone() {
                    self.drop_image(&path);
                }
            }
            Some(FeedbackAction::RevealModelDir) => {
                let root = match &self.phase {
                    EnginePhase::Failed(EngineFailure::ModelMissing { root, .. }) => {
                        Ok(root.clone())
                    }
                    _ => self.settings.model().map(|(_, root)| root),
                };
                match root {
                    Ok(root) => self
                        .accept_reveal_result(tianruo_windows_platform::reveal_in_explorer(&root)),
                    Err(error) => self.operation_failed(format!("无法检查模型目录：{error}")),
                }
            }
            Some(FeedbackAction::Dismiss(index)) => {
                let Some(alert) = model.alerts.get(index).filter(|alert| alert.dismissible) else {
                    return;
                };
                if let Some(index) = self
                    .operation_alerts
                    .iter()
                    .position(|candidate| candidate == alert)
                {
                    self.operation_alerts.remove(index);
                } else if self
                    .last_completion
                    .as_ref()
                    .and_then(|view| view.alert(!self.text.is_empty()))
                    .is_some_and(|mut candidate| {
                        if self.retry_image.is_none() && self.retry_path.is_none() {
                            candidate.actions.clear();
                        }
                        candidate == *alert
                    })
                {
                    self.last_completion = None;
                } else {
                    self.dismissed_warnings.push(alert.body.clone());
                }
            }
            None => {}
        }
    }

    fn accept_reveal_result(&mut self, result: Result<(), tianruo_core::OcrError>) {
        if let Err(error) = result {
            self.operation_failed(format!("无法打开模型目录：{error}"));
        }
    }

    /// 所有复制入口复用同一回执，字符数按实际写入剪贴板的内容计算。
    fn copy_with_toast(&mut self, ctx: &egui::Context, text: &str) {
        ctx.copy_text(text.to_owned());
        self.toast.show_kind(
            widgets::ToastKind::Success,
            format!("已复制 {} 个字符", text.chars().count()),
        );
    }

    /// 所有主窗口动作集中接线，后续反馈、历史和模态只替换对应分支。
    fn handle_ui_action(
        &mut self,
        action: Option<panels::action_bar::Action>,
        ctx: &egui::Context,
        frame: &eframe::Frame,
    ) {
        use panels::action_bar::Action;
        match action {
            Some(Action::Capture) => self.start_capture(ctx, frame),
            Some(Action::PickImage) => self.pick_image(),
            Some(Action::CopyAll) => self.copy_with_toast(ctx, &self.text.clone()),
            Some(Action::CopyMerged) => {
                self.copy_with_toast(ctx, &tianruo_core::merge_lines(&self.text))
            }
            Some(Action::Merge) => self.merge_text(),
            Some(Action::Find) => self.search.open = !self.search.open,
            Some(Action::History) => self.toggle_history(),
            Some(Action::Settings) => self.open_settings(),
            None => {}
        }
    }

    fn decode_image(&mut self, path: &Path) {
        if self.loader.is_none() {
            match image_load::Loader::spawn(|path| read_image(path).map_err(|e| e.to_string())) {
                Ok(loader) => self.loader = Some(loader),
                Err(error) => {
                    self.pending = None;
                    self.last_completion = Some(CompletionView::from_read_error(format!(
                        "无法启动图片线程：{error}"
                    )));
                    return;
                }
            }
        }
        if let Some(loader) = &self.loader {
            self.decoding = Some(loader.submit(path));
        }
    }

    fn poll_image(&mut self, ctx: &egui::Context) {
        let Some(decoding) = &self.decoding else {
            return;
        };
        if self.pending.is_none() {
            self.decoding = None;
            return;
        }
        let result = match decoding.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(50));
                return;
            }
            Err(TryRecvError::Disconnected) => {
                self.loader = None;
                Err("图片线程已停止".into())
            }
        };
        self.decoding = None;
        match result {
            Ok(image) => self.submit_image(image),
            Err(error) => {
                self.pending = None;
                self.last_completion = Some(CompletionView::from_read_error(error));
            }
        }
    }

    fn submit_image(&mut self, image: ImageInput) {
        if !matches!(self.phase, EnginePhase::Ready) {
            return;
        }
        let (Some(engine), Some(generation)) = (&self.engine, self.pending) else {
            return;
        };
        // 只保留最近一次有效输入供失败重试；成功、取消与重载均释放。
        self.retry_image = ImageInput::new(
            image.width(),
            image.height(),
            image.stride(),
            image.format(),
            image.bytes().to_vec(),
        )
        .ok();
        self.recognizing = true;
        let request = OcrRequest {
            generation,
            image,
            options: engine.options,
        };
        if engine.worker.submit(request).is_err() {
            self.worker_stopped("提交识别请求时发现识别线程已停止");
        }
    }

    fn receive(&mut self, completion: OcrCompletion) -> Option<String> {
        if self.pending? != completion.generation {
            return None;
        }
        self.pending = None;
        self.recognizing = false;
        self.progress_percent = None;
        let view = CompletionView::from_completion(completion.result.as_ref());
        let kind = view.kind;
        self.last_completion = Some(view);
        if kind != OutcomeKind::Success {
            if kind == OutcomeKind::Cancelled {
                self.retry_image = None;
                self.retry_path = None;
            }
            return None;
        }
        let result = completion.result.ok()?;
        let mut text = result.text();
        let metrics = result.metrics;
        if self.settings.merge_lines {
            text = tianruo_core::merge_lines(&text);
        }
        self.retry_image = None;
        self.retry_path = None;
        self.search.reset();
        self.reset_editor = true;
        let text: Arc<str> = text.into();
        self.text = text.to_string();
        self.record_history(text, metrics);
        self.settings.auto_copy.then(|| {
            let mut copy = self.text.clone();
            if self.settings.append_newline {
                copy.push('\n');
            }
            copy
        })
    }

    /// 唯一历史写入口；队列从旧到新，时间只在接收有效结果时读取一次。
    /// 成功且非空、非取消、非过期的 receive 路径调用此签名。
    fn record_history(&mut self, text: Arc<str>, metrics: OcrMetrics) {
        self.history.push_back(HistoryEntry {
            text,
            metrics,
            at: Instant::now(),
            local: tianruo_windows_platform::local_now(),
        });
        self.trim_history();
    }

    /// 按当前设置及时丢弃最旧快照；logic 每帧与保存设置后均可幂等调用。
    fn trim_history(&mut self) {
        while self.history.len() > self.settings.history_limit {
            self.history.pop_front();
        }
    }

    fn toggle_history(&mut self) {
        if self.show_history {
            self.show_history = false;
        } else {
            self.close_layer();
            self.show_history = true;
        }
    }

    /// 显示顺序最新在前，取回动作时只在这里将下标反转一次。
    fn handle_history_action(&mut self, action: Option<HistoryAction>, ctx: &egui::Context) {
        match action {
            Some(HistoryAction::Copy(index)) => {
                if let Some(entry) = self.history.iter().rev().nth(index) {
                    let text = Arc::clone(&entry.text);
                    self.copy_with_toast(ctx, &text);
                }
            }
            Some(HistoryAction::Load(index)) => {
                if let Some(entry) = self.history.iter().rev().nth(index) {
                    self.text = entry.text.to_string();
                    self.pending = None;
                    self.recognizing = false;
                    self.progress_percent = None;
                    self.last_completion = None;
                    self.retry_image = None;
                    self.retry_path = None;
                    self.search = editor::Search::default();
                    self.reset_editor = true;
                    self.editor_open = true;
                    self.toast.show("已载入编辑");
                }
            }
            Some(HistoryAction::Clear) => {
                self.history.clear();
                self.toast.show("已清空历史");
            }
            Some(HistoryAction::AdjustLimit) => {
                // T07B 没有分组定位 API，先打开设置，由“数据”分组调整历史条数。
                self.open_settings();
            }
            None => {}
        }
    }

    fn accept_settings_report(&mut self, report: std::io::Result<settings::SettingsLoad>) {
        match report {
            Ok(report) => {
                self.settings = report.settings;
                self.settings_status =
                    (!report.warnings.is_empty()).then(|| report.warnings.join("\n"));
            }
            Err(error) => self.settings_status = Some(format!("读取设置失败：{error}")),
        }
    }

    // INTEGRATION(T03B)：新操作栏沿用这两个入口，避免另建模态开关。
    fn open_settings(&mut self) {
        self.show_history = false;
        self.settings_draft = self.settings.clone();
        self.settings_errors.clear();
        self.layer.open(state::Layer::Settings);
    }

    fn open_import(&mut self) {
        self.show_history = false;
        self.settings_draft = self.settings.clone();
        self.settings_errors.clear();
        self.layer.open(state::Layer::Import);
    }

    fn close_layer(&mut self) {
        self.settings_draft = self.settings.clone();
        self.settings_errors.clear();
        // 关闭导入直接返回主界面，不恢复已丢弃的设置草稿。
        self.layer.close();
    }

    fn save_settings(&mut self) {
        self.settings_errors = self.settings_draft.validate().err().unwrap_or_default();
        if !self.settings_errors.is_empty() {
            self.settings_status = Some("请检查下方标出的设置项".into());
            return;
        }
        #[cfg(test)]
        let result = self
            .settings_save_path
            .as_deref()
            .ok_or_else(|| std::io::Error::other("测试必须指定临时设置位置"))
            .and_then(|path| self.settings_draft.save(path));
        #[cfg(not(test))]
        let result = self.settings_draft.save_default();
        match result {
            Ok(()) => {
                self.settings = self.settings_draft.clone();
                self.trim_history();
                self.settings_status = Some("已保存，重启后生效".into());
            }
            Err(error) => self.settings_status = Some(format!("保存设置失败：{error}")),
        }
    }

    fn windows(&mut self, ctx: &egui::Context) {
        use panels::{
            legacy_modal::{self, LegacyModalAction},
            settings_modal::{self, SettingsModalAction},
        };
        match self.layer {
            state::Layer::Settings => {
                let before = self.settings_draft.clone();
                let action = settings_modal::show(
                    ctx,
                    &mut self.settings_draft,
                    &self.settings,
                    &self.settings_errors,
                    self.settings_status.as_deref(),
                );
                if before != self.settings_draft {
                    self.settings_status = None;
                    self.settings_errors.clear();
                }
                match action {
                    Some(SettingsModalAction::Cancel) => self.close_layer(),
                    Some(SettingsModalAction::Save) => self.save_settings(),
                    Some(SettingsModalAction::Reset) => {
                        self.settings_draft = settings::Settings::default();
                        self.settings_errors.clear();
                        self.settings_status = None;
                    }
                    Some(SettingsModalAction::Import) => self.open_import(),
                    Some(SettingsModalAction::Browse) => {
                        match tianruo_windows_platform::pick_directory(None) {
                            Ok(Some(path)) => {
                                self.settings_draft.directory = path.to_string_lossy().into_owned();
                                self.settings_status = None;
                                self.settings_errors.clear();
                            }
                            Ok(None) => {}
                            Err(error) => self.settings_status = Some(error.to_string()),
                        }
                    }
                    None => {}
                }
            }
            state::Layer::Import => {
                if self.legacy_preview.poll() {
                    ctx.request_repaint_after(Duration::from_millis(50));
                }
                let current = self
                    .engine
                    .as_ref()
                    .filter(|_| matches!(self.phase, EnginePhase::Ready))
                    .map_or_else(OcrOptions::default, |engine| engine.options);
                match legacy_modal::show(ctx, &mut self.legacy_path, &self.legacy_preview, current)
                {
                    Some(LegacyModalAction::Cancel) => self.close_layer(),
                    Some(LegacyModalAction::PathChanged) => self.legacy_preview.clear(),
                    Some(LegacyModalAction::Read) => self
                        .legacy_preview
                        .request(PathBuf::from(&self.legacy_path)),
                    Some(LegacyModalAction::Browse) => {
                        match tianruo_windows_platform::pick_legacy_config_file(None) {
                            Ok(Some(path)) => {
                                self.legacy_path = path.to_string_lossy().into_owned();
                                self.legacy_preview.clear();
                            }
                            Ok(None) => {}
                            Err(error) => self.legacy_preview.error = Some(error.to_string()),
                        }
                    }
                    Some(LegacyModalAction::Apply) => {
                        if let (EnginePhase::Ready, Some(engine), Some(config)) =
                            (&self.phase, &mut self.engine, self.legacy_preview.config)
                        {
                            engine.options = config.apply_to(engine.options);
                            self.legacy_preview.clear();
                            self.close_layer();
                            self.toast.show("旧版参数已应用到当前会话");
                        } else {
                            self.legacy_preview.status = Some("OCR 引擎尚未就绪，无法应用参数");
                        }
                    }
                    None => {}
                }
            }
            state::Layer::None => {}
        }
        // 所有次级层和复制共用唯一短提示绘制位置。
        self.toast.paint(ctx);
    }

    /// 工作区宽屏并排；中窄屏覆盖绘制，编辑区始终保留整块宽度。
    fn workspace(
        &mut self,
        ui: &mut egui::Ui,
        breakpoint: panels::action_bar::Breakpoint,
    ) -> Option<panels::action_bar::Action> {
        let workspace = ui.available_rect_before_wrap();
        let wide = breakpoint == panels::action_bar::Breakpoint::Wide;
        let mut editor_rect = workspace;
        let mut drawer_rect = workspace.shrink2(egui::vec2(theme::SPACE_4, theme::SPACE_2));
        drawer_rect.set_left((drawer_rect.right() - theme::DRAWER_WIDTH).max(drawer_rect.left()));
        if breakpoint == panels::action_bar::Breakpoint::Narrow {
            // 最窄档占整窗高度，左侧保留可点击关闭的区域；不改编辑器布局。
            let viewport = ui.ctx().content_rect();
            drawer_rect.set_top(viewport.top() + theme::SPACE_2);
            drawer_rect.set_bottom(viewport.bottom() - theme::SPACE_2);
        }
        if self.show_history && wide {
            // editor_card 自带左右 SPACE_4；让可见卡片与抽屉相隔 SPACE_3。
            editor_rect.set_right(drawer_rect.left() - theme::SPACE_3 + theme::SPACE_4);
        }
        let editor = ui.scope_builder(
            egui::UiBuilder::new()
                .scope_id(egui::Id::unique("main_editor"))
                .max_rect(editor_rect)
                .accessibility_label("编辑工作区")
                .accessibility_role(egui::accesskit::Role::Group),
            |ui| {
                ui.set_min_size(editor_rect.size());
                panels::editor_card::editor_card(ui, self, breakpoint)
            },
        );
        editor
            .response
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Group, true, "编辑工作区"));
        if self.show_history {
            let entries: Vec<_> = self.history.iter().rev().cloned().collect();
            let now = Instant::now();
            let local = tianruo_windows_platform::local_now();
            let draw = |ui: &mut egui::Ui| {
                let drawer = ui.scope_builder(
                    egui::UiBuilder::new()
                        .scope_id(egui::Id::unique("history_drawer"))
                        .max_rect(ui.max_rect())
                        .accessibility_label("历史抽屉")
                        .accessibility_role(egui::accesskit::Role::Group),
                    |ui| {
                        ui.set_min_size(ui.available_size());
                        panels::history_drawer::show(ui, &entries, now, local)
                    },
                );
                drawer
                    .response
                    .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Group, true, "历史抽屉"));
                drawer.inner
            };
            let action = if wide {
                ui.scope_builder(egui::UiBuilder::new().max_rect(drawer_rect), draw)
                    .inner
            } else {
                let overlay_id = egui::Id::unique("history_overlay");
                let was_visible = ui.ctx().memory(|memory| {
                    memory.areas().visible_last_frame(&egui::LayerId::new(
                        egui::Order::Foreground,
                        overlay_id,
                    ))
                });
                let action = egui::Area::new(overlay_id)
                    .order(egui::Order::Foreground)
                    .fixed_pos(drawer_rect.min)
                    .movable(false)
                    .show(ui.ctx(), |ui| {
                        ui.set_min_size(drawer_rect.size());
                        ui.set_max_size(drawer_rect.size());
                        draw(ui)
                    })
                    .inner;
                if breakpoint == panels::action_bar::Breakpoint::Narrow {
                    // 全高覆盖会挡住操作栏，在左侧保留区域提供具名关闭入口。
                    let close = egui::Area::new(egui::Id::unique("history_overlay_close"))
                        .order(egui::Order::Foreground)
                        .fixed_pos(
                            drawer_rect.min - egui::vec2(theme::BTN_MD + theme::SPACE_1, 0.0),
                        )
                        .movable(false)
                        .show(ui.ctx(), |ui| {
                            widgets::button::icon_button(ui, widgets::icons::CLOSE, "关闭历史")
                        });
                    if close.inner.clicked() {
                        self.show_history = false;
                    }
                }
                // 首次打开的点击来自操作栏；之后整窗外部点击都关闭覆盖层。
                if was_visible
                    && ui.input(|input| {
                        input.pointer.any_click()
                            && input
                                .pointer
                                .interact_pos()
                                .is_some_and(|pos| !drawer_rect.contains(pos))
                    })
                {
                    self.show_history = false;
                }
                action
            };
            self.handle_history_action(action, ui.ctx());
        }
        editor.inner
    }

    fn receive_progress(&mut self, generation: Generation, event: OcrEvent) {
        if self.pending != Some(generation) || !self.recognizing {
            return;
        }
        self.progress_percent = match event {
            OcrEvent::Recognizing { index, total } if total > 0 => {
                Some(index as f32 / total as f32 * 100.0)
            }
            _ => None,
        };
    }

    fn poll_ocr(&mut self, ctx: &egui::Context) {
        // 编辑器会直接清 pending；释放其旧请求的显示与重试缓存，但保留迟到结果过滤。
        if self.pending.is_none() && self.recognizing {
            self.recognizing = false;
            self.progress_percent = None;
            self.retry_image = None;
            self.retry_path = None;
        }
        if !matches!(self.phase, EnginePhase::Ready) {
            return;
        }
        let Some(engine) = &self.engine else {
            return;
        };
        let mut events = Vec::new();
        while let Some(event) = engine.worker.try_recv_event() {
            events.push(event);
        }
        let completion = engine.worker.try_recv();
        for (generation, event) in events {
            self.receive_progress(generation, event);
        }
        match completion {
            Ok(result) => {
                if let Some(text) = self.receive(result) {
                    self.copy_with_toast(ctx, &text);
                }
            }
            Err(TryRecvError::Disconnected) => {
                self.worker_stopped("读取识别结果时发现识别线程已停止")
            }
            Err(TryRecvError::Empty) if self.pending.is_some() => {
                ctx.request_repaint_after(Duration::from_millis(50))
            }
            Err(TryRecvError::Empty) => {}
        }
    }

    fn sync_shell_status(&mut self, _model: &FeedbackModel) {
        #[cfg(windows)]
        {
            self.shell.set_status(&_model.pill.label);
        }
    }
}

impl eframe::App for Desktop {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.trim_history();
        if self.layer != state::Layer::None
            || (self.show_history
                && ctx
                    .input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)))
        {
            self.show_history = false;
        }
        self.poll_engine(ctx);
        #[cfg(windows)]
        self.poll_shell(ctx, _frame);
        match self.capture.poll(ctx) {
            Ok(Some(image)) => {
                self.begin_request();
                self.submit_image(image);
            }
            Ok(None) => {}
            Err(error) => self.operation_failed(format!("截图失败：{error}")),
        }
        if !matches!(self.capture, capture::Capture::Idle) {
            let model = self.feedback_model();
            self.sync_shell_status(&model);
            return;
        }
        self.hovering_files = ctx.input(|input| !input.raw.hovered_files.is_empty());
        let files = ctx.input_mut(|input| std::mem::take(&mut input.raw.dropped_files));
        if let Some(file) = files.last() {
            self.drop_image(file.path());
        }
        self.poll_image(ctx);
        self.poll_ocr(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        if matches!(self.capture, capture::Capture::Idle) {
            panels::editor_card::hover_overlay(ui, self.hovering_files);
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::CANVAS))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                if !matches!(self.capture, capture::Capture::Idle) {
                    return;
                }
                let breakpoint = panels::action_bar::breakpoint_for_width(ui.available_width());
                let model = self.feedback_model();
                panels::header::header(ui, &model.pill, breakpoint);
                let action = panels::action_bar::action_bar(
                    ui,
                    breakpoint,
                    self.can_capture(),
                    !self.text.is_empty(),
                    &self.capture_tooltip(),
                );
                self.handle_ui_action(action, ui.ctx(), frame);
                // 反馈区可滚动，最多占剩余高度三分之一；最小窗口仍能进入原生编辑。
                let action = egui::ScrollArea::vertical()
                    .id_salt("feedback_scroll")
                    .max_height(ui.available_height() / 3.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        panels::feedback::area(ui, &model, &self.toast, &mut self.detail_open)
                    })
                    .inner;
                self.handle_feedback_action(action, &model);
                // INTEGRATION(T06B)：沿用主窗口四段布局，只在工作区接入抽屉。
                let action = self.workspace(ui, breakpoint);
                self.handle_ui_action(action, ui.ctx(), frame);
                self.windows(ui.ctx());
                self.sync_shell_status(&model);
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT, Queryable};
    use std::sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
    };
    use std::time::{Duration, Instant};
    use tianruo_core::{OcrBackend, OcrError, OcrResult, Point, TextBlock};

    impl Desktop {
        /// 仅供迁移旧断言读取当前问题；生产界面仍消费有类别的快照。
        fn issue(&self) -> Option<String> {
            if let EnginePhase::Failed(failure) = &self.phase
                && !matches!(failure, EngineFailure::LoadFailed { detail } if detail.is_empty())
            {
                return Some(match failure {
                    EngineFailure::Runtime { detail }
                    | EngineFailure::LoadFailed { detail }
                    | EngineFailure::WorkerStopped { detail } => detail.clone(),
                    EngineFailure::ModelMissing { .. } => failure.alert().body,
                });
            }
            self.last_completion
                .as_ref()
                .and_then(|view| match view.kind {
                    OutcomeKind::Empty => Some(state::EMPTY_TITLE.into()),
                    OutcomeKind::Failure if view.source == state::CompletionSource::ImageRead => {
                        view.detail
                            .as_ref()
                            .map(|detail| format!("无法读取图片：{detail}"))
                    }
                    OutcomeKind::Failure => view.detail.clone(),
                    _ => None,
                })
        }
    }

    fn capture_button_label() -> &'static str {
        if cfg!(windows) {
            "截图识别"
        } else {
            "截图识别（仅 Windows）"
        }
    }

    // The harness ships only egui's default fonts, so draw tofu for the Chinese UI labels
    // instead of panicking. Accessibility labels still carry the real strings.
    fn harness_for(app: Desktop) -> Harness<'static, Desktop> {
        Harness::builder()
            .with_theme(egui::Theme::Light)
            .allow_missing_glyphs()
            .build_eframe(move |cc| {
                theme::apply(&cc.egui_ctx);
                app
            })
    }

    struct StubBackend<F> {
        respond: F,
    }

    impl<F> OcrBackend for StubBackend<F>
    where
        F: FnMut(&OcrRequest) -> Result<OcrResult, OcrError> + Send,
    {
        fn recognize(&mut self, request: &OcrRequest) -> Result<OcrResult, OcrError> {
            (self.respond)(request)
        }
    }

    fn stub_engine(
        respond: impl FnMut(&OcrRequest) -> Result<OcrResult, OcrError> + Send + 'static,
    ) -> Engine {
        Engine {
            size: ModelSize::Small,
            threads: 0,
            options: OcrOptions::default(),
            worker: OcrWorker::spawn(StubBackend { respond }).unwrap(),
        }
    }

    fn text_result(text: &'static str) -> impl FnMut(&OcrRequest) -> Result<OcrResult, OcrError> {
        move |request| Ok(result_with_text(request, text))
    }

    fn result_with_text(request: &OcrRequest, text: &str) -> OcrResult {
        OcrResult {
            generation: request.generation,
            metrics: tianruo_core::OcrMetrics::default(),
            blocks: vec![TextBlock {
                text: text.into(),
                points: [Point::default(); 4],
                confidence: 1.0,
            }],
        }
    }

    #[derive(Debug)]
    struct DroppedPath(PathBuf);

    impl egui::DroppedFile for DroppedPath {
        fn path(&self) -> &Path {
            &self.0
        }

        fn bytes(&self) -> Result<Vec<u8>, String> {
            std::fs::read(&self.0).map_err(|error| error.to_string())
        }
    }

    fn test_file(name: &str, bytes: &[u8]) -> PathBuf {
        static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let dir = env::temp_dir().join(format!("tianruo-desktop-ui-{}-{id}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    fn test_png() -> PathBuf {
        let image = image::RgbImage::from_pixel(8, 4, image::Rgb([250, 250, 250]));
        let mut bytes = std::io::Cursor::new(Vec::new());
        image.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        test_file("drop.png", &bytes.into_inner())
    }

    fn drop_file(harness: &mut Harness<'_, Desktop>, path: &Path) {
        harness
            .input_mut()
            .dropped_files
            .push(Arc::new(DroppedPath(path.to_path_buf())));
    }

    fn pump_until(
        harness: &mut Harness<'_, Desktop>,
        timeout: Duration,
        mut ready: impl FnMut(&Desktop) -> bool,
    ) {
        let start = Instant::now();
        loop {
            harness.step();
            if ready(harness.state()) {
                return;
            }
            assert!(
                start.elapsed() < timeout,
                "timed out waiting for desktop state"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn copied_text(harness: &Harness<'_, Desktop>) -> Vec<String> {
        harness
            .output()
            .platform_output
            .commands
            .iter()
            .filter_map(|command| match command {
                egui::OutputCommand::CopyText(text) => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    fn click_and_collect_copy(harness: &mut Harness<'_, Desktop>, label: &str) -> Vec<String> {
        let button = harness.get_by_label(label);
        assert!(!button.accesskit_node().is_disabled());
        button.click();
        let mut copied = Vec::new();
        for _ in 0..6 {
            harness.step();
            copied.extend(copied_text(harness));
        }
        copied
    }

    #[test]
    fn layout_breakpoints_show_expected_actions() {
        for width in [720.0, 600.0, 420.0] {
            let mut harness = harness_for(Desktop {
                text: "测试结果".into(),
                ..Default::default()
            });
            harness.set_size(egui::vec2(width, 520.0));
            harness.run();
            let capture = harness.get_by_label(capture_button_label()).rect();
            assert_eq!(capture.height(), theme::BTN_LG);
            assert_eq!(capture.top(), theme::HEADER_H + (theme::SPACE_5 / 2.0));
            for label in [capture_button_label(), "更多操作", "历史", "设置"] {
                let rect = harness.get_by_label(label).rect();
                assert!(
                    rect.left() >= 0.0 && rect.right() <= width,
                    "{width}: {label} {rect:?}"
                );
            }
            if width >= 720.0 {
                for label in ["复制全部", "合并复制", "合并断行", "查找替换"] {
                    let rect = harness.get_by_label(label).rect();
                    assert!(
                        rect.right() <= width && rect.center().y == capture.center().y,
                        "{label}: {rect:?}"
                    );
                }
            } else {
                for label in ["复制全部", "合并复制", "合并断行", "查找替换"] {
                    if width < 560.0 && label == "复制全部" {
                        let copy = harness.get_by_label(label);
                        assert!(!copy.accesskit_node().is_disabled());
                        assert!(copy.rect().top() > capture.bottom());
                        continue;
                    }
                    assert!(harness.query_by_label(label).is_none());
                }
                harness.get_by_label("更多操作").click();
                harness.run();
                for label in ["复制全部", "合并复制", "合并断行", "查找替换"] {
                    harness.get_by_label(label);
                }
                harness.get_by_label("查找替换").click();
                harness.run();
                assert!(harness.state().search.open);
                if width < 560.0 {
                    assert_eq!(
                        click_and_collect_copy(&mut harness, "复制全部"),
                        ["测试结果"]
                    );
                }
            }
        }
    }

    #[test]
    fn empty_state_actions_stack_and_pick_image_flow_preserves_cancellation() {
        let mut harness = harness_for(Desktop::from_engine(
            true,
            Ok(stub_engine(text_result("图片文字"))),
        ));
        harness.set_size(egui::vec2(420.0, 360.0));
        harness.run();
        harness.get_by_label("拖入图片，或框选屏幕文字");
        let captures: Vec<_> = harness
            .get_all_by_label(capture_button_label())
            .map(|node| node.rect())
            .collect();
        assert_eq!(captures.len(), 2);
        let pick = harness.get_by_label("选择图片…");
        assert_eq!(
            pick.accesskit_node().is_disabled(),
            !tianruo_windows_platform::FILE_DIALOG_SUPPORTED
        );
        assert!(pick.rect().top() >= captures[1].bottom());
        assert!(pick.rect().bottom() <= 360.0);
        assert!(pick.rect().right() <= 420.0);
        harness.state_mut().text = "旧文本".into();
        let generation = harness.state().generation;
        harness.state_mut().on_pick_image(Ok(None));
        assert_eq!(harness.state().text, "旧文本");
        assert_eq!(harness.state().generation, generation);
        assert_eq!(harness.state().pending, None);
        harness
            .state_mut()
            .on_pick_image(Err(OcrError::Backend("测试选择失败".into())));
        assert_eq!(harness.state().text, "旧文本");
        harness.run();
        harness.get_by_label("无法选择图片：测试选择失败");
        harness.state_mut().on_pick_image(Ok(Some(test_png())));
        assert_eq!(harness.state().generation, generation + 1);
        pump_until(&mut harness, Duration::from_secs(5), |app| {
            app.text == "图片文字"
        });
        assert!(harness.state().issue().is_none());
    }

    #[test]
    fn hovering_files_highlights_window_without_dropping() {
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let observed = calls.clone();
        let mut harness = harness_for(Desktop::from_engine(
            true,
            Ok(stub_engine(move |request| {
                observed.fetch_add(1, Ordering::SeqCst);
                Ok(result_with_text(request, "悬停后识别"))
            })),
        ));
        harness.run_steps(3);
        let png = test_png();
        harness.input_mut().hovered_files.push(egui::HoveredFile {
            path: Some(png.clone()),
            ..Default::default()
        });
        harness.run_steps(3);
        assert!(harness.state().hovering_files);
        harness.get_by_label("松开鼠标开始识别");
        assert_eq!(harness.state().generation, 0);
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        harness.input_mut().hovered_files.clear();
        harness.run_steps(3);
        assert!(!harness.state().hovering_files);
        assert!(harness.query_by_label("松开鼠标开始识别").is_none());
        drop_file(&mut harness, &png);
        pump_until(&mut harness, Duration::from_secs(5), |app| {
            app.text == "悬停后识别"
        });
        harness.run_steps(3);
        assert_eq!(harness.state().generation, 1);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn find_bar_shows_count_and_not_found_without_losing_focus() {
        let mut app = Desktop {
            text: "天😀天😀".into(),
            ..Default::default()
        };
        app.search.open = true;
        let mut harness = harness_for(app);
        harness.run();
        assert!(harness.get_by_label("替换").accesskit_node().is_disabled());
        assert!(
            harness
                .get_by_label("全部替换")
                .accesskit_node()
                .is_disabled()
        );
        harness.get_by_label("查找").click();
        harness.run();
        harness.get_by_label("查找").type_text("天😀");
        harness.run();
        harness.get_by_label("1 / 2");
        harness.get_by_label("查找下一处").click();
        harness.run();
        harness.get_by_label("查找下一处").click();
        harness.run();
        harness.get_by_label("2 / 2");
        harness.get_by_label("查找").click();
        harness.run();
        harness
            .get_by_label("查找")
            .set_text_value_accesskit("不存在");
        harness.run();
        harness.get_by_label("未找到");
        assert!(harness.get_by_label("查找").is_focused());
        assert!(harness.output().shapes.iter().any(|shape| {
            matches!(&shape.shape, egui::Shape::Rect(rect) if rect.stroke.color == theme::WARN_FG)
        }));
        assert_eq!(harness.state().text, "天😀天😀");
    }

    #[test]
    fn editor_card_statistics_and_search_fields_fit_all_widths() {
        for width in [720.0, 600.0, 420.0] {
            let mut app = Desktop {
                text: "天😀\n若".into(),
                ..Default::default()
            };
            app.search.open = true;
            let mut harness = harness_for(app);
            harness.set_size(egui::vec2(width, 520.0));
            harness.run();
            harness.get_by_label("识别结果");
            harness.get_by_label("4 字 · 2 行");
            for label in ["查找", "替换为", "查找下一处", "替换", "全部替换"] {
                let rect = harness.get_by_label(label).rect();
                assert!(
                    rect.left() >= 0.0 && rect.right() <= width,
                    "{width}: {label} {rect:?}"
                );
            }
            if width == 720.0 {
                let query = harness.get_by_label("查找").rect();
                let replace = harness.get_by_label("全部替换").rect();
                assert_eq!(query.center().y, replace.center().y);
                let search_frame = harness
                    .output()
                    .shapes
                    .iter()
                    .find_map(|shape| match &shape.shape {
                        egui::Shape::Rect(rect)
                            if rect.fill == theme::N25
                                && rect.rect.width() > theme::BTN_SM * 8.0 =>
                        {
                            Some(rect.rect)
                        }
                        _ => None,
                    })
                    .expect("宽布局应绘制完整查找栏底色");
                assert_eq!(search_frame.height(), theme::BTN_SM + theme::SPACE_4);
            }
        }
    }

    #[test]
    fn panel_actions_open_history_settings_and_settings_import() {
        for label in ["历史", "设置"] {
            let mut harness = harness_for(Desktop::default());
            harness.set_size(egui::vec2(720.0, 520.0));
            harness.run();
            assert!(harness.query_by_label("导入旧版参数").is_none());
            assert!(
                harness
                    .query_by_label("从旧版天若 OCR 导入检测参数…")
                    .is_none()
            );
            harness.get_by_label(label).click();
            harness.run();
            assert_eq!(harness.state().show_history, label == "历史");
            assert_eq!(
                harness.state().layer,
                if label == "设置" {
                    state::Layer::Settings
                } else {
                    state::Layer::None
                }
            );
            if label == "设置" {
                harness
                    .get_by_label("从旧版天若 OCR 导入检测参数…")
                    .scroll_to_me();
                harness.run();
                harness.get_by_label("从旧版天若 OCR 导入检测参数…").click();
                harness.run();
                assert_eq!(harness.state().layer, state::Layer::Import);
                harness.get_by_label("导入旧版 OCR2 参数");
                assert!(harness.query_by_label("识别引擎").is_none());
            }
        }
    }

    #[test]
    fn model_load_failure_shows_error_and_disables_actions() {
        let mut harness = harness_for(Desktop::from_engine(true, Err("模型文件缺失".into())));
        harness.run();
        harness.get_by_label("模型未加载");
        harness.get_by_label("初始化失败：模型文件缺失");
        assert!(
            harness
                .get_all_by_label(capture_button_label())
                .next()
                .unwrap()
                .accesskit_node()
                .is_disabled()
        );
        assert!(
            harness
                .get_by_label("复制全部")
                .accesskit_node()
                .is_disabled()
        );
    }

    #[cfg(windows)]
    #[test]
    fn unavailable_dpi_mode_disables_capture_with_loaded_model() {
        let engine = stub_engine(text_result("ok"));
        let mut harness = harness_for(Desktop::from_engine(false, Ok(engine)));
        harness.run();
        harness.get_by_label("当前进程未处于 Per-Monitor V2 DPI 模式，截图已禁用");
        assert!(
            harness
                .get_all_by_label(capture_button_label())
                .next()
                .unwrap()
                .accesskit_node()
                .is_disabled()
        );
    }

    #[test]
    fn loaded_model_ui_reports_size_and_enables_capture_only() {
        let engine = stub_engine(text_result("ok"));
        let mut harness = harness_for(Desktop::from_engine(true, Ok(engine)));
        harness.run();
        harness.get_by_label("就绪 PP-OCRv6 均衡 small · 本地 CPU · 自动线程");
        assert!(
            !harness
                .get_all_by_label(capture_button_label())
                .next()
                .unwrap()
                .accesskit_node()
                .is_disabled()
        );
        assert!(
            harness
                .get_by_label("复制全部")
                .accesskit_node()
                .is_disabled()
        );
    }

    #[test]
    fn dropped_png_runs_ocr_updates_editor_and_copies_text() {
        let mut harness = harness_for(Desktop {
            phase: EnginePhase::Ready,
            engine: Some(stub_engine(text_result("第一行\n第二行"))),
            ..Default::default()
        });
        harness.run();
        drop_file(&mut harness, &test_png());
        pump_until(&mut harness, Duration::from_secs(10), |app| {
            app.pending.is_none() && !app.text.is_empty()
        });
        assert_eq!(harness.state().text, "第一行\n第二行");
        assert_eq!(harness.state().issue(), None);
        harness.run();
        harness.get_by_label("截图不可用 PP-OCRv6 均衡 small · 本地 CPU · 自动线程");
        let editor = harness.get_by_role(egui::accesskit::Role::MultilineTextInput);
        assert_eq!(editor.value().as_deref(), Some("第一行\n第二行"));

        let copied = click_and_collect_copy(&mut harness, "复制全部");
        assert_eq!(copied, ["第一行\n第二行"]);
    }

    #[test]
    fn new_ocr_does_not_inherit_a_search_selection() {
        use egui::accesskit::Role;
        let mut harness = harness_for(Desktop {
            phase: EnginePhase::Ready,
            engine: Some(stub_engine(text_result("Invoice 12345 paid"))),
            text: "Old ref:abcde now".into(),
            ..Default::default()
        });
        harness.run();
        harness.get_by_label("查找替换").click();
        harness.run();
        harness
            .get_all_by_role(Role::TextInput)
            .next()
            .unwrap()
            .set_text_value_accesskit("abcde");
        harness.run();
        harness.get_by_label("查找下一处").click();
        harness.run();
        assert!(harness.get_by_role(Role::MultilineTextInput).is_focused());
        drop_file(&mut harness, &test_png());
        pump_until(&mut harness, Duration::from_secs(5), |app| {
            app.text == "Invoice 12345 paid"
        });
        harness.get_by_role(Role::MultilineTextInput).type_text("X");
        harness.run();
        assert_eq!(harness.state().text, "Invoice 12345 paidX");
    }

    #[test]
    fn clearing_text_keeps_native_editor_focus_input_paste_and_undo() {
        use egui::accesskit::Role;
        let mut harness = harness_for(Desktop {
            text: "原有文字".into(),
            ..Default::default()
        });
        harness.run();
        harness.get_by_role(Role::MultilineTextInput).click();
        harness.run();
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        harness.run();
        harness.key_press(egui::Key::Backspace);
        harness.run();
        assert_eq!(harness.state().text, "");
        harness.run_steps(3);
        assert!(harness.get_by_role(Role::MultilineTextInput).is_focused());
        assert!(harness.output().shapes.iter().any(|shape| {
            matches!(&shape.shape, egui::Shape::Text(text)
                if text.galley.text() == "在此粘贴或编辑文字")
        }));
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
        harness.run();
        assert_eq!(harness.state().text, "原有文字");
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        harness.run();
        harness.key_press(egui::Key::Backspace);
        harness.run();
        harness
            .get_by_role(Role::MultilineTextInput)
            .type_text("新输入");
        harness.run();
        harness
            .input_mut()
            .events
            .push(egui::Event::Paste("粘贴文字".into()));
        harness.run();
        assert_eq!(harness.state().text, "新输入粘贴文字");
        assert!(harness.get_by_role(Role::MultilineTextInput).is_focused());
    }

    #[test]
    fn initial_empty_state_can_open_native_editor() {
        use egui::accesskit::Role;
        let mut harness = harness_for(Desktop::default());
        harness.set_size(egui::vec2(420.0, 360.0));
        harness.run();
        harness.get_by_label("拖入图片，或框选屏幕文字");
        let entry = harness.get_by_label("在此粘贴或编辑文字");
        assert!(entry.rect().bottom() <= 360.0);
        entry.click();
        harness.run();
        harness.get_by_role(Role::MultilineTextInput).click();
        harness.run();
        harness
            .get_by_role(Role::MultilineTextInput)
            .type_text("初次编辑");
        harness.run();
        assert_eq!(harness.state().text, "初次编辑");
        assert!(!harness.state().search.open);
    }

    #[test]
    fn merged_copy_matches_editor_without_changing_the_original() {
        let mut harness = harness_for(Desktop {
            text: "123\n456".into(),
            ..Default::default()
        });
        harness.run();
        let copied = click_and_collect_copy(&mut harness, "合并复制");
        assert_eq!(copied, ["123 456"]);
        assert_eq!(harness.state().text, "123\n456");
        harness.get_by_label("合并断行").click();
        harness.run();
        assert_eq!(harness.state().text, copied[0]);
    }

    #[test]
    fn dropped_unsupported_file_shows_read_error_and_keeps_text() {
        let mut harness = harness_for(Desktop {
            phase: EnginePhase::Ready,
            engine: Some(stub_engine(text_result("ok"))),
            text: "已有文本".into(),
            ..Default::default()
        });
        harness.run();
        let path = test_file("notes.txt", b"not an image");
        drop_file(&mut harness, &path);
        pump_until(&mut harness, Duration::from_secs(5), |app| {
            app.issue().is_some()
        });
        let error = harness
            .state()
            .issue()
            .clone()
            .expect("read error must be reported");
        assert!(error.starts_with("无法读取图片："), "{error}");
        assert_eq!(harness.state().text, "已有文本");
        assert_eq!(harness.state().pending, None);
        harness.run();
        harness.get_by_label("无法读取图片");
        assert!(
            !harness
                .get_by_label("复制全部")
                .accesskit_node()
                .is_disabled()
        );
    }

    #[test]
    fn backend_failure_is_shown_and_keeps_existing_text() {
        let mut harness = harness_for(Desktop {
            phase: EnginePhase::Ready,
            engine: Some(stub_engine(|_| Err(OcrError::Backend("识别失败".into())))),
            text: "保留".into(),
            ..Default::default()
        });
        harness.run();
        drop_file(&mut harness, &test_png());
        pump_until(&mut harness, Duration::from_secs(10), |app| {
            app.issue().is_some()
        });
        assert_eq!(harness.state().issue().as_deref(), Some("识别失败"));
        assert_eq!(harness.state().text, "保留");
        assert_eq!(harness.state().pending, None);
        harness.run();
        harness.get_by_label("识别失败");
    }

    #[test]
    fn empty_ocr_result_reports_no_text() {
        let mut harness = harness_for(Desktop {
            phase: EnginePhase::Ready,
            engine: Some(stub_engine(|request| {
                Ok(OcrResult {
                    generation: request.generation,
                    blocks: Vec::new(),
                    metrics: tianruo_core::OcrMetrics::default(),
                })
            })),
            ..Default::default()
        });
        harness.run();
        drop_file(&mut harness, &test_png());
        pump_until(&mut harness, Duration::from_secs(10), |app| {
            app.issue().is_some()
        });
        assert_eq!(harness.state().issue().as_deref(), Some("未识别到文字"));
        assert_eq!(harness.state().text, "");
        harness.run();
        harness.get_by_label("未识别到文字");
    }

    #[test]
    fn editing_text_clears_pending_and_late_result_is_ignored() {
        let (started, wait_started) = std::sync::mpsc::channel();
        let (release, wait_release) = std::sync::mpsc::channel();
        let mut harness = harness_for(Desktop {
            phase: EnginePhase::Ready,
            engine: Some(stub_engine(move |request| {
                started.send(()).unwrap();
                wait_release.recv().unwrap();
                Ok(result_with_text(request, "迟到的结果"))
            })),
            ..Default::default()
        });
        harness.run();
        drop_file(&mut harness, &test_png());
        pump_until(&mut harness, Duration::from_secs(5), |_| {
            wait_started.try_recv().is_ok()
        });
        assert_eq!(harness.state().pending, Some(Generation(1)));
        harness.get_by_label_contains("正在识别… PP-OCRv6 均衡 small · 本地 CPU · 自动线程");

        let editor = harness.get_by_role(egui::accesskit::Role::MultilineTextInput);
        editor.click();
        editor.type_text("手工输入");
        pump_until(&mut harness, Duration::from_secs(5), |app| {
            app.text == "手工输入"
        });
        assert_eq!(harness.state().text, "手工输入");
        assert_eq!(harness.state().pending, None);

        release.send(()).unwrap();
        let Some(engine) = &harness.state().engine else {
            panic!("expected a loaded OCR engine")
        };
        let completion = engine
            .worker
            .recv_timeout(Duration::from_secs(5))
            .expect("late OCR result never arrived");
        assert_eq!(completion.result.as_ref().unwrap().text(), "迟到的结果");
        harness.state_mut().receive(completion);
        harness.step();
        assert_eq!(harness.state().text, "手工输入");
        assert_eq!(harness.state().issue(), None);
    }

    #[test]
    fn rapid_drops_keep_only_the_latest_result() {
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let started = Arc::new(AtomicBool::new(false));
        let backend_gate = Arc::clone(&gate);
        let backend_started = Arc::clone(&started);
        let mut harness = harness_for(Desktop {
            phase: EnginePhase::Ready,
            engine: Some(stub_engine(move |request| {
                if request.generation == Generation(1) {
                    backend_started.store(true, Ordering::SeqCst);
                    let (lock, condvar) = &*backend_gate;
                    let mut released = lock.lock().unwrap();
                    while !*released {
                        released = condvar.wait(released).unwrap();
                    }
                    Ok(result_with_text(request, "旧结果"))
                } else {
                    Ok(result_with_text(request, "新结果"))
                }
            })),
            ..Default::default()
        });
        harness.run();

        drop_file(&mut harness, &test_png());
        let wait_start = Instant::now();
        loop {
            harness.step();
            if started.load(Ordering::SeqCst) {
                break;
            }
            assert!(
                wait_start.elapsed() < Duration::from_secs(5),
                "first OCR request never started"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        harness.step();
        assert_eq!(harness.state().pending, Some(Generation(1)));
        harness.get_by_label_contains("正在识别… PP-OCRv6 均衡 small · 本地 CPU · 自动线程");

        drop_file(&mut harness, &test_png());
        harness.step();
        assert_eq!(harness.state().generation, 2);
        assert_eq!(harness.state().pending, Some(Generation(2)));

        *gate.0.lock().unwrap() = true;
        gate.1.notify_all();
        let drain_start = Instant::now();
        loop {
            harness.step();
            assert_ne!(
                harness.state().text,
                "旧结果",
                "stale result must never be shown"
            );
            if harness.state().pending.is_none() {
                break;
            }
            assert!(
                drain_start.elapsed() < Duration::from_secs(10),
                "latest OCR result never arrived"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(harness.state().text, "新结果");
        assert_eq!(harness.state().issue(), None);
        harness.run();
        harness.get_by_label("截图不可用 PP-OCRv6 均衡 small · 本地 CPU · 自动线程");
    }

    #[test]
    fn stale_results_and_errors_preserve_edits() {
        let mut app = Desktop {
            pending: Some(Generation(2)),
            text: "已编辑".into(),
            ..Default::default()
        };
        app.receive(result(1, "过期"));
        app.receive(failure(1));
        assert_eq!(app.pending, Some(Generation(2)));
        assert_eq!(app.issue(), None);
        assert_eq!(app.text, "已编辑");
        app.receive(failure(2));
        assert_eq!(app.text, "已编辑");
        assert_eq!(app.issue().as_deref(), Some("识别失败"));
        assert_eq!(app.pending, None);

        app.pending = Some(Generation(3));
        app.receive(result(3, ""));
        assert_eq!(app.text, "已编辑");
        assert_eq!(app.issue().as_deref(), Some("未识别到文字"));
        assert_eq!(app.pending, None);
    }

    fn failure(generation: u64) -> OcrCompletion {
        OcrCompletion {
            generation: Generation(generation),
            result: Err(OcrError::Backend("识别失败".into())),
        }
    }

    fn result(generation: u64, text: &str) -> OcrCompletion {
        OcrCompletion {
            generation: Generation(generation),
            result: Ok(OcrResult {
                generation: Generation(generation),
                metrics: tianruo_core::OcrMetrics::default(),
                blocks: vec![tianruo_core::TextBlock {
                    text: text.into(),
                    points: Default::default(),
                    confidence: 1.0,
                }],
            }),
        }
    }

    fn history_entries(texts: &[&str]) -> VecDeque<HistoryEntry> {
        let mut app = Desktop::default();
        for text in texts {
            app.record_history(Arc::from(*text), OcrMetrics::default());
        }
        app.history
    }

    fn history_texts(app: &Desktop) -> Vec<&str> {
        app.history
            .iter()
            .map(|entry| entry.text.as_ref())
            .collect()
    }

    #[test]
    fn history_success_preserves_metrics_time_and_copy_does_not_load() {
        let mut app = Desktop::default();
        app.record_history(Arc::from("旧记录"), OcrMetrics::default());
        app.pending = Some(Generation(7));
        let mut completion = result(7, "天若\n文字");
        let metrics = OcrMetrics {
            chars: 5,
            lines: 2,
            blocks: 1,
            total_ms: 720,
            detect_ms: 120,
            recognize_ms: 600,
            confidence: Some(1.0),
        };
        completion.result.as_mut().unwrap().metrics = metrics;
        let before = Instant::now();
        app.receive(completion);
        let entry = app.history.back().unwrap();
        assert_eq!(entry.text.as_ref(), "天若\n文字");
        assert_eq!(entry.metrics, metrics);
        assert!(entry.at >= before && entry.at <= Instant::now());
        assert!((1..=12).contains(&entry.local.month));
        assert!((1..=31).contains(&entry.local.day));
        let mut h = harness_for(app);
        h.set_size(egui::vec2(720.0, 520.0));
        h.run();
        h.get_by_label("历史").click();
        h.run();
        let drawer = h.get_by_label("历史抽屉");
        drawer.get_by_label("识别历史");
        drawer.get_by_label("天若 文字");
        drawer.get_by_label("刚刚 · 5 字 · 0.72 s");
        drawer.get_by_label("旧记录").hover();
        h.run();
        assert_eq!(click_and_collect_copy(&mut h, "复制"), ["旧记录"]);
        h.get_by_label("已复制 3 个字符");
        assert_eq!(h.state().text, "天若\n文字");
        assert_eq!(history_texts(h.state()), ["旧记录", "天若\n文字"]);
        assert_eq!(h.get_all_by_label("识别历史").count(), 1);
        assert_eq!(
            h.get_by_label("历史抽屉").accesskit_node().role(),
            egui::accesskit::Role::Group
        );
    }

    #[test]
    fn history_load_clears_pending_search_and_ignores_late_completion() {
        let mut app = Desktop {
            text: "正在编辑".into(),
            history: history_entries(&["要载入的文字", "新记录"]),
            show_history: true,
            pending: Some(Generation(8)),
            recognizing: true,
            progress_percent: Some(50.0),
            last_completion: Some(CompletionView::from_completion(failure(7).result.as_ref())),
            retry_image: Some(ImageInput::from_rgb8(1, 1, vec![0; 3]).unwrap()),
            retry_path: Some(PathBuf::from("unused-history-retry.png")),
            ..Default::default()
        };
        app.search.open = true;
        let mut h = harness_for(app);
        h.set_size(egui::vec2(720.0, 520.0));
        h.run();
        h.get_by_label("查找").click();
        h.get_by_label("查找").type_text("正在");
        h.run();
        h.get_by_label("1 / 1");
        h.get_by_label("要载入的文字").hover();
        h.run();
        h.get_by_label("载入编辑").click();
        h.run();
        let pending_after_load = h.state().pending;
        assert_eq!(h.state().text, "要载入的文字");
        assert!(h.state().editor_open);
        assert!(!h.state().search.open);
        assert!(h.state().show_history);
        assert!(!h.state().recognizing);
        assert_eq!(h.state().progress_percent, None);
        assert!(h.state().retry_image.is_none());
        assert!(h.state().retry_path.is_none());
        h.get_by_label("已载入编辑");
        h.state_mut().receive(result(8, "迟到结果"));
        h.state_mut().receive(failure(8));
        h.state_mut()
            .receive_progress(Generation(8), OcrEvent::Recognizing { index: 1, total: 1 });
        assert_eq!(h.state().text, "要载入的文字");
        assert_eq!(pending_after_load, None);
        assert!(h.state().last_completion.is_none());
        assert_eq!(h.state().progress_percent, None);
        assert!(matches!(h.state().phase, EnginePhase::Failed(_)));
        assert_eq!(history_texts(h.state()), ["要载入的文字", "新记录"]);
        h.state_mut().search.open = true;
        h.run();
        assert_eq!(h.get_by_label("查找").value().as_deref(), Some(""));
        assert!(h.get_by_label("查找下一处").accesskit_node().is_disabled());
        assert!(h.query_by_label("1 / 1").is_none());
    }

    #[test]
    fn history_clear_requires_confirmation_and_adjust_limit_opens_settings() {
        let mut h = harness_for(Desktop {
            text: "当前编辑".into(),
            history: history_entries(&["旧记录"]),
            show_history: true,
            ..Default::default()
        });
        h.set_size(egui::vec2(720.0, 520.0));
        h.run();
        h.get_by_label("清空历史").click();
        h.run();
        assert_eq!(h.state().history.len(), 1);
        h.get_by_label("清空全部 1 条记录？");
        h.get_by_label("取消").click();
        h.run();
        assert_eq!(h.state().history.len(), 1);
        h.get_by_label("清空历史").click();
        h.run();
        h.get_by_label("清空").click();
        h.run();
        assert!(h.state().history.is_empty());
        assert_eq!(h.state().text, "当前编辑");
        h.get_by_label("已清空历史");
        h.get_by_label("还没有识别记录");
        h.get_by_label("调整条数").click();
        h.run();
        assert_eq!(h.state().layer, state::Layer::Settings);
        assert!(!h.state().show_history);
        h.get_by_label("数据");
        assert!(h.query_by_label("历史抽屉").is_none());
    }

    #[test]
    fn history_limit_three_keeps_only_newest_drawer_entries() {
        let mut app = Desktop {
            show_history: true,
            ..Default::default()
        };
        app.settings.history_limit = 3;
        for id in 1..=5 {
            app.pending = Some(Generation(id));
            app.receive(result(id, &format!("历史第{id}条")));
        }
        assert_eq!(history_texts(&app), ["历史第3条", "历史第4条", "历史第5条"]);
        let mut h = harness_for(app);
        h.set_size(egui::vec2(720.0, 520.0));
        h.run();
        let drawer = h.get_by_label("历史抽屉");
        let newest = drawer.get_by_label("历史第5条").rect();
        let middle = drawer.get_by_label("历史第4条").rect();
        let oldest = drawer.get_by_label("历史第3条").rect();
        assert!(newest.top() < middle.top() && middle.top() < oldest.top());
        assert!(drawer.query_by_label("历史第1条").is_none());
        assert!(drawer.query_by_label("历史第2条").is_none());
    }

    #[test]
    fn history_drawer_has_wide_columns_and_narrow_overlay_without_editor_shrink() {
        for (width, height) in [(720.0, 520.0), (600.0, 480.0), (420.0, 360.0)] {
            let mut h = harness_for(Desktop {
                text: "编辑区".into(),
                history: history_entries(&["历史记录"]),
                ..Default::default()
            });
            h.set_size(egui::vec2(width, height));
            h.run();
            let editor_before = h.get_by_label("编辑工作区").rect();
            h.get_by_label("历史").click();
            h.run();
            let drawer = h.get_by_label("历史抽屉").rect();
            let editor_after = h.get_by_label("编辑工作区").rect();
            assert_eq!(drawer.width(), theme::DRAWER_WIDTH, "{width}: {drawer:?}");
            assert!(
                drawer.right() <= width && drawer.bottom() <= height,
                "{width}: {drawer:?}"
            );
            assert!(editor_after.width() >= 340.0);
            if width >= 720.0 {
                assert!(editor_after.right() <= drawer.left() + theme::SPACE_4);
                let text = h
                    .get_by_role(egui::accesskit::Role::MultilineTextInput)
                    .rect();
                assert!(
                    text.width() >= 340.0,
                    "实际文字区必须保留最小宽度：{text:?}"
                );
            } else {
                assert_eq!(editor_after, editor_before);
                assert!(editor_after.intersects(drawer));
                if width == 600.0 {
                    h.get_by_label("更多操作").click();
                    h.run();
                }
                h.get_by_label("复制全部");
            }
            h.key_press(egui::Key::Escape);
            h.run();
            assert!(!h.state().show_history);
            assert!(h.query_by_label("历史抽屉").is_none());
            h.get_by_label("历史").click();
            h.run();
            if width >= 560.0 {
                h.get_by_label("历史").click();
            } else {
                let viewport_top = theme::SPACE_2;
                assert_eq!(h.get_by_label("历史抽屉").rect().top(), viewport_top);
                assert_eq!(
                    h.get_by_label("历史抽屉").rect().height(),
                    height - theme::SPACE_4
                );
                let close = h.get_by_label("关闭历史");
                assert_eq!(close.accesskit_node().role(), egui::accesskit::Role::Button);
                assert!(close.rect().left() >= theme::SPACE_8);
                assert!(close.rect().right() <= h.get_by_label("历史抽屉").rect().left());
                close.click();
            }
            h.run();
            assert!(!h.state().show_history);
        }
    }

    #[test]
    fn history_overlay_closes_on_outside_click_and_layers_are_mutually_exclusive() {
        let mut h = harness_for(Desktop {
            text: "编辑区".into(),
            show_history: true,
            ..Default::default()
        });
        h.set_size(egui::vec2(420.0, 360.0));
        h.run();
        for y in [300.0, theme::SPACE_4] {
            h.state_mut().show_history = true;
            h.run();
            let pos = egui::pos2(theme::SPACE_5, y);
            h.drag_at(pos);
            h.drop_at(pos);
            h.run();
            assert!(!h.state().show_history, "整窗左侧外部点击应关闭：{pos:?}");
        }
        for layer in [state::Layer::Settings, state::Layer::Import] {
            h.state_mut().toggle_history();
            match layer {
                state::Layer::Settings => h.state_mut().open_settings(),
                state::Layer::Import => h.state_mut().open_import(),
                state::Layer::None => unreachable!(),
            }
            h.run();
            assert!(!h.state().show_history);
            assert_eq!(h.state().layer, layer);
            h.state_mut().toggle_history();
            h.run();
            assert!(h.state().show_history);
            assert_eq!(h.state().layer, state::Layer::None);
            assert!(h.query_by_label("保存设置").is_none());
            assert!(h.query_by_label("应用到当前会话").is_none());
            h.get_by_label("历史抽屉");
        }
    }

    #[test]
    fn history_keeps_twenty_successful_snapshots_and_ignores_invalid_results() {
        let mut app = Desktop::default();
        for id in 1..=21 {
            app.pending = Some(Generation(id));
            assert_eq!(app.receive(result(id, &id.to_string())), None);
        }
        app.text = "正在编辑".into();
        app.settings.auto_copy = true;
        app.pending = Some(Generation(22));
        assert_eq!(app.receive(result(21, "过期")), None);
        assert_eq!(app.receive(result(22, "  \n ")), None);
        assert_eq!(app.receive(result(22, "迟到")), None);
        app.pending = Some(Generation(23));
        assert_eq!(app.receive(failure(23)), None);
        assert_eq!(app.text, "正在编辑");
        assert_eq!(app.history.len(), 20);
        assert_eq!(app.history.front().unwrap().text.as_ref(), "2");
        assert_eq!(app.history.back().unwrap().text.as_ref(), "21");
    }

    #[test]
    fn lowering_history_limit_keeps_newest_entries_before_next_result() {
        let mut app = Desktop {
            history: history_entries(&["一", "二", "三", "四"]),
            layer: state::Layer::Settings,
            ..Default::default()
        };
        app.settings.history_limit = 2;
        let mut harness = harness_for(app);
        harness.run();
        assert_eq!(history_texts(harness.state()), ["三", "四"]);
    }

    struct ModalFile(PathBuf);
    impl ModalFile {
        fn new(kind: &str) -> Self {
            static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            Self(env::temp_dir().join(format!(
                "tianruo-modal-{kind}-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            )))
        }
    }
    impl Drop for ModalFile {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    #[test]
    fn settings_and_import_paths_are_named_and_actions_scroll_into_view() {
        for legacy in [false, true] {
            let mut app = Desktop {
                settings_status: Some("已保存设置".into()),
                ..Default::default()
            };
            if legacy {
                app.open_import();
            } else {
                app.open_settings();
            }
            app.legacy_preview.config = Some(legacy_config::LegacyConfig {
                det_limit_side_len: Some(0),
                det_box_score_threshold: Some(0.65),
                det_binary_threshold: Some(0.3),
                det_unclip_ratio: Some(1.5),
            });
            let mut harness = harness_for(app);
            harness.set_size(egui::vec2(340., 200.));
            harness.run();
            let path = harness.get_by_role(egui::accesskit::Role::TextInput);
            let name = path.accesskit_node().label().unwrap();
            let action = if legacy {
                assert!(name.contains("my.Config"));
                harness.get_by_label("检测边长：旧版 0，已调整为上限 4000");
                "应用到当前会话"
            } else {
                assert!(name.contains("模型目录"));
                path.set_text_value_accesskit("new_folder");
                harness.run();
                assert!(harness.state().settings_status.is_none());
                "保存设置"
            };
            harness.get_by_label(action).scroll_to_me();
            harness.run();
            assert!(
                harness.get_by_label(action).rect().bottom() <= 200.,
                "legacy={legacy}, 按钮矩形：{:?}",
                harness.get_by_label(action).rect()
            );
        }
    }

    #[test]
    fn settings_and_legacy_windows_show_only_their_own_status() {
        for settings_open in [true, false] {
            let mut app = Desktop {
                settings_status: Some("已保存设置".into()),
                ..Default::default()
            };
            app.legacy_preview.status = Some("正在读取旧版配置…");
            if settings_open {
                app.open_settings();
            } else {
                app.open_import();
            }
            let harness = harness_for(app);
            assert_eq!(
                harness.query_by_label("已保存设置").is_some(),
                settings_open
            );
            assert_eq!(
                harness.query_by_label("正在读取旧版配置…").is_some(),
                !settings_open
            );
        }
    }

    #[test]
    fn settings_modal_opens_with_groups_and_restart_markers() {
        let mut harness = harness_for(Desktop::default());
        harness.get_by_label("设置").click();
        harness.run();
        assert_eq!(harness.state().layer, state::Layer::Settings);
        for label in ["识别引擎", "输出", "数据", "高级"] {
            harness.get_by_label(label);
        }
        assert_eq!(harness.get_all_by_label("需重启").count(), 3);
        harness.get_by_role(egui::accesskit::Role::TextInput);
        harness.get_by_label("速度与准确率均衡，推荐日常使用。");
        harness.get_by_label("模型档位 轻量 tiny").click();
        harness.run();
        harness.get_by_label("体积更小，适合快速识别。");
        harness.get_by_label("有未保存的修改");
    }

    #[test]
    fn settings_cancel_discards_draft_and_save_persists() {
        let file = ModalFile::new("save");
        let mut app = Desktop {
            settings_save_path: Some(file.0.clone()),
            history: history_entries(&["一", "二", "三", "四"]),
            ..Default::default()
        };
        app.open_settings();
        let mut harness = harness_for(app);
        harness.get_by_label("模型档位 轻量 tiny").click();
        harness.get_by_label("识别成功后自动复制").click();
        harness.run();
        harness.state_mut().settings_draft.history_limit = 1;
        harness.get_by_label("取消").click();
        harness.run();
        assert!(!file.0.exists());
        assert_eq!(harness.state().settings.model, ModelSize::Small);
        assert!(!harness.state().settings.auto_copy);
        assert_eq!(harness.state().history.len(), 4);
        harness.state_mut().open_settings();
        harness.run();
        assert_eq!(harness.state().settings_draft, harness.state().settings);
        harness.get_by_label("模型档位 轻量 tiny").click();
        harness.run();
        harness.state_mut().settings_draft.history_limit = 2;
        harness.get_by_label("保存设置").click();
        harness.run();
        harness.get_by_label("已保存，重启后生效");
        assert_eq!(harness.state().settings.model, ModelSize::Tiny);
        assert_eq!(history_texts(harness.state()), ["三", "四"]);
        assert!(
            matches!(harness.state().phase, EnginePhase::Failed(_)),
            "保存不自动加载模型"
        );
        assert!(
            std::fs::read_to_string(&file.0)
                .unwrap()
                .contains("model=tiny")
        );
        assert!(
            !harness
                .state()
                .settings_draft
                .dirty(&harness.state().settings)
        );
    }

    #[test]
    fn settings_reset_is_draft_only_and_invalid_save_keeps_file_and_layer() {
        let file = ModalFile::new("invalid");
        let mut app = Desktop {
            settings_save_path: Some(file.0.clone()),
            ..Default::default()
        };
        app.settings.auto_copy = true;
        app.settings.save(&file.0).unwrap();
        let before = std::fs::read(&file.0).unwrap();
        app.open_settings();
        let mut harness = harness_for(app);
        harness.get_by_label("恢复默认").click();
        harness.run();
        assert!(!harness.state().settings_draft.auto_copy);
        assert!(harness.state().settings.auto_copy);
        assert_eq!(std::fs::read(&file.0).unwrap(), before);
        harness.state_mut().settings_draft.directory = "bad\nmodel".into();
        harness.get_by_label("保存设置").click();
        harness.run();
        harness.get_by_label("模型目录不能包含换行");
        assert_eq!(harness.state().layer, state::Layer::Settings);
        assert_eq!(std::fs::read(&file.0).unwrap(), before);
        harness.state_mut().settings_draft.history_limit = 0;
        harness.state_mut().save_settings();
        assert!(
            harness
                .state()
                .settings_errors
                .iter()
                .any(|error| error.field == "history_limit")
        );
    }

    #[test]
    fn settings_and_import_are_mutually_exclusive_and_backdrop_does_not_close() {
        let mut app = Desktop::default();
        app.open_settings();
        let mut harness = harness_for(app);
        harness.event(egui::Event::PointerMoved(egui::pos2(2., 2.)));
        harness.event(egui::Event::PointerButton {
            pos: egui::pos2(2., 2.),
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        });
        harness.event(egui::Event::PointerButton {
            pos: egui::pos2(2., 2.),
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        });
        harness.run();
        assert_eq!(harness.state().layer, state::Layer::Settings);
        harness
            .get_by_label("从旧版天若 OCR 导入检测参数…")
            .scroll_to_me();
        harness.run();
        harness.get_by_label("从旧版天若 OCR 导入检测参数…").click();
        harness.run();
        assert_eq!(harness.state().layer, state::Layer::Import);
        assert!(harness.query_by_label("识别引擎").is_none());
        harness.get_by_label("导入旧版 OCR2 参数");
        harness.key_press(egui::Key::Escape);
        harness.run();
        assert_eq!(harness.state().layer, state::Layer::None);
        assert!(harness.query_by_label("导入旧版 OCR2 参数").is_none());
        harness.state_mut().open_import();
        harness.run();
        harness.state_mut().open_settings();
        harness.run();
        assert_eq!(harness.state().layer, state::Layer::Settings);
        assert!(harness.query_by_label("导入旧版 OCR2 参数").is_none());
        harness.get_by_label("关闭").click();
        harness.run();
        assert_eq!(harness.state().layer, state::Layer::None);
    }

    #[test]
    fn legacy_import_preview_shows_diff_card_and_applies() {
        let file = ModalFile::new("legacy");
        let xml = r#"<configuration><OCR2><add key='maxSideLen' value='0'/><add key='boxScoreThresh' value='0.65'/><add key='boxThresh' value='0.3'/><add key='unClipRatio' value='1.5'/></OCR2></configuration>"#;
        std::fs::write(&file.0, xml).unwrap();
        let mut app = Desktop::from_engine(false, Ok(stub_engine(|_| unreachable!())));
        app.open_import();
        app.legacy_path = file.0.to_string_lossy().into_owned();
        let mut harness = harness_for(app);
        assert!(
            harness
                .get_by_label("应用到当前会话")
                .accesskit_node()
                .is_disabled()
        );
        harness.get_by_label("读取并预览").click();
        for _ in 0..200 {
            harness.run();
            if harness.state().legacy_preview.config.is_some() {
                break;
            }
            thread::yield_now();
        }
        harness.get_by_label("已解析 4 项检测参数");
        harness.get_by_label("检测边长：旧版 0，已调整为上限 4000");
        for key in ["maxSideLen", "boxScoreThresh", "boxThresh", "unClipRatio"] {
            harness.get_by_label(key);
        }
        harness.get_by_label("应用到当前会话").click();
        harness.run();
        assert_eq!(harness.state().layer, state::Layer::None);
        let Some(engine) = &harness.state().engine else {
            panic!("引擎应就绪");
        };
        assert_eq!(engine.options.det_limit_side_len, 4000);
        assert_eq!(engine.options.det_box_score_threshold, 0.65);
        assert_eq!(std::fs::read_to_string(&file.0).unwrap(), xml);
        assert_eq!(harness.state().settings, settings::Settings::default());
        harness.get_by_label("旧版参数已应用到当前会话");
    }

    #[test]
    fn legacy_import_error_is_specific_and_application_remains_disabled() {
        let missing = ModalFile::new("missing");
        let mut app = Desktop::default();
        app.open_import();
        app.legacy_path = missing.0.to_string_lossy().into_owned();
        let mut harness = harness_for(app);
        harness.get_by_label("读取并预览").click();
        for _ in 0..200 {
            harness.run();
            if harness.state().legacy_preview.error.is_some() {
                break;
            }
            thread::yield_now();
        }
        let error = harness
            .state()
            .legacy_preview
            .error
            .as_deref()
            .unwrap()
            .to_string();
        assert!(error.contains("配置") || error.contains("文件"));
        harness.get_by_label(&error);
        assert!(
            harness
                .get_by_label("应用到当前会话")
                .accesskit_node()
                .is_disabled()
        );
        harness.get_by_label("应用到当前会话").click();
        harness.run();
        assert_eq!(harness.state().layer, state::Layer::Import);
        assert!(harness.state().legacy_preview.config.is_none());
    }

    #[test]
    fn settings_modal_respects_window_breakpoint_and_narrow_footer_bounds() {
        for (size, compact) in [
            (egui::vec2(720., 520.), false),
            (egui::vec2(420., 360.), true),
        ] {
            let mut app = Desktop::default();
            app.open_settings();
            let mut harness = harness_for(app);
            harness.set_size(size);
            harness.run();
            let outer = harness
                .ctx
                .memory(|memory| memory.area_rect(egui::Id::unique("settings_modal")))
                .unwrap();
            let expected_width = theme::MODAL_WIDTH.min(size.x - theme::SPACE_6);
            assert!(
                (outer.width() - expected_width).abs() <= 0.5,
                "外框宽度：{outer:?}"
            );
            assert!(outer.left() >= theme::SPACE_3 && outer.right() <= size.x - theme::SPACE_3);
            let input = harness.get_by_role(egui::accesskit::Role::TextInput).rect();
            let label = harness
                .get_all_by_label("模型目录")
                .find(|node| node.accesskit_node().role() == egui::accesskit::Role::Label)
                .unwrap()
                .rect();
            if compact {
                assert!(label.bottom() <= input.top());
            } else {
                assert!(input.left() >= label.left() + 108.);
            }
            for text in ["保存设置", "取消", "恢复默认"] {
                let rect = harness.get_by_label(text).rect();
                assert!(
                    rect.left() >= 0. && rect.right() <= size.x && rect.bottom() <= size.y,
                    "{text}: {rect:?}"
                );
            }
            let close = harness.get_by_label("关闭").rect();
            let save = harness.get_by_label("保存设置").rect();
            harness
                .get_by_label("从旧版天若 OCR 导入检测参数…")
                .scroll_to_me();
            harness.run();
            assert_eq!(harness.get_by_label("关闭").rect(), close);
            assert_eq!(harness.get_by_label("保存设置").rect(), save);
            harness.state_mut().open_import();
            harness.run();
            let legacy_outer = harness
                .ctx
                .memory(|memory| memory.area_rect(egui::Id::unique("legacy_modal")))
                .unwrap();
            assert!(
                (legacy_outer.width() - expected_width).abs() <= 0.5,
                "导入外框：{legacy_outer:?}"
            );
            assert!(
                legacy_outer.left() >= theme::SPACE_3
                    && legacy_outer.right() <= size.x - theme::SPACE_3
            );
            let apply = harness.get_by_label("应用到当前会话").rect();
            let close = harness.get_by_label("关闭").rect();
            harness.state_mut().legacy_preview.config = Some(legacy_config::LegacyConfig {
                det_limit_side_len: Some(0),
                ..Default::default()
            });
            harness.run();
            harness
                .get_by_label("检测边长：旧版 0，已调整为上限 4000")
                .scroll_to_me();
            harness.run();
            assert_eq!(harness.get_by_label("关闭").rect(), close);
            assert_eq!(harness.get_by_label("应用到当前会话").rect(), apply);
            assert!(apply.left() >= 0. && apply.right() <= size.x && apply.bottom() <= size.y);
        }
    }

    #[test]
    fn settings_save_feedback_stays_visible_at_scrolled_narrow_footer() {
        for fails in [false, true] {
            let file = ModalFile::new("footer-save");
            if fails {
                std::fs::write(&file.0, b"block").unwrap();
            }
            let target = if fails {
                file.0.join("settings.ini")
            } else {
                file.0.clone()
            };
            let mut app = Desktop {
                settings_save_path: Some(target.clone()),
                ..Default::default()
            };
            app.open_settings();
            app.settings_draft.auto_copy = true;
            let mut harness = harness_for(app);
            let size = egui::vec2(420., 360.);
            let viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
            harness.set_size(size);
            harness.run();
            harness
                .get_by_label("从旧版天若 OCR 导入检测参数…")
                .scroll_to_me();
            harness.run();
            let save_before = harness.get_by_label("保存设置").rect();
            let advanced = harness.get_by_label("从旧版天若 OCR 导入检测参数…").rect();
            assert!(
                viewport.contains_rect(advanced),
                "正文已滚到底：{advanced:?}"
            );
            harness.get_by_label("保存设置").click();
            harness.run();
            let message = if fails {
                assert!(!target.exists());
                assert!(!harness.state().settings.auto_copy);
                let status = harness.state_mut().settings_status.as_mut().unwrap();
                assert!(status.starts_with("保存设置失败："));
                // 长错误继续留在正文，不能改变底栏的高度或按钮位置。
                status.push_str(&"详细写入错误。".repeat(200));
                harness.run();
                "保存失败，请查看上方原因"
            } else {
                assert!(harness.state().settings.auto_copy);
                assert!(
                    std::fs::read_to_string(&target)
                        .unwrap()
                        .contains("auto_copy=true")
                );
                "已保存，重启后生效"
            };
            let feedback = harness
                .query_by_label(message)
                .unwrap_or_else(|| panic!("固定底栏缺少保存回执：{message}"))
                .rect();
            assert!(
                viewport.contains_rect(feedback),
                "fails={fails}，反馈：{feedback:?}"
            );
            for label in ["保存设置", "取消", "恢复默认"] {
                let rect = harness.get_by_label(label).rect();
                assert!(
                    viewport.contains_rect(rect),
                    "fails={fails}，{label}：{rect:?}"
                );
                assert!(feedback.bottom() <= rect.top(), "反馈与按钮不能重叠");
            }
            assert_eq!(harness.get_by_label("保存设置").rect(), save_before);
            assert_eq!(harness.state().layer, state::Layer::Settings);
            println!(
                "fails={fails}; viewport={viewport:?}; feedback={feedback:?}; save={save_before:?}"
            );
        }
    }

    #[test]
    fn legacy_preview_read_is_disabled_for_empty_or_whitespace_path() {
        let mut app = Desktop::default();
        app.open_import();
        let mut harness = harness_for(app);
        for path in ["", "   "] {
            harness
                .get_by_role(egui::accesskit::Role::TextInput)
                .set_text_value_accesskit(path);
            harness.run();
            assert!(
                harness
                    .get_by_label("读取并预览")
                    .accesskit_node()
                    .is_disabled()
            );
            harness.get_by_label("读取并预览").click();
            harness.run();
            assert!(harness.state().legacy_preview.status.is_none());
            assert!(harness.state().legacy_preview.error.is_none());
        }
        harness
            .get_by_role(egui::accesskit::Role::TextInput)
            .set_text_value_accesskit("my.Config");
        harness.run();
        assert!(
            !harness
                .get_by_label("读取并预览")
                .accesskit_node()
                .is_disabled()
        );
    }

    #[test]
    fn settings_warnings_are_retained_without_forcing_modal_and_capture_is_blocked() {
        let mut app = Desktop::default();
        app.accept_settings_report(Ok(settings::SettingsLoad {
            warnings: vec!["设置回退警告".into()],
            ..Default::default()
        }));
        assert_eq!(app.layer, state::Layer::None);
        app.open_settings();
        let harness = harness_for(app);
        harness.get_by_label("设置回退警告");
        let mut failed = Desktop::default();
        failed.accept_settings_report(Err(std::io::Error::other("设置无法读取")));
        assert_eq!(failed.layer, state::Layer::None);
        failed.open_settings();
        harness_for(failed).get_by_label("读取设置失败：设置无法读取");
        let mut app = Desktop {
            text: "保留文字".into(),
            pending: Some(Generation(7)),
            ..Default::default()
        };
        app.open_settings();
        app.start_capture(&egui::Context::default(), &eframe::Frame::_new_kittest());
        assert_eq!(app.pending, Some(Generation(7)));
        assert_eq!(app.text, "保留文字");
        assert!(matches!(app.capture, capture::Capture::Idle));
    }

    #[test]
    fn settings_keyboard_stays_in_modal_and_directory_enter_saves() {
        let file = ModalFile::new("keyboard");
        let mut app = Desktop {
            settings_save_path: Some(file.0.clone()),
            ..Default::default()
        };
        app.open_settings();
        let mut harness = harness_for(app);
        harness.get_by_label("模型档位 轻量 tiny").click();
        harness.run();
        harness.key_press(egui::Key::Enter);
        harness.run();
        assert!(!file.0.exists(), "分段选项的回车不能同时保存");
        for modifiers in [egui::Modifiers::NONE, egui::Modifiers::SHIFT] {
            for _ in 0..20 {
                harness.key_press_modifiers(modifiers, egui::Key::Tab);
                harness.run();
                for label in ["复制全部", "合并复制", "历史", "设置", "查找替换"] {
                    let nodes: Vec<_> = harness.get_all_by_label(label).collect();
                    assert!(!nodes.is_empty(), "背景操作仍应存在：{label}");
                    for node in nodes {
                        assert!(!node.is_focused(), "焦点不能落到背景：{label}");
                    }
                }
            }
        }
        harness
            .get_by_role(egui::accesskit::Role::TextInput)
            .click();
        harness.run();
        harness.key_press(egui::Key::Enter);
        harness.run();
        assert!(file.0.is_file());
        harness.get_by_label("已保存，重启后生效");
    }

    #[test]
    fn settings_escape_discards_changes_and_save_failure_does_not_apply() {
        let parent = ModalFile::new("blocked-parent");
        std::fs::write(&parent.0, b"block").unwrap();
        let mut app = Desktop {
            settings_save_path: Some(parent.0.join("settings.ini")),
            ..Default::default()
        };
        app.open_settings();
        let mut harness = harness_for(app);
        harness.get_by_label("模型档位 轻量 tiny").click();
        harness.run();
        harness.get_by_label("保存设置").click();
        harness.run();
        assert_eq!(harness.state().layer, state::Layer::Settings);
        assert_eq!(harness.state().settings.model, ModelSize::Small);
        assert!(
            harness
                .state()
                .settings_status
                .as_deref()
                .unwrap()
                .starts_with("保存设置失败：")
        );
        harness.key_press(egui::Key::Escape);
        harness.run();
        assert_eq!(harness.state().layer, state::Layer::None);
        assert_eq!(harness.state().settings_draft, harness.state().settings);
    }

    #[test]
    fn legacy_path_edit_discards_preview_before_apply_and_enter_needs_preview() {
        let mut app = Desktop::from_engine(false, Ok(stub_engine(|_| unreachable!())));
        app.open_import();
        app.legacy_path = "old.Config".into();
        app.legacy_preview.config = Some(legacy_config::LegacyConfig {
            det_limit_side_len: Some(0),
            ..Default::default()
        });
        let mut harness = harness_for(app);
        harness
            .get_by_role(egui::accesskit::Role::TextInput)
            .set_text_value_accesskit("changed.Config");
        harness.get_by_label("应用到当前会话").click();
        harness.run();
        assert_eq!(harness.state().layer, state::Layer::Import);
        assert!(harness.state().legacy_preview.config.is_none());
        let Some(engine) = &harness.state().engine else {
            panic!("引擎应就绪");
        };
        assert_eq!(engine.options, OcrOptions::default());
        assert!(
            harness
                .get_by_label("应用到当前会话")
                .accesskit_node()
                .is_disabled()
        );
        harness
            .get_by_role(egui::accesskit::Role::TextInput)
            .click();
        harness.run();
        harness.key_press(egui::Key::Enter);
        harness.run();
        assert_eq!(harness.state().layer, state::Layer::Import);
    }

    #[test]
    fn modal_browse_actions_are_emitted_without_opening_native_dialogs() {
        use panels::{legacy_modal, settings_modal};
        let mut settings = Harness::builder()
            .with_theme(egui::Theme::Light)
            .allow_missing_glyphs()
            .build_ui_state(
                |ui,
                 state: &mut (
                    settings::Settings,
                    Option<settings_modal::SettingsModalAction>,
                )| {
                    theme::apply(ui.ctx());
                    if let Some(action) = settings_modal::show(
                        ui.ctx(),
                        &mut state.0,
                        &settings::Settings::default(),
                        &[],
                        None,
                    ) {
                        state.1 = Some(action);
                    }
                },
                (settings::Settings::default(), None),
            );
        settings.get_by_label("浏览…").click();
        settings.run();
        assert_eq!(
            settings.state().1,
            Some(settings_modal::SettingsModalAction::Browse)
        );
        let mut legacy = Harness::builder()
            .with_theme(egui::Theme::Light)
            .allow_missing_glyphs()
            .build_ui_state(
                |ui,
                 state: &mut (
                    String,
                    legacy_config::Preview,
                    Option<legacy_modal::LegacyModalAction>,
                )| {
                    theme::apply(ui.ctx());
                    if let Some(action) =
                        legacy_modal::show(ui.ctx(), &mut state.0, &state.1, OcrOptions::default())
                    {
                        state.2 = Some(action);
                    }
                },
                (String::new(), legacy_config::Preview::default(), None),
            );
        legacy.get_by_label("浏览…").click();
        legacy.run();
        assert_eq!(
            legacy.state().2,
            Some(legacy_modal::LegacyModalAction::Browse)
        );
    }

    #[test]
    fn auto_copy_is_opt_in_once_per_result_and_does_not_modify_the_editor() {
        for auto_copy in [false, true] {
            for append_newline in [false, true] {
                let mut app = Desktop {
                    pending: Some(Generation(1)),
                    ..Default::default()
                };
                app.settings.auto_copy = auto_copy;
                app.settings.append_newline = append_newline;
                let expected = if append_newline { "文字\n" } else { "文字" };
                assert_eq!(
                    app.receive(result(1, "文字")).as_deref(),
                    auto_copy.then_some(expected)
                );
                assert_eq!(app.receive(result(1, "文字")), None);
                assert_eq!(app.text, "文字");
                assert_eq!(app.history.len(), 1);
                assert_eq!(app.history[0].text.as_ref(), "文字");
            }
        }
    }

    fn fake_engine() -> Engine {
        stub_engine(|request| {
            Ok(result_with_text(
                request,
                &request.image.bytes()[0].to_string(),
            ))
        })
    }

    #[test]
    fn cancel_button_keeps_text_and_history_ignores_late_result_and_accepts_new_drop() {
        let (started, wait_started) = mpsc::channel();
        let (release, wait_release) = mpsc::channel();
        let mut app = Desktop::from_engine(
            true,
            Ok(stub_engine(move |request| {
                if request.generation == Generation(1) {
                    started.send(()).unwrap();
                    wait_release.recv().unwrap();
                    Ok(result_with_text(request, "迟到旧结果"))
                } else {
                    Ok(result_with_text(request, "新结果"))
                }
            })),
        );
        app.text = "旧文本".into();
        app.history = history_entries(&["旧历史"]);
        let mut harness = harness_for(app);
        harness.run();
        drop_file(&mut harness, &test_png());
        pump_until(&mut harness, Duration::from_secs(2), |_| {
            wait_started.try_recv().is_ok()
        });
        harness.get_by_label("取消识别").click();
        harness.run_steps(3);
        assert_eq!(harness.state().text, "旧文本");
        assert_eq!(history_texts(harness.state()), ["旧历史"]);
        assert_eq!(harness.state().pending, None);
        assert!(!harness.state().feedback_model().busy);
        assert!(harness.query_by_label("取消识别").is_none());
        assert!(
            !harness
                .state()
                .feedback_model()
                .alerts
                .iter()
                .any(|alert| alert.severity == state::AlertSeverity::Danger)
        );
        assert!(copied_text(&harness).is_empty());
        harness.state_mut().receive(result(1, "迟到成功"));
        assert_eq!(harness.state().text, "旧文本");
        drop_file(&mut harness, &test_png());
        harness.step();
        assert_eq!(harness.state().pending, Some(Generation(2)));
        release.send(()).unwrap();
        pump_until(&mut harness, Duration::from_secs(2), |app| {
            app.text == "新结果"
        });
        assert_eq!(history_texts(harness.state()), ["旧历史", "新结果"]);
    }

    #[test]
    fn stale_completion_and_progress_leave_every_feedback_source_unchanged() {
        let mut app = Desktop::from_engine(true, Ok(fake_engine()));
        app.pending = Some(Generation(2));
        app.recognizing = true;
        app.progress_percent = Some(25.0);
        app.text = "手工编辑".into();
        app.history = history_entries(&["历史"]);
        let before = app.feedback_model();
        for completion in [
            result(1, "旧结果"),
            failure(1),
            OcrCompletion {
                generation: Generation(1),
                result: Err(OcrError::Cancelled),
            },
        ] {
            assert_eq!(app.receive(completion), None);
            assert_eq!(app.feedback_model(), before);
            assert_eq!(app.pending, Some(Generation(2)));
            assert_eq!(app.text, "手工编辑");
            assert_eq!(history_texts(&app), ["历史"]);
        }
        app.receive_progress(
            Generation(1),
            OcrEvent::Recognizing {
                index: 9,
                total: 10,
            },
        );
        assert_eq!(app.feedback_model(), before);
        app.receive_progress(Generation(2), OcrEvent::Recognizing { index: 1, total: 2 });
        assert_eq!(app.feedback_model().progress_percent, Some(50.0));
        app.receive_progress(Generation(2), OcrEvent::Recognizing { index: 1, total: 0 });
        assert_eq!(app.feedback_model().progress_percent, None);
        app.receive_progress(Generation(2), OcrEvent::Detecting);
        assert_eq!(app.feedback_model().progress_percent, None);
        app.cancel_ocr();
        app.receive_progress(Generation(2), OcrEvent::Recognizing { index: 2, total: 2 });
        assert!(!app.feedback_model().busy);
        assert_eq!(app.progress_percent, None);
    }

    #[test]
    fn empty_failure_and_cancelled_preserve_text_and_only_success_writes_history() {
        let mut app = Desktop::from_engine(true, Ok(fake_engine()));
        app.text = "已有编辑".into();
        app.settings.auto_copy = true;
        for (generation, completion, kind, severity) in [
            (
                1,
                result(1, " \n\t"),
                OutcomeKind::Empty,
                Some(state::AlertSeverity::Warning),
            ),
            (
                2,
                failure(2),
                OutcomeKind::Failure,
                Some(state::AlertSeverity::Danger),
            ),
            (
                3,
                OcrCompletion {
                    generation: Generation(3),
                    result: Err(OcrError::Cancelled),
                },
                OutcomeKind::Cancelled,
                None,
            ),
        ] {
            app.pending = Some(Generation(generation));
            app.recognizing = true;
            assert_eq!(app.receive(completion), None);
            assert_eq!(app.last_completion.as_ref().unwrap().kind, kind);
            assert_eq!(
                app.feedback_model()
                    .alerts
                    .first()
                    .map(|alert| alert.severity),
                severity
            );
            assert_eq!(app.text, "已有编辑");
            assert!(app.history.is_empty());
            assert_eq!(app.pending, None);
        }
        app.pending = Some(Generation(4));
        assert_eq!(app.receive(result(4, "成功")).as_deref(), Some("成功"));
        assert_eq!(history_texts(&app), ["成功"]);
    }

    #[test]
    fn failed_request_retries_cached_image_with_new_generation_then_releases_cache() {
        let mut app = Desktop::from_engine(
            true,
            Ok(stub_engine(|request| {
                if request.generation == Generation(1) {
                    Err(OcrError::Backend("可重试失败".into()))
                } else {
                    Ok(result_with_text(request, "重试成功"))
                }
            })),
        );
        app.text = "保留文本".into();
        app.begin_request();
        app.submit_image(ImageInput::from_rgb8(1, 1, vec![7; 3]).unwrap());
        await_ocr(&mut app);
        assert_eq!(app.text, "保留文本");
        let model = app.feedback_model();
        assert!(
            model.alerts[0]
                .actions
                .contains(&state::AlertAction::RetryRequest)
        );
        app.handle_feedback_action(Some(panels::feedback::FeedbackAction::RetryRequest), &model);
        assert_eq!(app.pending, Some(Generation(2)));
        await_ocr(&mut app);
        assert_eq!(app.text, "重试成功");
        assert_eq!(history_texts(&app), ["重试成功"]);
        assert!(app.retry_image.is_none());
        assert!(app.retry_path.is_none());
    }

    #[test]
    fn reload_waits_for_old_inference_and_only_replays_latest_queued_drop() {
        let (started, wait_started) = mpsc::channel();
        let (release, wait_release) = mpsc::channel();
        let finished = Arc::new(AtomicBool::new(false));
        let old_finished = Arc::clone(&finished);
        let mut app = Desktop::from_engine(
            true,
            Ok(stub_engine(move |request| {
                started.send(()).unwrap();
                wait_release.recv().unwrap();
                old_finished.store(true, Ordering::SeqCst);
                Ok(result_with_text(request, "旧推理结果"))
            })),
        );
        app.text = "编辑保留".into();
        app.history = history_entries(&["原历史"]);
        app.begin_request();
        app.submit_image(ImageInput::from_rgb8(1, 1, vec![1; 3]).unwrap());
        wait_started.recv_timeout(Duration::from_secs(2)).unwrap();
        let called = Arc::new(AtomicBool::new(false));
        let observed = Arc::clone(&called);
        app.reload_engine(move |_| {
            assert!(finished.load(Ordering::SeqCst), "新引擎不能先于旧推理退出");
            observed.store(true, Ordering::SeqCst);
            Ok(fake_engine())
        });
        assert!(matches!(app.phase, EnginePhase::Reloading));
        app.reload_engine(|_| panic!("不得重复重载"));
        app.drop_image(Path::new("A"));
        app.drop_image(Path::new("B"));
        assert_eq!(app.queued_drop.as_deref(), Some(Path::new("B")));
        app.poll_engine(&egui::Context::default());
        assert!(!called.load(Ordering::SeqCst));
        assert_eq!(app.text, "编辑保留");
        assert_eq!(history_texts(&app), ["原历史"]);
        app.loader = Some(
            image_load::Loader::spawn(|path| {
                assert_eq!(path, Path::new("B"));
                Ok(ImageInput::from_rgb8(1, 1, vec![9; 3]).unwrap())
            })
            .unwrap(),
        );
        release.send(()).unwrap();
        await_engine(&mut app);
        assert!(called.load(Ordering::SeqCst));
        await_decode(&mut app);
        await_ocr(&mut app);
        assert_eq!(app.generation, 3);
        assert_eq!(app.text, "9");
        assert_eq!(history_texts(&app), ["原历史", "9"]);
    }

    #[test]
    fn failed_reload_spawn_keeps_old_worker_until_a_later_background_shutdown() {
        let (started, wait_started) = mpsc::channel();
        let (release, wait_release) = mpsc::channel();
        let finished = Arc::new(AtomicBool::new(false));
        let old_finished = Arc::clone(&finished);
        let mut app = Desktop::from_engine(
            true,
            Ok(stub_engine(move |request| {
                started.send(()).unwrap();
                wait_release.recv().unwrap();
                old_finished.store(true, Ordering::SeqCst);
                Ok(result_with_text(request, "旧结果"))
            })),
        );
        app.text = "保留编辑".into();
        app.begin_request();
        app.submit_image(ImageInput::from_rgb8(1, 1, vec![1; 3]).unwrap());
        wait_started.recv_timeout(Duration::from_secs(2)).unwrap();
        app.reload_engine_with_spawn(
            |_| panic!("spawn 失败不得加载"),
            |_| Err(std::io::Error::other("测试线程启动失败")),
        );
        assert!(
            matches!(&app.phase, EnginePhase::Failed(EngineFailure::LoadFailed { detail }) if detail.contains("测试线程启动失败"))
        );
        assert!(
            app.engine.is_some(),
            "线程资源必须可恢复，不能在spawn错误时被Drop分离"
        );
        assert_eq!(app.text, "保留编辑");
        let called = Arc::new(AtomicBool::new(false));
        let observed = Arc::clone(&called);
        app.reload_engine(move |_| {
            assert!(finished.load(Ordering::SeqCst));
            observed.store(true, Ordering::SeqCst);
            Ok(fake_engine())
        });
        assert!(!called.load(Ordering::SeqCst));
        release.send(()).unwrap();
        await_engine(&mut app);
        assert!(called.load(Ordering::SeqCst));
        assert!(matches!(app.phase, EnginePhase::Ready));
    }

    #[test]
    fn worker_stopped_uses_dedicated_event_and_rejects_other_phases() {
        let mut app = Desktop::from_engine(true, Ok(fake_engine()));
        app.text = "文本".into();
        app.pending = Some(Generation(1));
        app.recognizing = true;
        app.worker_stopped("工作线程关闭详情");
        assert!(
            matches!(&app.phase, EnginePhase::Failed(EngineFailure::WorkerStopped { detail }) if detail == "工作线程关闭详情")
        );
        let model = app.feedback_model();
        assert_eq!(model.pill.label, "识别不可用");
        assert_eq!(model.alerts[0].title.as_deref(), Some("识别线程已停止"));
        assert_eq!(model.alerts[0].actions, [state::AlertAction::RetryLoad]);
        assert_eq!(app.text, "文本");
        assert_eq!(app.pending, None);
        assert!(app.engine.is_some());
        for phase in [
            EnginePhase::Loading,
            EnginePhase::Reloading,
            app.phase.clone(),
        ] {
            app.phase = phase.clone();
            app.pending = Some(Generation(2));
            app.worker_stopped("错误引擎通知");
            assert_eq!(app.phase, phase);
            assert_eq!(app.pending, Some(Generation(2)));
        }
    }

    #[test]
    fn feedback_dismiss_updates_original_source_and_reveal_failure_stays_visible() {
        let mut app = Desktop::from_engine(true, Ok(fake_engine()));
        app.pending = Some(Generation(1));
        app.receive(failure(1));
        app.accept_reveal_result(Err(OcrError::Backend("测试目录访问失败".into())));
        let model = app.feedback_model();
        assert_eq!(model.alerts.len(), 2);
        app.handle_feedback_action(Some(panels::feedback::FeedbackAction::Dismiss(1)), &model);
        assert!(app.operation_alerts.is_empty());
        assert!(app.last_completion.is_some());
        let model = app.feedback_model();
        app.handle_feedback_action(Some(panels::feedback::FeedbackAction::Dismiss(0)), &model);
        assert!(app.last_completion.is_none());
        assert!(app.feedback_model().alerts.is_empty());
        #[cfg(windows)]
        {
            app.shell.warnings.push("热键冲突测试".into());
            let model = app.feedback_model();
            app.handle_feedback_action(Some(panels::feedback::FeedbackAction::Dismiss(0)), &model);
            assert!(app.feedback_model().alerts.is_empty());
            assert_eq!(app.shell.warnings, ["热键冲突测试"]);
        }
    }

    #[test]
    fn copy_all_merged_history_and_auto_copy_share_character_count_toast() {
        let mut app = Desktop::from_engine(true, Ok(fake_engine()));
        app.text = "天\n若".into();
        app.history = history_entries(&["历史文字"]);
        let mut harness = harness_for(app);
        harness.run();
        assert_eq!(click_and_collect_copy(&mut harness, "复制全部"), ["天\n若"]);
        harness.get_by_label("已复制 3 个字符");
        assert_eq!(click_and_collect_copy(&mut harness, "合并复制"), ["天若"]);
        harness.get_by_label("已复制 2 个字符");
        harness.state_mut().show_history = true;
        harness.run();
        harness.get_by_label("历史文字").hover();
        harness.run();
        assert_eq!(click_and_collect_copy(&mut harness, "复制"), ["历史文字"]);
        harness.get_by_label("已复制 4 个字符");
        harness.state_mut().settings.auto_copy = true;
        harness.state_mut().settings.append_newline = true;
        harness.state_mut().begin_request();
        harness
            .state_mut()
            .submit_image(ImageInput::from_rgb8(1, 1, vec![7; 3]).unwrap());
        let mut copied = Vec::new();
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        loop {
            harness.step();
            copied.extend(copied_text(&harness));
            if harness.state().pending.is_none() {
                break;
            }
            assert!(std::time::Instant::now() < deadline);
            thread::yield_now();
        }
        assert_eq!(copied, ["7\n"]);
        harness.run_steps(2);
        harness.get_by_label("已复制 2 个字符");
        assert_eq!(harness.state().text, "7");
        assert!(copied_text(&harness).is_empty());
    }

    #[test]
    fn engine_load_runtime_classification_is_explicit_in_an_isolated_process() {
        const CASE: &str = "TIANRUO_T04B_LOAD_CASE";
        if let Ok(case) = env::var(CASE) {
            let root = env::temp_dir().join(format!("tianruo-load-stage-{}", std::process::id()));
            let mut settings = settings::Settings {
                directory: root.to_string_lossy().into_owned(),
                ..Default::default()
            };
            settings.model = ModelSize::Small;
            assert!(
                matches!(Engine::load(&settings), Err(EngineFailure::ModelMissing { missing, .. }) if missing.len() == 3)
            );
            let det = root.join(settings.model.directory_name("det"));
            let rec = root.join(settings.model.directory_name("rec"));
            std::fs::create_dir_all(&det).unwrap();
            std::fs::create_dir_all(&rec).unwrap();
            for file in [
                det.join("inference.onnx"),
                rec.join("inference.onnx"),
                rec.join("inference.yml"),
            ] {
                std::fs::write(file, b"invalid model").unwrap();
            }
            let result = Engine::load(&settings);
            if case == "runtime" {
                assert!(matches!(result, Err(EngineFailure::Runtime { .. })));
            } else {
                assert!(matches!(result, Err(EngineFailure::LoadFailed { .. })));
            }
            std::fs::remove_dir_all(root).unwrap();
            return;
        }
        let mut cases = vec![(
            "runtime",
            env::temp_dir().join("tianruo-absent-runtime.dll"),
        )];
        if let Some(dll) = env::var_os("ORT_DYLIB_PATH")
            .map(PathBuf::from)
            .filter(|path| path.is_file())
        {
            cases.push(("model", dll));
        }
        for (case, dll) in cases {
            let output = std::process::Command::new(env::current_exe().unwrap())
                .args([
                    "--exact",
                    "tests::engine_load_runtime_classification_is_explicit_in_an_isolated_process",
                    "--nocapture",
                ])
                .env(CASE, case)
                .env("ORT_DYLIB_PATH", dll)
                .env_remove("TIANRUO_PADDLE_MODELS")
                .env_remove("TIANRUO_OCR_MODEL")
                .env_remove("TIANRUO_TEXTLINE_ORIENTATION_MODEL")
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{case}: {}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }

    fn wait_until(mut ready: impl FnMut() -> bool) {
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while !ready() {
            assert!(
                std::time::Instant::now() < deadline,
                "background job timed out"
            );
            thread::yield_now();
        }
    }

    fn await_engine(app: &mut Desktop) {
        let ctx = egui::Context::default();
        wait_until(|| {
            app.poll_engine(&ctx);
            !matches!(app.phase, EnginePhase::Loading | EnginePhase::Reloading)
        });
    }

    fn await_decode(app: &mut Desktop) {
        let ctx = egui::Context::default();
        wait_until(|| {
            app.poll_image(&ctx);
            app.decoding.is_none()
        });
    }

    fn await_ocr(app: &mut Desktop) {
        let Some(engine) = &app.engine else {
            panic!("{:?}", app.issue())
        };
        let result = engine.worker.recv_timeout(Duration::from_secs(30)).unwrap();
        app.receive(result);
    }

    #[test]
    fn blocked_load_allows_edit_and_repaint_then_retries_with_new_settings() {
        let (release, blocked) = mpsc::channel();
        let mut app = Desktop::default();
        app.reload_engine(move |_| {
            blocked.recv().unwrap();
            Err(EngineFailure::LoadFailed {
                detail: "missing model".into(),
            })
        });
        app.reload_engine(|_| Ok(fake_engine()));
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        let mut output = ctx.run_ui(Default::default(), |ui| {
            app.poll_engine(&ctx);
            app.text = "天\n若".into();
            app.merge_text();
            app.editor(ui);
        });
        output.textures_delta.clear();
        assert!(
            output.viewport_output[&egui::ViewportId::ROOT].repaint_delay
                <= Duration::from_millis(50)
        );
        assert!(matches!(
            app.phase,
            EnginePhase::Loading | EnginePhase::Reloading
        ));
        assert!(!app.can_capture());
        release.send(()).unwrap();
        await_engine(&mut app);
        assert!(matches!(app.phase, EnginePhase::Failed(_)));
        assert!(app.issue().as_ref().unwrap().contains("missing model"));
        app.settings.cpu_threads = 3;
        app.reload_engine(|settings| {
            assert_eq!(settings.cpu_threads, 3);
            Ok(fake_engine())
        });
        await_engine(&mut app);
        assert!(matches!(app.phase, EnginePhase::Ready));
        assert_eq!(app.issue(), None);
        assert_eq!(app.text, "天若");
        assert!(!app.can_capture());
        app.capture_available = true;
        assert!(app.can_capture());
        app.begin_request();
        app.submit_image(ImageInput::from_rgb8(1, 1, vec![7; 3]).unwrap());
        await_ocr(&mut app);
        assert_eq!(app.text, "7");
    }

    #[test]
    fn loading_keeps_only_the_latest_drop_until_ready() {
        let (tx, rx) = mpsc::channel();
        let loader = image_load::Loader::spawn(|path| {
            assert_eq!(path, Path::new("B"));
            Ok(ImageInput::from_rgb8(1, 1, vec![9; 3]).unwrap())
        })
        .unwrap();
        let mut app = Desktop {
            phase: EnginePhase::Loading,
            engine_load: Some(rx),
            loader: Some(loader),
            ..Default::default()
        };
        app.drop_image(Path::new("A"));
        app.drop_image(Path::new("B"));
        assert!(app.decoding.is_none());
        tx.send(Ok(fake_engine())).unwrap();
        await_engine(&mut app);
        assert!(app.queued_drop.is_none());
        assert_eq!(app.pending, Some(Generation(2)));
        await_decode(&mut app);
        await_ocr(&mut app);
        assert_eq!(app.text, "9");
    }

    #[test]
    fn editing_or_load_failure_cancels_a_queued_drop() {
        for edit in [true, false] {
            let (tx, rx) = mpsc::channel();
            let mut app = Desktop {
                phase: EnginePhase::Loading,
                engine_load: Some(rx),
                text: "已编辑".into(),
                ..Default::default()
            };
            app.drop_image(Path::new("A"));
            if edit {
                app.merge_text();
                tx.send(Ok(fake_engine())).unwrap();
            } else {
                tx.send(Err(EngineFailure::LoadFailed {
                    detail: "missing model".into(),
                }))
                .unwrap();
            }
            await_engine(&mut app);
            assert!(app.queued_drop.is_none());
            assert!(app.decoding.is_none());
            assert!(app.pending.is_none());
            assert_eq!(app.text, "已编辑");
            assert_eq!(app.issue().is_none(), edit);
        }
    }

    #[test]
    fn model_preflight_reports_resolved_files_and_optional_orientation() {
        let root = env::temp_dir().join(format!("tianruo-preflight-{}", std::process::id()));
        let size = ModelSize::Tiny;
        let det = root.join(size.directory_name("det"));
        let rec = root.join(size.directory_name("rec"));
        let orientation = root.join("orientation.onnx");
        std::fs::create_dir(&root).unwrap();
        std::fs::create_dir(&det).unwrap();
        std::fs::create_dir(&rec).unwrap();
        let failure = check_model_files(&root, size, None).unwrap_err();
        assert!(matches!(failure, EngineFailure::ModelMissing { .. }));
        let message = failure.alert().mono_paths.join("\n");
        for file in [
            det.join("inference.onnx"),
            rec.join("inference.onnx"),
            rec.join("inference.yml"),
        ] {
            assert!(message.contains(&file.display().to_string()));
            std::fs::File::create(file).unwrap();
        }
        check_model_files(&root, size, None).unwrap();
        let failure = check_model_files(&root, size, Some(&orientation)).unwrap_err();
        let message = failure.alert().mono_paths.join("\n");
        assert!(message.contains(&orientation.display().to_string()));
        std::fs::File::create(&orientation).unwrap();
        check_model_files(&root, size, Some(&orientation)).unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn blocked_decode_replaces_queued_drop_and_only_submits_latest() {
        let (release, blocked) = mpsc::channel();
        let (started, paths) = mpsc::channel();
        let loader = image_load::Loader::spawn(move |path| {
            started.send(path.to_owned()).unwrap();
            if path == Path::new("A") {
                blocked.recv().unwrap();
            }
            let value = if path == Path::new("C") { 3 } else { 1 };
            Ok(ImageInput::from_rgb8(1, 1, vec![value; 3]).unwrap())
        })
        .unwrap();
        let mut app = Desktop {
            phase: EnginePhase::Ready,
            engine: Some(fake_engine()),
            loader: Some(loader),
            ..Default::default()
        };
        app.drop_image(Path::new("A"));
        assert_eq!(
            paths.recv_timeout(Duration::from_secs(2)).unwrap(),
            Path::new("A")
        );
        app.drop_image(Path::new("B"));
        app.drop_image(Path::new("C"));
        assert_eq!(app.pending, Some(Generation(3)));
        release.send(()).unwrap();
        await_decode(&mut app);
        assert_eq!(paths.try_iter().collect::<Vec<_>>(), [Path::new("C")]);
        await_ocr(&mut app);
        assert_eq!(app.text, "3");
        assert_eq!(app.issue(), None);
    }

    #[test]
    fn editing_discards_late_decode_success_and_failure() {
        let mut app = Desktop {
            phase: EnginePhase::Ready,
            engine: Some(fake_engine()),
            ..Default::default()
        };
        for result in [
            Ok(ImageInput::from_rgb8(1, 1, vec![1; 3]).unwrap()),
            Err("corrupt".into()),
        ] {
            let (reply, decoding) = mpsc::channel();
            app.begin_request();
            app.decoding = Some(decoding);
            app.text = "已编辑".into();
            app.merge_text();
            reply.send(result).unwrap();
            await_decode(&mut app);
            assert_eq!(app.pending, None);
            assert_eq!(app.issue(), None);
            assert_eq!(app.text, "已编辑");
        }
    }

    fn fixture_app() -> Desktop {
        let mut app = Desktop::default();
        app.reload_engine(Engine::load);
        await_engine(&mut app);
        assert!(matches!(app.phase, EnginePhase::Ready), "{:?}", app.issue());
        app
    }

    #[test]
    #[ignore = "requires official PP-OCRv6 model files and an OCR image fixture"]
    fn recognize_dropped_fixture() {
        let path = env::var_os("TIANRUO_OCR_FIXTURE")
            .expect("set TIANRUO_OCR_FIXTURE to a PNG or JPEG image");
        let mut app = fixture_app();
        let path = Path::new(&path);
        app.drop_image(path);
        app.drop_image(path);
        assert_eq!(app.pending, Some(Generation(2)));
        await_decode(&mut app);
        assert_eq!(app.issue(), None);
        await_ocr(&mut app);
        assert_eq!(app.issue(), None);
        assert_eq!(app.pending, None);
        assert!(!app.text.is_empty());
        let previous = app.text.clone();
        app.drop_image(&path.join("missing.png"));
        await_decode(&mut app);
        assert!(app.issue().is_some());
        assert_eq!(app.text, previous);
    }

    #[test]
    #[ignore = "requires official PP-OCRv6 small model files"]
    fn committed_fixture_matches_expected_text() {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ocr_sample.png");
        let mut app = fixture_app();
        app.drop_image(&fixture);
        await_decode(&mut app);
        assert_eq!(app.issue(), None);
        await_ocr(&mut app);
        assert_eq!(app.issue(), None);
        assert_eq!(app.text, "天若 OCR 测试样例 2026\n第二行：实机验收 ABC 123");
    }
}
