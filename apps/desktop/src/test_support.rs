//! 桌面回归测试共用支撑：桩引擎、临时文件、界面驱动与异步等待。
//!
//! 既有测试机械迁移到此处，保持请求、复制收集和等待行为不变。
use super::*;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tianruo_core::{OcrBackend, OcrError, OcrRequest, OcrResult, OcrWorker, Point, TextBlock};
use tianruo_translate::{
    TranslateError, TranslateProvider, TranslateRequest, TranslateTarget, Translated, Translator,
};

impl Desktop {
    /// 仅供迁移旧断言读取当前问题；生产界面仍消费有类别的快照。
    pub(crate) fn issue(&self) -> Option<String> {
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
                OutcomeKind::Failure if view.source == state::CompletionSource::ImageRead => view
                    .detail
                    .as_ref()
                    .map(|detail| format!("无法读取图片：{detail}")),
                OutcomeKind::Failure => view.detail.clone(),
                _ => None,
            })
    }
}

pub(crate) fn capture_button_label() -> &'static str {
    if cfg!(windows) {
        "截图识别"
    } else {
        "截图识别（仅 Windows）"
    }
}

// 测试允许缺字回退；无障碍标签仍保留真实中文。
pub(crate) fn harness_for(app: Desktop) -> Harness<'static, Desktop> {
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

pub(crate) fn stub_engine(
    respond: impl FnMut(&OcrRequest) -> Result<OcrResult, OcrError> + Send + 'static,
) -> Engine {
    Engine {
        size: ModelSize::Small,
        threads: 0,
        options: OcrOptions::default(),
        worker: OcrWorker::spawn(StubBackend { respond }).unwrap(),
    }
}

pub(crate) fn text_result(
    text: &'static str,
) -> impl FnMut(&OcrRequest) -> Result<OcrResult, OcrError> {
    move |request| Ok(result_with_text(request, text))
}

