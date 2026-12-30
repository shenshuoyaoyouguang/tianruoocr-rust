mod capture;
#[cfg(any(windows, test))]
mod shell;

use eframe::egui;
use image::ImageDecoder;
use std::{
    env,
    path::{Path, PathBuf},
    sync::mpsc::TryRecvError,
};
use tianruo_core::{
    Generation, ImageInput, OcrError, OcrOptions, OcrRequest, OcrResult, OcrWorker, PixelFormat,
};
use tianruo_paddle_ocr::{ModelSize, PaddleOcr};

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
            .with_inner_size([620.0, 420.0])
            .with_min_inner_size([340.0, 200.0]),
        ..Default::default()
    };
    eframe::run_native(
        "天若 OCR",
        options,
        Box::new(move |_| Ok(Box::new(Desktop::start(capture_available)))),
    )
}

struct Engine {
    size: ModelSize,
    options: OcrOptions,
    worker: OcrWorker,
}

impl Engine {
    fn load() -> Result<Self, Box<dyn std::error::Error>> {
        let size = match env::var("TIANRUO_OCR_MODEL").as_deref() {
            Ok("tiny") => ModelSize::Tiny,
            Ok("small") | Err(env::VarError::NotPresent) => ModelSize::Small,
            Ok("medium") => ModelSize::Medium,
            _ => return Err("TIANRUO_OCR_MODEL 只能设置为 tiny、small 或 medium".into()),
        };
        let root = match env::var_os("TIANRUO_PADDLE_MODELS") {
            Some(path) => PathBuf::from(path),
            None => env::current_exe()?.with_file_name("models"),
        };
        let backend = PaddleOcr::load(root, size, 2)?;
        Ok(Self {
            size,
            options: backend.options(),
            worker: OcrWorker::spawn(backend)?,
        })
    }
}

fn read_image(path: &Path) -> Result<ImageInput, Box<dyn std::error::Error>> {
    let file = std::fs::File::open(path)?;
    if file.metadata()?.len() > 128 * 1024 * 1024 {
        return Err("图片文件超过 128 MiB".into());
    }
    decode_image(std::io::BufReader::new(file))
}

fn decode_image(
    reader: impl std::io::BufRead + std::io::Seek,
) -> Result<ImageInput, Box<dyn std::error::Error>> {
    let decoder = image::ImageReader::new(reader)
        .with_guessed_format()?
        .into_decoder()?;
    let (width, height) = decoder.dimensions();
    if width.max(height) > 16_384 || u64::from(width) * u64::from(height) > 36_000_000 {
        return Err("图片边长超过 16384 像素或总像素超过 3600 万".into());
    }
    let rgb = image::DynamicImage::from_decoder(decoder)?.into_rgb8();
    Ok(ImageInput::new(
        width,
        height,
        width as usize * 3,
        PixelFormat::Rgb8,
        rgb.into_raw(),
    )?)
}

#[derive(Default)]
struct Desktop {
    #[cfg(windows)]
    shell: shell::Shell,
    engine: Option<Engine>,
    capture: capture::Capture,
    capture_available: bool,
    generation: u64,
    pending: Option<Generation>,
    text: String,
    error: Option<String>,
}

impl Desktop {
    fn start(capture_available: bool) -> Self {
        let app = Self::from_engine(capture_available, Engine::load());
        #[cfg(windows)]
        let app = Self {
            shell: shell::Shell::start(app.can_capture()),
            ..app
        };
        app
    }

    fn from_engine(
        capture_available: bool,
        engine: Result<Engine, Box<dyn std::error::Error>>,
    ) -> Self {
        let mut app = Self {
            capture_available,
            ..Default::default()
        };
        match engine {
            Ok(engine) => app.engine = Some(engine),
            Err(error) => app.error = Some(format!("初始化失败：{error}")),
        }
        app
    }

    fn can_capture(&self) -> bool {
        self.capture_available
            && self.engine.is_some()
            && matches!(self.capture, capture::Capture::Idle)
    }

