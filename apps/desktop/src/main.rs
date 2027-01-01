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
use std::{
    collections::VecDeque,
    env,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::Duration,
};
use tianruo_core::{Generation, ImageInput, OcrCompletion, OcrOptions, OcrRequest, OcrWorker};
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
    options: OcrOptions,
    worker: OcrWorker,
}

fn check_model_files(
    root: &Path,
    size: ModelSize,
    orientation: Option<&Path>,
) -> Result<(), String> {
    let detector = root.join(size.directory_name("det"));
    let recognizer = root.join(size.directory_name("rec"));
    let required = [
        detector.join("inference.onnx"),
        recognizer.join("inference.onnx"),
        recognizer.join("inference.yml"),
    ];
    let missing: Vec<_> = required
        .iter()
        .map(PathBuf::as_path)
        .chain(orientation)
        .filter(|path| !path.is_file())
        .map(|path| path.display().to_string())
        .collect();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "请检查模型目录和以下缺失或不可访问的文件：\n{}",
            missing.join("\n")
        ))
    }
}

impl Engine {
    fn load(settings: &settings::Settings) -> Result<Self, Box<dyn std::error::Error>> {
        let (size, root) = settings.model()?;
        let orientation = env::var_os("TIANRUO_TEXTLINE_ORIENTATION_MODEL").map(PathBuf::from);
        check_model_files(&root, size, orientation.as_deref())?;
        let backend = PaddleOcr::load_with_orientation(
            root,
            size,
            settings.cpu_threads,
            orientation.as_deref(),
        )?;
        Ok(Self {
            size,
            options: backend.options(),
            worker: OcrWorker::spawn(backend)?,
        })
    }
}

#[derive(Default)]
enum EngineState {
    Loading(Receiver<Result<Engine, String>>),
    Ready(Engine),
    #[default]
    Failed,
}

#[derive(Default)]
struct Desktop {
    #[cfg(windows)]
    shell: shell::Shell,
    engine: EngineState,
    queued_drop: Option<PathBuf>,
    loader: Option<image_load::Loader>,
    decoding: Option<Receiver<Result<ImageInput, String>>>,
    capture: capture::Capture,
    capture_available: bool,
    generation: u64,
    pending: Option<Generation>,
    text: String,
    reset_editor: bool,
    history: VecDeque<String>,
    show_history: bool,
    search: editor::Search,
    settings: settings::Settings,
    show_settings: bool,
    settings_status: Option<String>,
    legacy_path: String,
    legacy_preview: legacy_config::Preview,
    show_legacy_import: bool,
    error: Option<String>,
}

impl Desktop {
    fn start(capture_available: bool) -> Self {
        let mut app = Self {
            capture_available,
            ..Default::default()
        };
        match settings::Settings::load() {
            Ok(settings) => app.settings = settings,
            Err(error) => {
                app.settings_status = Some(format!("读取设置失败：{error}"));
                app.show_settings = true;
            }
        }
        #[cfg(windows)]
        {
            app.shell = shell::Shell::start();
        }
        app.load_engine(Engine::load);
        app
    }

    #[cfg(test)]
    fn from_engine(
        capture_available: bool,
        engine: Result<Engine, Box<dyn std::error::Error>>,
    ) -> Self {
        let mut app = Self {
            capture_available,
            ..Default::default()
        };
        match engine {
            Ok(engine) => app.engine = EngineState::Ready(engine),
            Err(error) => app.engine_failed(format!("初始化失败：{error}")),
        }
        app
    }

    fn load_engine(
        &mut self,
        load: impl FnOnce(&settings::Settings) -> Result<Engine, Box<dyn std::error::Error>>
        + Send
        + 'static,
    ) {
        if !matches!(self.engine, EngineState::Failed) {
            return;
        }
        let settings = self.settings.clone();
        let (tx, result) = mpsc::channel();
        self.error = None;
        match thread::Builder::new()
            .name("tianruo-engine".into())
            .spawn(move || {
                let _ = tx.send(load(&settings).map_err(|error| error.to_string()));
            }) {
            Ok(_) => self.engine = EngineState::Loading(result),
            Err(error) => self.error = Some(format!("无法启动初始化线程：{error}")),
        }
    }

