//! Platform-independent input and output contract for local OCR engines.

mod image;
mod worker;

pub use image::{ImageInput, PixelFormat};
use std::fmt;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
pub use worker::{OcrCompletion, OcrWorker, WorkerClosed};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Generation(pub u64);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OcrOptions {
    pub det_limit_side_len: u32,
    pub det_box_score_threshold: f32,
    pub det_binary_threshold: f32,
    pub det_unclip_ratio: f32,
}

impl OcrOptions {
    pub fn validate(&self) -> Result<(), OcrError> {
        if self.det_limit_side_len == 0 {
            return Err(OcrError::InvalidOptions(
                "det_limit_side_len must be positive",
            ));
        }
        if !(0.0..=1.0).contains(&self.det_box_score_threshold)
            || !(0.0..=1.0).contains(&self.det_binary_threshold)
        {
            return Err(OcrError::InvalidOptions(
                "detection thresholds must be in 0..=1",
            ));
        }
        if !self.det_unclip_ratio.is_finite() || self.det_unclip_ratio <= 0.0 {
            return Err(OcrError::InvalidOptions(
                "det_unclip_ratio must be finite and positive",
            ));
        }
        Ok(())
    }
}

impl Default for OcrOptions {
    fn default() -> Self {
        // Match the PP-OCRv6 small ONNX pipeline defaults.
        Self {
            det_limit_side_len: 960,
            det_box_score_threshold: 0.45,
            det_binary_threshold: 0.2,
            det_unclip_ratio: 1.4,
        }
    }
}

#[derive(Debug)]
pub struct OcrRequest {
    pub generation: Generation,
    pub image: ImageInput,
    pub options: OcrOptions,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, PartialEq)]
pub struct TextBlock {
    pub text: String,
    /// Clockwise from top left in input image pixels.
    pub points: [Point; 4],
    pub confidence: f32,
}

#[derive(Debug, PartialEq)]
pub struct OcrResult {
    pub generation: Generation,
    /// Backend reading order, including vertical and multi-column layouts.
    pub blocks: Vec<TextBlock>,
}

impl OcrResult {
    pub fn text(&self) -> String {
        let mut text = String::new();
        for (index, block) in self.blocks.iter().enumerate() {
            if index > 0 {
                text.push('\n');
            }
            text.push_str(&block.text);
        }
        text
    }
}

/// Join wrapped OCR lines, keeping sentence and paragraph boundaries.
pub fn merge_lines(text: &str) -> String {
    if text.trim().is_empty() {
        return String::new();
    }
    let mut lines = text.split('\n').map(str::trim);
    let mut previous = lines.next().unwrap_or_default();
    let mut merged = String::with_capacity(text.len());
    merged.push_str(previous);
    for line in lines {
        if previous.is_empty()
            || line.is_empty()
            || previous.ends_with(['.', '。', '!', '！', '?', '？'])
        {
            merged.push('\n');
        } else if previous
            .strip_suffix('-')
            .is_some_and(|prefix| prefix.ends_with(|c: char| c.is_ascii_alphabetic()))
            && line.starts_with(|c: char| c.is_ascii_alphabetic())
        {
            merged.pop();
        } else if previous.ends_with(',')
            || (previous.ends_with(|c: char| c.is_ascii_alphanumeric())
                && line.starts_with(|c: char| c.is_ascii_alphanumeric()))
        {
            merged.push(' ');
        }
        merged.push_str(line);
        previous = line;
    }
    merged
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OcrStage {
    ModelLoad,
    Inference,
    Detection,
    Recognition,
    Worker,
}

/// 同一请求的阶段事件；识别框编号从 1 开始，total 为检测框总数。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OcrEvent {
    Stage(OcrStage),
    Detecting,
    Recognizing { index: usize, total: usize },
}

type CancelCallback = Arc<dyn Fn() + Send + Sync>;

#[derive(Default)]
struct CancellationState {
    cancelled: AtomicBool,
    callbacks: Mutex<Vec<CancelCallback>>,
}

/// 可跨线程共享的一次性取消信号；每个请求必须使用独立实例。
#[derive(Clone, Default)]
pub struct OcrCancellation(Arc<CancellationState>);

impl OcrCancellation {
    /// 标记取消并通知仍注册的运行操作；回调在内部锁释放后调用。
    pub fn cancel(&self) {
        self.0.cancelled.store(true, Ordering::Release);
        let callbacks = self
            .0
            .callbacks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        for callback in callbacks {
            callback();
        }
    }

    /// 读取取消信号。
    pub fn is_cancelled(&self) -> bool {
        self.0.cancelled.load(Ordering::Acquire)
    }
}

/// 注册的运行操作，释放时注销后续取消通知。
///
/// 释放不等待取消方已复制或正在执行的回调；这些回调仍可完成旧通知。
/// `drop` 不构成回调完成屏障，不能用它判断所有旧回调已经结束。
pub struct OcrCancellationGuard<'a> {
    cancellation: &'a OcrCancellation,
    callback: CancelCallback,
}

