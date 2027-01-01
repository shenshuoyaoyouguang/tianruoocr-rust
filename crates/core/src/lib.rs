//! 本地 OCR 引擎的平台无关输入、输出契约；结果指标由后端计时并按最终文本汇总。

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

/// 一次识别的耗时与文本指标；文本统计和置信度由最终阅读顺序中的块汇总。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct OcrMetrics {
    /// 从开始处理请求到构造结果的总耗时，按 `as_millis() as u64` 截断为毫秒。
    /// 包含检测、裁剪和识别；允许 `total_ms + 1 >= detect_ms + recognize_ms` 的取整误差。
    pub total_ms: u64,
    /// 检测调用段耗时，按 `as_millis() as u64` 截断为毫秒。
    pub detect_ms: u64,
    /// 裁剪和识别循环段耗时，按 `as_millis() as u64` 截断为毫秒。
    pub recognize_ms: u64,
    /// 最终文本块数量，等于 `OcrResult::blocks.len()`。
    pub blocks: usize,
    /// `OcrResult::text().chars().count()`，按 Unicode 字符计数，包含块内和块间换行符。
    pub chars: usize,
    /// 最终文本为空时为 0，否则等于 `OcrResult::text().lines().count()`。
    /// CRLF 按一处换行处理，末尾换行不额外增加一行。
    pub lines: usize,
    /// 以每块 `text.chars().count()` 为权重的置信度平均值，保持后端原始量纲。
    /// 无块或所有块文本均为空时为 `None`；空文本块不参与加权。
    pub confidence: Option<f32>,
}

impl OcrMetrics {
    /// 按与 [`OcrResult::text`] 完全相同的拼接结果汇总文本指标。
    /// 三个耗时字段初始为 0，由后端填入真实计时。
    pub fn from_blocks(blocks: &[TextBlock]) -> Self {
        let text = blocks_text(blocks);
        let mut weight = 0;
        let mut weighted_confidence = 0.0;
        for block in blocks {
            let chars = block.text.chars().count();
            if chars > 0 {
                weight += chars;
                weighted_confidence += f64::from(block.confidence) * chars as f64;
            }
        }
        Self {
            blocks: blocks.len(),
            chars: text.chars().count(),
            lines: if text.is_empty() {
                0
            } else {
                text.lines().count()
            },
            confidence: if weight > 0 {
                Some((weighted_confidence / weight as f64) as f32)
            } else {
                None
            },
            ..Self::default()
        }
    }
}

#[derive(Debug, PartialEq)]
pub struct OcrResult {
    pub generation: Generation,
    /// Backend reading order, including vertical and multi-column layouts.
    pub blocks: Vec<TextBlock>,
    /// 后端提供的识别耗时及与最终文本一致的汇总指标。
    pub metrics: OcrMetrics,
}

impl OcrResult {
    /// 按后端阅读顺序在块间插入一个换行符，保留块内全部字符和换行。
    pub fn text(&self) -> String {
        blocks_text(&self.blocks)
    }
}

fn blocks_text(blocks: &[TextBlock]) -> String {
    let mut text = String::new();
    for (index, block) in blocks.iter().enumerate() {
        if index > 0 {
            text.push('\n');
        }
        text.push_str(&block.text);
    }
    text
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

    fn metric_blocks(values: &[(&str, f32)]) -> Vec<TextBlock> {
        values
            .iter()
            .map(|&(text, confidence)| TextBlock {
                text: text.into(),
                points: [Point::default(); 4],
                confidence,
            })
            .collect()
    }

    #[test]
    fn metrics_default_has_zero_counts_and_no_confidence() {
        assert_eq!(
            OcrMetrics::default(),
            OcrMetrics {
                total_ms: 0,
                detect_ms: 0,
                recognize_ms: 0,
                blocks: 0,
                chars: 0,
                lines: 0,
                confidence: None,
            }
        );
    }

    #[test]
    fn metrics_counts_match_text_for_unicode_and_line_boundaries() {
        for (values, expected, chars, lines) in [
            (vec![], "", 0, 0),
            (vec![("", 1.0)], "", 0, 0),
            (vec![("", 1.0), ("", 1.0)], "\n", 1, 1),
            (vec![("", 1.0), ("", 1.0), ("", 1.0)], "\n\n", 2, 2),
            (vec![("尾\n", 1.0)], "尾\n", 2, 1),
            (vec![("a\r\nb", 1.0)], "a\r\nb", 4, 2),
            (vec![("a\r\n", 1.0), ("😀", 1.0)], "a\r\n\n😀", 5, 3),
            (
                vec![("中😀\n甲", 0.5), ("乙\r\n丙\n", 1.0)],
                "中😀\n甲\n乙\r\n丙\n",
                10,
                4,
            ),
        ] {
            let blocks = metric_blocks(&values);
            let metrics = OcrMetrics::from_blocks(&blocks);
            let result = OcrResult {
                generation: Generation(7),
                blocks,
                metrics,
            };
            assert_eq!(result.text(), expected);
            assert_eq!(metrics.blocks, values.len());
            assert_eq!((metrics.chars, metrics.lines), (chars, lines));
            assert_eq!(metrics.chars, result.text().chars().count());
            assert_eq!(metrics.lines, result.text().lines().count());
            assert_eq!(
                (metrics.total_ms, metrics.detect_ms, metrics.recognize_ms),
                (0, 0, 0)
            );
        }
    }

    #[test]
    fn metrics_confidence_is_weighted_by_unicode_character_count() {
        for values in [
            [("ab", 0.5), ("abcdef", 1.0)],
            [("😀a", 0.5), ("abcdef", 1.0)],
        ] {
            let metrics = OcrMetrics::from_blocks(&metric_blocks(&values));
            assert!((metrics.confidence.unwrap() - 0.875).abs() < 1e-6);
        }
    }

    #[test]
    fn metrics_confidence_ignores_empty_blocks_and_handles_zero_weight() {
        for values in [vec![], vec![("", 0.2)], vec![("", 0.2), ("", 0.8)]] {
            assert_eq!(
                OcrMetrics::from_blocks(&metric_blocks(&values)).confidence,
                None
            );
        }
        let metrics = OcrMetrics::from_blocks(&metric_blocks(&[("", 0.9), ("ab", 0.5)]));
        assert_eq!(metrics.confidence, Some(0.5));
    }

    #[test]
    fn metrics_confidence_preserves_backend_scale() {
        let metrics = OcrMetrics::from_blocks(&metric_blocks(&[("a", 2.0), ("b", 4.0)]));
        assert_eq!(metrics.confidence, Some(3.0));
    }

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
            metrics: OcrMetrics::default(),
        };
        assert_eq!(result.text(), "右\n左");
    }
}