    fn poll_engine(&mut self, ctx: &egui::Context) {
        let EngineState::Loading(result) = &self.engine else {
            return;
        };
        if self.pending.is_none() {
            self.queued_drop = None;
        }
        match result.try_recv() {
            Ok(Ok(engine)) => {
                self.engine = EngineState::Ready(engine);
                if let Some(path) = self.queued_drop.take() {
                    self.decode_image(&path);
                }
                #[cfg(windows)]
                if self.can_capture() {
                    self.shell.enable_hotkey();
                }
            }
            Ok(Err(error)) => self.engine_failed(format!("初始化失败：{error}")),
            Err(TryRecvError::Disconnected) => self.engine_failed("初始化线程已停止".into()),
            Err(TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(50)),
        }
    }

    fn engine_failed(&mut self, error: String) {
        self.engine = EngineState::Failed;
        self.queued_drop = None;
        self.pending = None;
        self.error = Some(error);
    }

    fn can_capture(&self) -> bool {
        self.capture_available
            && matches!(self.engine, EngineState::Ready(_))
            && matches!(self.capture, capture::Capture::Idle)
    }

    fn start_capture(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        self.pending = None;
        self.decoding = None;
        match capture::Capture::start(ctx, frame) {
            Ok(capture) => {
                self.capture = capture;
                self.error = None;
            }
            Err(error) => self.error = Some(format!("截图失败：{error}")),
        }
    }

    fn begin_request(&mut self) {
        self.cancel_ocr();
        self.generation += 1;
        self.pending = Some(Generation(self.generation));
        self.error = None;
    }

    /// 取消只清当前请求，已有文本与历史保持原样。
    fn cancel_ocr(&mut self) {
        if let (EngineState::Ready(engine), Some(generation)) = (&self.engine, self.pending) {
            engine.worker.cancel(generation);
        }
        self.pending = None;
        self.decoding = None;
        self.queued_drop = None;
    }

    fn drop_image(&mut self, path: &Path) {
        if matches!(self.engine, EngineState::Failed) {
            return;
        }
        self.begin_request();
        if matches!(self.engine, EngineState::Loading(_)) {
            self.queued_drop = Some(path.to_owned());
            return;
        }
        self.decode_image(path);
    }

