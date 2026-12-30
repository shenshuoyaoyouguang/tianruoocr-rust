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
        let mut app = Self {
            capture_available,
            ..Default::default()
        };
        match Engine::load() {
            Ok(engine) => app.engine = Some(engine),
            Err(error) => app.error = Some(format!("初始化失败：{error}")),
        }
        #[cfg(windows)]
        {
            app.shell = shell::Shell::start(app.can_capture());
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
        if let Err(error) = self.capture.poll(ctx) {
            self.error = Some(format!("截图失败：{error}"));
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
                match self.capture.show(ui) {
                    Ok(Some(image)) => self.submit_image(image),
                    Ok(None) => {}
                    Err(error) => self.error = Some(format!("截图失败：{error}")),
                }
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
}