    fn start_capture(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        match capture::Capture::start(ctx, frame) {
            Ok(capture) => {
                self.capture = capture;
                self.pending = None;
                self.error = None;
            }
            Err(error) => self.error = Some(format!("截图失败：{error}")),
        }
    }

    fn drop_image(&mut self, path: &Path) {
        if self.engine.is_none() {
            return;
        }
        match read_image(path) {
            Ok(image) => self.submit_image(image),
            Err(error) => {
                self.pending = None;
                self.error = Some(format!("无法读取图片：{error}"));
            }
        }
    }

    fn submit_image(&mut self, image: ImageInput) {
        let Some(engine) = &self.engine else { return };
        self.generation += 1;
        let generation = Generation(self.generation);
        let request = OcrRequest {
            generation,
            image,
            options: engine.options,
        };
        if engine.worker.submit(request).is_err() {
            self.engine = None;
            self.pending = None;
            self.error = Some("识别线程已停止".into());
            return;
        }
        self.pending = Some(generation);
        self.error = None;
    }

    fn receive(&mut self, result: Result<OcrResult, OcrError>) {
        let Some(pending) = self.pending else { return };
        match result {
            Ok(result) if result.generation != pending => return,
            Ok(result) if result.blocks.is_empty() => self.error = Some("未识别到文字".into()),
            Ok(result) => {
                self.text = result.text();
                self.error = None;
            }
            Err(error) => self.error = Some(error.to_string()),
        }
        self.pending = None;
    }
}