    fn decode_image(&mut self, path: &Path) {
        if self.loader.is_none() {
            match image_load::Loader::spawn(|path| read_image(path).map_err(|e| e.to_string())) {
                Ok(loader) => self.loader = Some(loader),
                Err(error) => {
                    self.pending = None;
                    self.error = Some(format!("无法启动图片线程：{error}"));
                    return;
                }
            }
        }
        self.decoding = Some(self.loader.as_ref().unwrap().submit(path));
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
                self.error = Some(format!("无法读取图片：{error}"));
            }
        }
    }

    fn submit_image(&mut self, image: ImageInput) {
        let (EngineState::Ready(engine), Some(generation)) = (&self.engine, self.pending) else {
            return;
        };
        let request = OcrRequest {
            generation,
            image,
            options: engine.options,
        };
        if engine.worker.submit(request).is_err() {
            self.engine_failed("识别线程已停止".into());
        }
    }

    fn receive(&mut self, completion: OcrCompletion) -> Option<String> {
        if self.pending? != completion.generation {
            return None;
        }
        self.pending = None;
        let mut text = match completion.result {
            Ok(result) => result.text(),
            Err(error) => {
                self.error = Some(error.to_string());
                return None;
            }
        };
        if self.settings.merge_lines {
            text = tianruo_core::merge_lines(&text);
        }
        if text.trim().is_empty() {
            self.error = Some("未识别到文字".into());
            return None;
        }
        self.error = None;
        self.search.reset();
        self.reset_editor = true;
        self.history.push_back(text.clone());
        self.trim_history();
        self.text = text;
        self.settings.auto_copy.then(|| {
            let mut copy = self.text.clone();
            if self.settings.append_newline {
                copy.push('\n');
            }
            copy
        })
    }

    fn trim_history(&mut self) {
        while self.history.len() > self.settings.history_limit {
            self.history.pop_front();
        }
    }

    fn windows(&mut self, ctx: &egui::Context) {
        egui::Window::new("设置")
            .open(&mut self.show_settings)
            .vscroll(true)
            .default_width(380.0)
            .show(ctx, |ui| self.settings.ui(ui, &mut self.settings_status));
        self.trim_history();
        egui::Window::new("导入旧版 OCR2 参数")
            .open(&mut self.show_legacy_import)
            .vscroll(true)
            .default_width(420.0)
            .show(ctx, |ui| {
                let path = ui
                    .label("输入旧版 Data/my.Config 的路径。只读取 OCR2 检测参数，不修改源文件。");
                if ui
                    .text_edit_singleline(&mut self.legacy_path)
                    .labelled_by(path.id)
                    .changed()
                {
                    self.legacy_preview.clear();
                }
                if ui.button("读取并预览").clicked() {
                    self.legacy_preview
                        .request(PathBuf::from(&self.legacy_path));
                }
                if self.legacy_preview.poll() {
                    ctx.request_repaint_after(Duration::from_millis(50));
                }
                if let Some(config) = self.legacy_preview.config {
                    if let (Some(original), Some(limit)) =
                        (config.det_limit_side_len, config.detection_limit())
                    {
                        if original == limit {
                            ui.label(format!("检测边长：{limit}"));
                        } else {
                            ui.label(format!("检测边长：旧版 {original}，已调整为上限 {limit}"));
                        }
                    }
                    for (label, value) in [
                        ("框分数阈值", config.det_box_score_threshold),
                        ("二值化阈值", config.det_binary_threshold),
                        ("扩张比例", config.det_unclip_ratio),
                    ] {
                        if let Some(value) = value {
                            ui.label(format!("{label}：{value}"));
                        }
                    }
                    if ui.button("应用到当前会话").clicked() {
                        if let EngineState::Ready(engine) = &mut self.engine {
                            engine.options = config.apply_to(engine.options);
                            self.legacy_preview.status = Some("旧版参数已应用到当前会话");
                            self.legacy_preview.config = None;
                        } else {
                            self.legacy_preview.status = Some("OCR 引擎尚未就绪，无法应用参数");
                        }
                    }
                }
                if let Some(status) = self.legacy_preview.status {
                    ui.label(status);
                }
            });
        egui::Window::new("识别历史")
            .open(&mut self.show_history)
            .default_width(380.0)
            .show(ctx, |ui| {
                if self.history.is_empty() {
                    ui.label("本次会话还没有识别记录");
                    return;
                }
                if ui.button("清空历史").clicked() {
                    self.history.clear();
                }
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for text in self.history.iter().rev() {
                        ui.separator();
                        if ui.button("复制").clicked() {
                            ctx.copy_text(text.clone());
                        }
                        ui.label(text);
                    }
                });
            });
    }
}