impl Drop for OcrCancellationGuard<'_> {
    fn drop(&mut self) {
        self.cancellation
            .0
            .callbacks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .retain(|callback| !Arc::ptr_eq(callback, &self.callback));
    }
}

/// 后端的一次请求控制；进度回调同步执行，不应阻塞。
pub struct OcrControl<'a> {
    cancellation: &'a OcrCancellation,
    report: &'a (dyn Fn(OcrEvent) + Sync),
}

impl<'a> OcrControl<'a> {
    /// 将请求取消信号和事件接收方绑定。
    pub fn new(cancellation: &'a OcrCancellation, report: &'a (dyn Fn(OcrEvent) + Sync)) -> Self {
        Self {
            cancellation,
            report,
        }
    }
    /// 是否已请求取消。
    pub fn is_cancelled(&self) -> bool {
        self.cancellation.is_cancelled()
    }
    /// 在阶段边界检查取消，禁止返回半成品结果。
    pub fn check_cancelled(&self) -> Result<(), OcrError> {
        if self.is_cancelled() {
            Err(OcrError::Cancelled)
        } else {
            Ok(())
        }
    }
    /// 已取消的请求不再产生进度。
    pub fn report(&self, event: OcrEvent) {
        if !self.is_cancelled() {
            (self.report)(event);
        }
    }
    /// 为运行中的操作注册终止通知；解决取消与注册同时发生的竞争。
    pub fn on_cancel(
        &self,
        callback: impl Fn() + Send + Sync + 'static,
    ) -> OcrCancellationGuard<'_> {
        let callback: CancelCallback = Arc::new(callback);
        self.cancellation
            .0
            .callbacks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(Arc::clone(&callback));
        if self.is_cancelled() {
            callback();
        }
        OcrCancellationGuard {
            cancellation: self.cancellation,
            callback,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum OcrError {
    /// 用户取消或被较新的请求取代，不应作为识别失败展示。
    Cancelled,
    InvalidImage(&'static str),
    InvalidOptions(&'static str),
    Backend(String),
    Stage {
        stage: OcrStage,
        message: String,
    },
}

impl OcrError {
    /// 取消不会覆盖已有文本，也不应写入历史。
    pub fn is_cancelled(&self) -> bool {
        matches!(self, Self::Cancelled)
    }
    pub fn at(stage: OcrStage, error: impl fmt::Display) -> Self {
        Self::Stage {
            stage,
            message: error.to_string(),
        }
    }
}

impl fmt::Display for OcrError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cancelled => f.write_str("OCR 已取消"),
            Self::InvalidImage(reason) => write!(f, "invalid OCR image: {reason}"),
            Self::InvalidOptions(reason) => write!(f, "invalid OCR options: {reason}"),
            Self::Backend(message) => f.write_str(message),
            Self::Stage { stage, message } => write!(f, "{stage:?}: {message}"),
        }
    }
}

impl std::error::Error for OcrError {}

pub trait OcrBackend: Send {
    /// Echo the request generation so callers can discard superseded results.
    fn recognize(&mut self, request: &OcrRequest) -> Result<OcrResult, OcrError>;

    /// 兼容仅实现 recognize 的后端；可取消后端应覆写并使用 control。
    fn recognize_with(
        &mut self,
        request: &OcrRequest,
        control: &OcrControl<'_>,
    ) -> Result<OcrResult, OcrError> {
        let _ = control;
        self.recognize(request)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancellation_registration_race_delivers_without_holding_callback_lock() {
        use std::sync::{Barrier, atomic::AtomicUsize};
        fn assert_callback_lock_available(cancellation: &OcrCancellation) {
            let (acquired, observed) = std::sync::mpsc::channel();
            let cancellation = cancellation.clone();
            let waiter = std::thread::spawn(move || {
                let _lock = cancellation.0.callbacks.lock().unwrap();
                let _ = acquired.send(());
            });
            // 允许另一注册线程短暂持锁，同时仍能发现回调自身持锁造成的死锁。
            assert_eq!(
                observed.recv_timeout(std::time::Duration::from_secs(2)),
                Ok(())
            );
            waiter.join().unwrap();
        }
        // 先确保回调已经注册，再取消，确定性覆盖取消方直接执行回调的路径。
        let cancellation = OcrCancellation::default();
        let control = OcrControl::new(&cancellation, &|_| {});
        let check_lock = cancellation.clone();
        let registration = control.on_cancel(move || assert_callback_lock_available(&check_lock));
        cancellation.cancel();
        drop(registration);
        for _ in 0..64 {
            let cancellation = OcrCancellation::default();
            let barrier = Arc::new(Barrier::new(2));
            let cancel = cancellation.clone();
            let ready = Arc::clone(&barrier);
            let thread = std::thread::spawn(move || {
                ready.wait();
                cancel.cancel();
            });
            let count = Arc::new(AtomicUsize::new(0));
            let calls = Arc::clone(&count);
            let check_lock = cancellation.clone();
            let control = OcrControl::new(&cancellation, &|_| {});
            barrier.wait();
            let guard = control.on_cancel(move || {
                assert_callback_lock_available(&check_lock);
                calls.fetch_add(1, Ordering::SeqCst);
            });
            thread.join().unwrap();
            assert!(count.load(Ordering::SeqCst) >= 1);
            drop(guard);
            let previous = count.load(Ordering::SeqCst);
            cancellation.cancel();
            assert_eq!(count.load(Ordering::SeqCst), previous);
        }
    }

    #[test]
    fn dropped_registration_does_not_notify_finished_run() {
        use std::sync::atomic::AtomicUsize;
        let cancellation = OcrCancellation::default();
        let control = OcrControl::new(&cancellation, &|_| {});
        let calls = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&calls);
        drop(control.on_cancel(move || {
            count.fetch_add(1, Ordering::SeqCst);
        }));
        cancellation.cancel();
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert_eq!(control.check_cancelled(), Err(OcrError::Cancelled));
        assert!(OcrError::Cancelled.is_cancelled());
        assert_eq!(OcrError::Cancelled.to_string(), "OCR 已取消");
    }