impl eframe::App for Desktop {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        #[cfg(windows)]
        self.poll_shell(ctx, _frame);
        match self.capture.poll(ctx) {
            Ok(Some(image)) => self.submit_image(image),
            Ok(None) => {}
            Err(error) => self.error = Some(format!("截图失败：{error}")),
        }
        if !matches!(self.capture, capture::Capture::Idle) {
            return;
        }
        let files = ctx.input_mut(|input| std::mem::take(&mut input.raw.dropped_files));
        for file in files {
            self.drop_image(file.path());
        }
        let Some(engine) = &self.engine else { return };
        match engine.worker.try_recv() {
            Ok(result) => self.receive(result),
            Err(TryRecvError::Disconnected) => {
                self.engine = None;
                self.pending = None;
                self.error = Some("识别线程已停止".into());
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
                let label = if cfg!(windows) {
                    "截图识别 (Ctrl+Shift+F4)"
                } else {
                    "截图识别（仅 Windows）"
                };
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
            });
            if let Some(engine) = &self.engine {
                let status = if self.pending.is_some() {
                    "正在识别…"
                } else {
                    "拖入 PNG 或 JPEG 图片识别"
                };
                ui.label(format!("PP-OCRv6 {:?} · {status}", engine.size));
            } else {
                ui.label("PP-OCRv6 · 模型未加载");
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
            egui::ScrollArea::vertical().show(ui, |ui| {
                if ui
                    .add_sized(
                        ui.available_size(),
                        egui::TextEdit::multiline(&mut self.text).hint_text("在此粘贴或编辑文字"),
                    )
                    .changed()
                {
                    self.pending = None;
                }
            });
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
    use tianruo_core::{OcrBackend, Point, TextBlock};

    fn capture_button_label() -> &'static str {
        if cfg!(windows) {
            "截图识别 (Ctrl+Shift+F4)"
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
            engine: Some(stub_engine(text_result("第一行\n第二行"))),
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

        let copy = harness.get_by_label("复制全部");
        assert!(!copy.accesskit_node().is_disabled());
        copy.click();
        let mut copied = Vec::new();
        for _ in 0..6 {
            harness.step();
            copied.extend(copied_text(&harness));
        }
        assert_eq!(copied, ["第一行\n第二行"]);
    }

    #[test]
    fn dropped_unsupported_file_shows_read_error_and_keeps_text() {
        let mut harness = harness_for(Desktop {
            engine: Some(stub_engine(text_result("ok"))),
            text: "已有文本".into(),
            ..Default::default()
        });
        harness.run();
        let path = test_file("notes.txt", b"not an image");
        drop_file(&mut harness, &path);
        harness.step();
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
            engine: Some(stub_engine(|_| Err(OcrError::Backend("识别失败".into())))),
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
            engine: Some(stub_engine(|request| {
                Ok(OcrResult {
                    generation: request.generation,
                    blocks: Vec::new(),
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
            engine: Some(stub_engine(move |request| {
                started.send(()).unwrap();
                wait_release.recv().unwrap();
                Ok(result_with_text(request, "迟到的结果"))
            })),
            ..Default::default()
        });
        harness.run();
        drop_file(&mut harness, &test_png());
        harness.step();
        wait_started.recv_timeout(Duration::from_secs(5)).unwrap();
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
        let result = harness
            .state()
            .engine
            .as_ref()
            .unwrap()
            .worker
            .recv_timeout(Duration::from_secs(5))
            .expect("late OCR result never arrived")
            .unwrap();
        assert_eq!(result.text(), "迟到的结果");
        harness.state_mut().receive(Ok(result));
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
    fn rejects_oversized_png_before_pixel_conversion() {
        let image = image::GrayImage::new(16_385, 1);
        let mut data = std::io::Cursor::new(Vec::new());
        image.write_to(&mut data, image::ImageFormat::Png).unwrap();
        data.set_position(0);
        assert!(
            decode_image(data)
                .unwrap_err()
                .to_string()
                .contains("16384")
        );
    }

    #[test]
    fn stale_results_and_errors_preserve_edits() {
        let mut app = Desktop {
            pending: Some(Generation(2)),
            text: "已编辑".into(),
            ..Default::default()
        };
        app.receive(Ok(OcrResult {
            generation: Generation(1),
            blocks: vec![],
        }));
        assert_eq!(app.pending, Some(Generation(2)));
        app.receive(Err(OcrError::Backend("识别失败".into())));
        assert_eq!(app.text, "已编辑");
        assert_eq!(app.error.as_deref(), Some("识别失败"));
        assert_eq!(app.pending, None);

        app.pending = Some(Generation(3));
        app.receive(Ok(OcrResult {
            generation: Generation(3),
            blocks: vec![],
        }));
        assert_eq!(app.text, "已编辑");
        assert_eq!(app.error.as_deref(), Some("未识别到文字"));
        assert_eq!(app.pending, None);
    }

    #[test]
    #[ignore = "requires official PP-OCRv6 model files and an OCR image fixture"]
    fn recognize_dropped_fixture() {
        let path = env::var_os("TIANRUO_OCR_FIXTURE")
            .expect("set TIANRUO_OCR_FIXTURE to a PNG or JPEG image");
        let mut app = Desktop::start(cfg!(windows));
        assert!(app.engine.is_some(), "{:?}", app.error);
        let path = Path::new(&path);
        app.drop_image(path);
        app.drop_image(path);
        assert_eq!(app.pending, Some(Generation(2)));
        let result = app
            .engine
            .as_ref()
            .unwrap()
            .worker
            .recv_timeout(std::time::Duration::from_secs(30))
            .unwrap();
        app.receive(result);
        assert_eq!(app.error, None);
        assert_eq!(app.pending, None);
        assert!(!app.text.is_empty());
        let previous = app.text.clone();
        app.drop_image(&path.join("missing.png"));
        assert!(app.error.is_some());
        assert_eq!(app.text, previous);
    }

    #[test]
    #[ignore = "requires official PP-OCRv6 small model files"]
    fn committed_fixture_matches_expected_text() {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ocr_sample.png");
        let mut app = Desktop::start(false);
        assert!(app.engine.is_some(), "{:?}", app.error);
        app.drop_image(&fixture);
        let result = app
            .engine
            .as_ref()
            .unwrap()
            .worker
            .recv_timeout(std::time::Duration::from_secs(30))
            .unwrap();
        app.receive(result);
        assert_eq!(app.error, None);
        assert_eq!(app.text, "天若 OCR 测试样例 2026\n第二行：实机验收 ABC 123");
    }
}