impl eframe::App for Desktop {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_engine(ctx);
        #[cfg(windows)]
        self.poll_shell(ctx, _frame);
        match self.capture.poll(ctx) {
            Ok(Some(image)) => {
                self.begin_request();
                self.submit_image(image);
            }
            Ok(None) => {}
            Err(error) => self.error = Some(format!("截图失败：{error}")),
        }
        if !matches!(self.capture, capture::Capture::Idle) {
            return;
        }
        let files = ctx.input_mut(|input| std::mem::take(&mut input.raw.dropped_files));
        if let Some(file) = files.last() {
            self.drop_image(file.path());
        }
        self.poll_image(ctx);
        let EngineState::Ready(engine) = &self.engine else {
            return;
        };
        while let Some((generation, _event)) = engine.worker.try_recv_event() {
            if self.pending == Some(generation) {
                // T04B 在此保存阶段供反馈区展示；当前只触发最小重绘。
                ctx.request_repaint();
            }
        }
        match engine.worker.try_recv() {
            Ok(result) => {
                if result
                    .result
                    .as_ref()
                    .is_err_and(|error| error.is_cancelled())
                {
                    if self.pending == Some(result.generation) {
                        self.pending = None;
                    }
                    return;
                }
                if let Some(text) = self.receive(result) {
                    ctx.copy_text(text);
                }
            }
            Err(TryRecvError::Disconnected) => {
                self.engine_failed("识别线程已停止".into());
            }
            Err(TryRecvError::Empty) if self.pending.is_some() => {
                ctx.request_repaint_after(std::time::Duration::from_millis(50));
            }
            Err(TryRecvError::Empty) => {}
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ui, |ui| {
            if !matches!(self.capture, capture::Capture::Idle) {
                return;
            }
            ui.horizontal_wrapped(|ui| {
                #[cfg(windows)]
                let label = self.shell.capture_label();
                #[cfg(not(windows))]
                let label = "截图识别（仅 Windows）";
                if ui
                    .add_enabled(self.can_capture(), egui::Button::new(label))
                    .clicked()
                {
                    self.start_capture(ui.ctx(), frame);
                }
                if ui
                    .add_enabled(!self.text.is_empty(), egui::Button::new("复制全部"))
                    .clicked()
                {
                    ui.ctx().copy_text(self.text.clone());
                }
                if ui
                    .add_enabled(!self.text.is_empty(), egui::Button::new("合并复制"))
                    .clicked()
                {
                    ui.ctx().copy_text(tianruo_core::merge_lines(&self.text));
                }
                if ui
                    .add_enabled(!self.text.is_empty(), egui::Button::new("合并断行"))
                    .clicked()
                {
                    self.merge_text();
                }
                ui.toggle_value(&mut self.search.open, "查找替换");
                ui.toggle_value(&mut self.show_history, "历史");
                ui.toggle_value(&mut self.show_settings, "设置");
                ui.toggle_value(&mut self.show_legacy_import, "导入旧版参数");
            });
            if let EngineState::Ready(engine) = &self.engine {
                let status = if self.decoding.is_some() {
                    "正在读取图片…"
                } else if self.pending.is_some() {
                    "正在识别…"
                } else {
                    "拖入 PNG 或 JPEG 图片识别"
                };
                ui.label(format!("PP-OCRv6 {:?} · {status}", engine.size));
            } else if matches!(self.engine, EngineState::Loading(_)) {
                ui.label("PP-OCRv6 · 正在加载模型…");
                if let Some(path) = &self.queued_drop {
                    ui.label(format!("等待识别：{}", path.display()));
                }
            } else {
                ui.label("PP-OCRv6 · 模型未加载");
                if ui.button("重试加载模型").clicked() {
                    self.load_engine(Engine::load);
                    ui.ctx().request_repaint();
                }
            }
            if cfg!(windows) && !self.capture_available {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    "当前进程未处于 Per-Monitor V2 DPI 模式，截图已禁用",
                );
            }
            #[cfg(windows)]
            for warning in &self.shell.warnings {
                ui.colored_label(ui.visuals().warn_fg_color, warning);
            }
            if let Some(error) = &self.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            ui.separator();
            self.editor(ui);
            self.windows(ui.ctx());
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
            .allow_missing_glyphs()
            .build_eframe(move |_| app)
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
    fn model_load_failure_shows_error_and_disables_actions() {
        let mut harness = harness_for(Desktop::from_engine(true, Err("模型文件缺失".into())));
        harness.run();
        harness.get_by_label("PP-OCRv6 · 模型未加载");
        harness.get_by_label("初始化失败：模型文件缺失");
        assert!(
            harness
                .get_by_label(capture_button_label())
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
                .get_by_label(capture_button_label())
                .accesskit_node()
                .is_disabled()
        );
    }

    #[test]
    fn loaded_model_ui_reports_size_and_enables_capture_only() {
        let engine = stub_engine(text_result("ok"));
        let mut harness = harness_for(Desktop::from_engine(true, Ok(engine)));
        harness.run();
        harness.get_by_label("PP-OCRv6 Small · 拖入 PNG 或 JPEG 图片识别");
        assert!(
            !harness
                .get_by_label(capture_button_label())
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
            engine: EngineState::Ready(stub_engine(text_result("第一行\n第二行"))),
            ..Default::default()
        });
        harness.run();
        drop_file(&mut harness, &test_png());
        pump_until(&mut harness, Duration::from_secs(10), |app| {
            app.pending.is_none() && !app.text.is_empty()
        });
        assert_eq!(harness.state().text, "第一行\n第二行");
        assert_eq!(harness.state().error, None);
        harness.run();
        harness.get_by_label("PP-OCRv6 Small · 拖入 PNG 或 JPEG 图片识别");
        let editor = harness.get_by_role(egui::accesskit::Role::MultilineTextInput);
        assert_eq!(editor.value().as_deref(), Some("第一行\n第二行"));

        let copied = click_and_collect_copy(&mut harness, "复制全部");
        assert_eq!(copied, ["第一行\n第二行"]);
    }

