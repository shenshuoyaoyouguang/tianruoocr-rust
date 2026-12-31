//! Platform-independent input and output contract for local OCR engines.

mod image;
mod worker;

pub use image::{ImageInput, PixelFormat};
use std::fmt;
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

#[derive(Debug, PartialEq, Eq)]
pub enum OcrError {
    InvalidImage(&'static str),
    InvalidOptions(&'static str),
    Backend(String),
    Stage { stage: OcrStage, message: String },
}

impl OcrError {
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
}

#[cfg(test)]
mod tests {
    use super::*;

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