    #[test]
    fn registration_can_be_dropped_while_termination_callback_is_running() {
        use std::{sync::mpsc, time::Duration};
        let cancellation = OcrCancellation::default();
        let control = OcrControl::new(&cancellation, &|_| {});
        let (started, entered) = mpsc::channel();
        let (release, receive) = mpsc::channel();
        let receive = Mutex::new(receive);
        let registration = control.on_cancel(move || {
            started.send(()).unwrap();
            receive
                .lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(2))
                .unwrap();
        });
        let cancel = cancellation.clone();
        let thread = std::thread::spawn(move || cancel.cancel());
        entered.recv_timeout(Duration::from_secs(2)).unwrap();
        drop(registration);
        assert!(cancellation.0.callbacks.lock().unwrap().is_empty());
        release.send(()).unwrap();
        thread.join().unwrap();
        // 新请求使用独立信号，旧回调即使刚刚执行完也不能取消它。
        let next = OcrCancellation::default();
        assert!(!next.is_cancelled());
    }

    #[test]
    fn joins_wrapped_words_and_preserves_paragraphs() {
        for (input, expected) in [
            ("", ""),
            ("中\n文。 \n下一行", "中文。\n下一行"),
            ("天\n若\n\n\nhello\nworld", "天若\n\n\nhello world"),
            ("\nfirst\n\nlast\n", "\nfirst\n\nlast\n"),
            ("Done.\nNext", "Done.\nNext"),
            ("OK!\nNext", "OK!\nNext"),
            ("123\n456", "123 456"),
            ("Order\n123", "Order 123"),
            ("-\nitem", "-item"),
            ("甲-\n乙", "甲-乙"),
            ("hello\nworld,\nfriend.", "hello world, friend."),
            ("inter-\nnational\n\nnext", "international\n\nnext"),
            ("Rust 2024\nedition", "Rust 2024 edition"),
            ("-\n一", "-一"),
            (" \n", ""),
        ] {
            assert_eq!(merge_lines(input), expected);
            assert_eq!(merge_lines(&input.replace('\n', "\r\n")), expected);
        }
    }

    #[test]
    fn checks_numeric_option_limits() {
        let valid = OcrOptions {
            det_box_score_threshold: 0.0,
            det_binary_threshold: 1.0,
            ..OcrOptions::default()
        };
        assert_eq!(valid.validate(), Ok(()));
        for options in [
            OcrOptions {
                det_limit_side_len: 0,
                ..valid
            },
            OcrOptions {
                det_binary_threshold: -0.1,
                ..valid
            },
            OcrOptions {
                det_box_score_threshold: 1.1,
                ..valid
            },
            OcrOptions {
                det_binary_threshold: f32::NAN,
                ..valid
            },
            OcrOptions {
                det_unclip_ratio: 0.0,
                ..valid
            },
            OcrOptions {
                det_unclip_ratio: f32::INFINITY,
                ..valid
            },
            OcrOptions {
                det_unclip_ratio: f32::NAN,
                ..valid
            },
        ] {
            assert!(matches!(
                options.validate(),
                Err(OcrError::InvalidOptions(_))
            ));
        }
    }

    #[test]
    fn text_preserves_backend_reading_order() {
        let result = OcrResult {
            generation: Generation(7),
            blocks: [("右", 100), ("左", 10)]
                .into_iter()
                .map(|(text, x)| TextBlock {
                    text: text.into(),
                    points: [Point { x, y: 0 }; 4],
                    confidence: 1.0,
                })
                .collect(),
        };
        assert_eq!(result.text(), "右\n左");
    }
}