    #[test]
    fn new_ocr_does_not_inherit_a_search_selection() {
        use egui::accesskit::Role;
        let mut harness = harness_for(Desktop {
            engine: EngineState::Ready(stub_engine(text_result("Invoice 12345 paid"))),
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
            engine: EngineState::Ready(stub_engine(text_result("ok"))),
            text: "已有文本".into(),
            ..Default::default()
        });
        harness.run();
        let path = test_file("notes.txt", b"not an image");
        drop_file(&mut harness, &path);
        pump_until(&mut harness, Duration::from_secs(5), |app| {
            app.error.is_some()
        });
        let error = harness
            .state()
            .error
            .clone()
            .expect("read error must be reported");
        assert!(error.starts_with("无法读取图片："), "{error}");
        assert_eq!(harness.state().text, "已有文本");
        assert_eq!(harness.state().pending, None);
        harness.run();
        harness.get_by_label_contains("无法读取图片");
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
            engine: EngineState::Ready(stub_engine(|_| Err(OcrError::Backend("识别失败".into())))),
            text: "保留".into(),
            ..Default::default()
        });
        harness.run();
        drop_file(&mut harness, &test_png());
        pump_until(&mut harness, Duration::from_secs(10), |app| {
            app.error.is_some()
        });
        assert_eq!(harness.state().error.as_deref(), Some("识别失败"));
        assert_eq!(harness.state().text, "保留");
        assert_eq!(harness.state().pending, None);
        harness.run();
        harness.get_by_label("识别失败");
    }

    #[test]
    fn empty_ocr_result_reports_no_text() {
        let mut harness = harness_for(Desktop {
            engine: EngineState::Ready(stub_engine(|request| {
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
            app.error.is_some()
        });
        assert_eq!(harness.state().error.as_deref(), Some("未识别到文字"));
        assert_eq!(harness.state().text, "");
        harness.run();
        harness.get_by_label("未识别到文字");
    }

    #[test]
    fn editing_text_clears_pending_and_late_result_is_ignored() {
        let (started, wait_started) = std::sync::mpsc::channel();
        let (release, wait_release) = std::sync::mpsc::channel();
        let mut harness = harness_for(Desktop {
            engine: EngineState::Ready(stub_engine(move |request| {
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
        harness.get_by_label("PP-OCRv6 Small · 正在识别…");

        let editor = harness.get_by_role(egui::accesskit::Role::MultilineTextInput);
        editor.click();
        editor.type_text("手工输入");
        pump_until(&mut harness, Duration::from_secs(5), |app| {
            app.text == "手工输入"
        });
        assert_eq!(harness.state().text, "手工输入");
        assert_eq!(harness.state().pending, None);

        release.send(()).unwrap();
        let EngineState::Ready(engine) = &harness.state().engine else {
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
        assert_eq!(harness.state().error, None);
    }

    #[test]
    fn rapid_drops_keep_only_the_latest_result() {
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let started = Arc::new(AtomicBool::new(false));
        let backend_gate = Arc::clone(&gate);
        let backend_started = Arc::clone(&started);
        let mut harness = harness_for(Desktop {
            engine: EngineState::Ready(stub_engine(move |request| {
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
        harness.get_by_label("PP-OCRv6 Small · 正在识别…");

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
        assert_eq!(harness.state().error, None);
        harness.run();
        harness.get_by_label("PP-OCRv6 Small · 拖入 PNG 或 JPEG 图片识别");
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
        assert_eq!(app.error, None);
        assert_eq!(app.text, "已编辑");
        app.receive(failure(2));
        assert_eq!(app.text, "已编辑");
        assert_eq!(app.error.as_deref(), Some("识别失败"));
        assert_eq!(app.pending, None);

        app.pending = Some(Generation(3));
        app.receive(result(3, ""));
        assert_eq!(app.text, "已编辑");
        assert_eq!(app.error.as_deref(), Some("未识别到文字"));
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
        assert_eq!(app.history.front().unwrap(), "2");
        assert_eq!(app.history.back().unwrap(), "21");
    }

    #[test]
    fn lowering_history_limit_keeps_newest_entries_before_next_result() {
        let mut app = Desktop {
            history: ["一", "二", "三", "四"].map(String::from).into(),
            show_settings: true,
            ..Default::default()
        };
        app.settings.history_limit = 2;
        let ctx = egui::Context::default();
        ctx.run_ui(Default::default(), |_| app.windows(&ctx))
            .textures_delta
            .clear();
        assert_eq!(app.history, ["三", "四"]);
    }

    #[test]
    fn settings_and_import_paths_are_named_and_actions_scroll_into_view() {
        for legacy in [false, true] {
            let mut app = Desktop {
                show_settings: !legacy,
                show_legacy_import: legacy,
                settings_status: Some("已保存设置".into()),
                ..Default::default()
            };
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
            assert!(harness.get_by_label(action).rect().bottom() <= 200.);
        }
    }

    #[test]
    fn settings_and_legacy_windows_show_only_their_own_status() {
        let mut app = Desktop {
            settings_status: Some("已保存设置".into()),
            ..Default::default()
        };
        app.legacy_preview.status = Some("正在读取旧版配置…");
        for settings_open in [true, false] {
            app.show_settings = settings_open;
            app.show_legacy_import = !settings_open;
            let ctx = egui::Context::default();
            ctx.enable_accesskit();
            // egui sizes each new window in an invisible first frame.
            ctx.run_ui(Default::default(), |_| app.windows(&ctx))
                .textures_delta
                .clear();
            let mut output = ctx.run_ui(Default::default(), |_| app.windows(&ctx));
            output.textures_delta.clear();
            let tree = output.platform_output.accesskit_update.unwrap();
            let displayed = |status| {
                tree.nodes
                    .iter()
                    .any(|(_, node)| node.value() == Some(status))
            };
            assert_eq!(displayed("已保存设置"), settings_open);
            assert_eq!(displayed("正在读取旧版配置…"), !settings_open);
        }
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
                assert_eq!(app.history[0], "文字");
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
            !matches!(app.engine, EngineState::Loading(_))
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
        let EngineState::Ready(engine) = &app.engine else {
            panic!("{:?}", app.error)
        };
        let result = engine.worker.recv_timeout(Duration::from_secs(30)).unwrap();
        app.receive(result);
    }

    #[test]
    fn blocked_load_allows_edit_and_repaint_then_retries_with_new_settings() {
        let (release, blocked) = mpsc::channel();
        let mut app = Desktop::default();
        app.load_engine(move |_| {
            blocked.recv().unwrap();
            Err("missing model".into())
        });
        app.load_engine(|_| Ok(fake_engine()));
        let ctx = egui::Context::default();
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
        assert!(matches!(app.engine, EngineState::Loading(_)));
        assert!(!app.can_capture());
        release.send(()).unwrap();
        await_engine(&mut app);
        assert!(matches!(app.engine, EngineState::Failed));
        assert!(app.error.as_ref().unwrap().contains("missing model"));
        app.settings.cpu_threads = 3;
        app.load_engine(|settings| {
            assert_eq!(settings.cpu_threads, 3);
            Ok(fake_engine())
        });
        await_engine(&mut app);
        assert!(matches!(app.engine, EngineState::Ready(_)));
        assert_eq!(app.error, None);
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
            engine: EngineState::Loading(rx),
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
                engine: EngineState::Loading(rx),
                text: "已编辑".into(),
                ..Default::default()
            };
            app.drop_image(Path::new("A"));
            if edit {
                app.merge_text();
                tx.send(Ok(fake_engine())).unwrap();
            } else {
                tx.send(Err("missing model".into())).unwrap();
            }
            await_engine(&mut app);
            assert!(app.queued_drop.is_none());
            assert!(app.decoding.is_none());
            assert!(app.pending.is_none());
            assert_eq!(app.text, "已编辑");
            assert_eq!(app.error.is_none(), edit);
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
        let message = check_model_files(&root, size, None).unwrap_err();
        for file in [
            det.join("inference.onnx"),
            rec.join("inference.onnx"),
            rec.join("inference.yml"),
        ] {
            assert!(message.contains(&file.display().to_string()));
            std::fs::File::create(file).unwrap();
        }
        check_model_files(&root, size, None).unwrap();
        let message = check_model_files(&root, size, Some(&orientation)).unwrap_err();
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
            engine: EngineState::Ready(fake_engine()),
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
        assert_eq!(app.error, None);
    }

    #[test]
    fn editing_discards_late_decode_success_and_failure() {
        let mut app = Desktop {
            engine: EngineState::Ready(fake_engine()),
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
            assert_eq!(app.error, None);
            assert_eq!(app.text, "已编辑");
        }
    }

    fn fixture_app() -> Desktop {
        let mut app = Desktop::default();
        app.load_engine(Engine::load);
        await_engine(&mut app);
        assert!(
            matches!(app.engine, EngineState::Ready(_)),
            "{:?}",
            app.error
        );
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
        assert_eq!(app.error, None);
        await_ocr(&mut app);
        assert_eq!(app.error, None);
        assert_eq!(app.pending, None);
        assert!(!app.text.is_empty());
        let previous = app.text.clone();
        app.drop_image(&path.join("missing.png"));
        await_decode(&mut app);
        assert!(app.error.is_some());
        assert_eq!(app.text, previous);
    }

    #[test]
    #[ignore = "requires official PP-OCRv6 small model files"]
    fn committed_fixture_matches_expected_text() {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ocr_sample.png");
        let mut app = fixture_app();
        app.drop_image(&fixture);
        await_decode(&mut app);
        assert_eq!(app.error, None);
        await_ocr(&mut app);
        assert_eq!(app.error, None);
        assert_eq!(app.text, "天若 OCR 测试样例 2026\n第二行：实机验收 ABC 123");
    }
}