pub(crate) fn result_with_text(request: &OcrRequest, text: &str) -> OcrResult {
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

pub(crate) fn test_file(name: &str, bytes: &[u8]) -> PathBuf {
    static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let dir = env::temp_dir().join(format!("tianruo-desktop-ui-{}-{id}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

pub(crate) fn test_png() -> PathBuf {
    let image = image::RgbImage::from_pixel(8, 4, image::Rgb([250, 250, 250]));
    let mut bytes = std::io::Cursor::new(Vec::new());
    image.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
    test_file("drop.png", &bytes.into_inner())
}

pub(crate) fn drop_file(harness: &mut Harness<'_, Desktop>, path: &Path) {
    harness
        .input_mut()
        .dropped_files
        .push(Arc::new(DroppedPath(path.to_path_buf())));
}

pub(crate) fn pump_until(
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

pub(crate) fn copied_text(harness: &Harness<'_, Desktop>) -> Vec<String> {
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

pub(crate) fn click_and_collect_copy(
    harness: &mut Harness<'_, Desktop>,
    label: &str,
) -> Vec<String> {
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

/// 推进界面直到识别文本落到编辑区且请求结束，收集期间输出到剪贴板的全部内容。
pub(crate) fn pump_copy_until_text(
    harness: &mut Harness<'_, Desktop>,
    expected: &str,
) -> Vec<String> {
    let mut copied = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        harness.step();
        copied.extend(copied_text(harness));
        if harness.state().text == expected && harness.state().pending.is_none() {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for recognized text"
        );
        std::thread::yield_now();
    }
    for _ in 0..3 {
        harness.step();
        copied.extend(copied_text(harness));
    }
    copied
}

pub(crate) fn failure(generation: u64) -> OcrCompletion {
    OcrCompletion {
        generation: Generation(generation),
        result: Err(OcrError::Backend("识别失败".into())),
    }
}

pub(crate) fn result(generation: u64, text: &str) -> OcrCompletion {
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

pub(crate) fn history_entries(texts: &[&str]) -> VecDeque<HistoryEntry> {
    let mut app = Desktop::default();
    for text in texts {
        app.record_history(Arc::from(*text), OcrMetrics::default());
    }
    app.history
}

pub(crate) fn history_texts(app: &Desktop) -> Vec<&str> {
    app.history
        .iter()
        .map(|entry| entry.text.as_ref())
        .collect()
}

pub(crate) struct ModalFile(pub(crate) PathBuf);
impl ModalFile {
    pub(crate) fn new(kind: &str) -> Self {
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

pub(crate) fn fake_engine() -> Engine {
    stub_engine(|request| {
        Ok(result_with_text(
            request,
            &request.image.bytes()[0].to_string(),
        ))
    })
}

pub(crate) fn wait_until(mut ready: impl FnMut() -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while !ready() {
        assert!(
            std::time::Instant::now() < deadline,
            "background job timed out"
        );
        thread::yield_now();
    }
}

pub(crate) fn await_engine(app: &mut Desktop) {
    let ctx = egui::Context::default();
    wait_until(|| {
        app.poll_engine(&ctx);
        !matches!(app.phase, EnginePhase::Loading | EnginePhase::Reloading)
    });
}

pub(crate) fn await_decode(app: &mut Desktop) {
    let ctx = egui::Context::default();
    wait_until(|| {
        app.poll_image(&ctx);
        app.decoding.is_none()
    });
}

pub(crate) fn await_ocr(app: &mut Desktop) {
    let Some(engine) = &app.engine else {
        panic!("{:?}", app.issue())
    };
    let result = engine.worker.recv_timeout(Duration::from_secs(30)).unwrap();
    app.receive(result);
}

pub(crate) fn fixture_app() -> Desktop {
    let mut app = Desktop::default();
    app.reload_engine(Engine::load);
    await_engine(&mut app);
    assert!(matches!(app.phase, EnginePhase::Ready), "{:?}", app.issue());
    app
}

type Responder = Box<dyn FnMut(&[String]) -> Result<Vec<String>, TranslateError> + Send>;

/// 记录每次调用并返回逐段加前缀的翻译替身。
pub(crate) struct FakeTranslator {
    calls: Arc<Mutex<Vec<Vec<String>>>>,
    respond: Responder,
}

impl Translator for FakeTranslator {
    fn translate(
        &mut self,
        request: &TranslateRequest,
        _cancel: &tianruo_translate::CancelFlag,
    ) -> Result<Translated, TranslateError> {
        self.calls.lock().unwrap().push(request.texts.clone());
        (self.respond)(&request.texts).map(|texts| Translated { texts })
    }
}

/// 让桌面处于可翻译状态并注入「前缀 + 原文」替身；返回每次请求的文本记录。
pub(crate) fn enable_translation(
    app: &mut Desktop,
    prefix: &'static str,
) -> Arc<Mutex<Vec<Vec<String>>>> {
    enable_translation_with(app, move |texts| {
        Ok(texts.iter().map(|text| format!("{prefix}{text}")).collect())
    })
}

/// 让桌面处于默认的谷歌翻译可用状态并注入替身；不需要 AppID 与密钥。
pub(crate) fn enable_google_translation(
    app: &mut Desktop,
    prefix: &'static str,
) -> Arc<Mutex<Vec<Vec<String>>>> {
    let calls = Arc::new(Mutex::new(Vec::new()));
    app.settings.translate_provider = TranslateProvider::Google;
    app.settings.translate_target = TranslateTarget::Auto;
    app.settings.translate_consent = true;
    app.settings.translate_app_id.clear();
    app.translate_secret = None;
    app.test_translator = Some(Box::new(FakeTranslator {
        calls: Arc::clone(&calls),
        respond: Box::new(move |texts| {
            Ok(texts.iter().map(|text| format!("{prefix}{text}")).collect())
        }),
    }));
    calls
}

/// 与 [`enable_translation`] 相同，但由调用方编排每次返回或失败。
pub(crate) fn enable_translation_with(
    app: &mut Desktop,
    respond: impl FnMut(&[String]) -> Result<Vec<String>, TranslateError> + Send + 'static,
) -> Arc<Mutex<Vec<Vec<String>>>> {
    app.settings.translate_provider = TranslateProvider::Baidu;
    app.settings.translate_target = TranslateTarget::Auto;
    app.settings.translate_app_id = "2026010100000001".into();
    app.settings.translate_consent = true;
    app.translate_secret = Some("test-secret".into());
    let calls = Arc::new(Mutex::new(Vec::new()));
    app.test_translator = Some(Box::new(FakeTranslator {
        calls: Arc::clone(&calls),
        respond: Box::new(respond),
    }));
    calls
}

/// 不驱动界面，直接轮询翻译工作线程直到条件满足。
pub(crate) fn wait_translate(
    app: &mut Desktop,
    ctx: &egui::Context,
    ready: impl Fn(&Desktop) -> bool,
) {
    let start = Instant::now();
    loop {
        app.poll_translate(ctx);
        if ready(app) {
            return;
        }
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "timed out waiting for translation state"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}
