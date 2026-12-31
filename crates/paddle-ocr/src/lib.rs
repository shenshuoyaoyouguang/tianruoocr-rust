//! CPU PP-OCRv6 detection and recognition using PaddleX's official ONNX model folders.
mod detect;
mod image_load;

pub use image_load::read_image;

use image::{Rgb, RgbImage, imageops::interpolate_bilinear};
use serde::Deserialize;
use std::{fmt, fs::File, io::BufReader, path::Path, str::FromStr};
use tianruo_core::{
    ImageInput, OcrBackend, OcrError, OcrOptions, OcrRequest, OcrResult, OcrStage, PixelFormat,
    Point, TextBlock,
};
use tianruo_onnx::OnnxSession;

pub const MAX_DETECTION_SIDE: u32 = 4000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ModelSize {
    Tiny,
    Small,
    Medium,
}

impl ModelSize {
    pub const ALL: [Self; 3] = [Self::Tiny, Self::Small, Self::Medium];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Tiny => "tiny",
            Self::Small => "small",
            Self::Medium => "medium",
        }
    }

    pub fn directory_name(self, task: &str) -> String {
        format!("PP-OCRv6_{self}_{task}_onnx")
    }

    fn options(self) -> OcrOptions {
        let mut options = OcrOptions::default();
        if self == Self::Tiny {
            options.det_box_score_threshold = 0.4;
        }
        options
    }
}

impl fmt::Display for ModelSize {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ModelSize {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|size| size.as_str() == value)
            .ok_or("model size must be tiny, small or medium")
    }
}

pub struct PaddleOcr {
    detector: OnnxSession,
    recognizer: OnnxSession,
    orientation: Option<OnnxSession>,
    labels: Vec<String>,
    size: ModelSize,
}

#[derive(Deserialize)]
struct RecConfig {
    #[serde(rename = "PostProcess")]
    post_process: Decoder,
}

#[derive(Deserialize)]
struct Decoder {
    character_dict: Vec<String>,
}

impl PaddleOcr {
    /// Loads detection and recognition only.
    pub fn load(
        root: impl AsRef<Path>,
        size: ModelSize,
        intra_threads: usize,
    ) -> Result<Self, OcrError> {
        Self::load_with_orientation(root, size, intra_threads, None)
    }

    /// Pass the PP-LCNet_x1_0_textline_ori ONNX file to correct upside-down lines.
    /// Classification runs after tall crops are rotated and preserves original box coordinates.
    pub fn load_with_orientation(
        root: impl AsRef<Path>,
        size: ModelSize,
        intra_threads: usize,
        orientation_model: Option<&Path>,
    ) -> Result<Self, OcrError> {
        let orientation = orientation_model
            .map(|path| {
                OnnxSession::load_checked(
                    path,
                    intra_threads,
                    "text-line orientation",
                    &[1, 3, 80, 160],
                    &[1, 2],
                )
            })
            .transpose()?;
        let folder = |task| root.as_ref().join(size.directory_name(task));
        let config = folder("rec").join("inference.yml");
        let error = |message: String| {
            OcrError::at(
                OcrStage::ModelLoad,
                format_args!("{}: {message}", config.display()),
            )
        };
        let file = File::open(&config).map_err(|e| error(e.to_string()))?;
        let config: RecConfig =
            serde_yaml_ng::from_reader(BufReader::new(file)).map_err(|e| error(e.to_string()))?;
        let mut labels = config.post_process.character_dict;
        if labels.is_empty() {
            return Err(error(
                "expected a nonempty character_dict, actual 0 labels".into(),
            ));
        }
        labels.insert(0, String::new());
        labels.push(" ".into());
        Ok(Self {
            detector: OnnxSession::load_checked(
                folder("det").join("inference.onnx"),
                intra_threads,
                "detector",
                &[1, 3, -1, -1],
                &[1, 1, -1, -1],
            )?,
            recognizer: OnnxSession::load_checked(
                folder("rec").join("inference.onnx"),
                intra_threads,
                "recognizer",
                &[1, 3, 48, -1],
                &[1, -1, labels.len() as i64],
            )?,
            orientation,
            labels,
            size,
        })
    }

    pub fn options(&self) -> OcrOptions {
        self.size.options()
    }
}

impl OcrBackend for PaddleOcr {
    fn recognize(&mut self, request: &OcrRequest) -> Result<OcrResult, OcrError> {
        request.options.validate()?;
        let image = bgr(&request.image);
        let boxes = detect::detect(&mut self.detector, &image, request.options)?;
        let mut blocks = Vec::with_capacity(boxes.len());
        let mut input = Vec::new();
        for points in boxes {
            let width = crop(&image, points, self.orientation.as_mut(), &mut input)?;
            let (text, confidence) =
                self.recognizer
                    .with_first_output(&[1, 3, 48, width], &input, |shape, data| {
                        decode(shape, data, &self.labels)
                    })?;
            if !text.is_empty() {
                blocks.push(TextBlock {
                    text,
                    confidence,
                    points,
                });
            }
        }
        Ok(OcrResult {
            generation: request.generation,
            blocks,
        })
    }
}

fn bgr(input: &ImageInput) -> RgbImage {
    let format = input.format();
    RgbImage::from_fn(input.width(), input.height(), |x, y| {
        let offset = y as usize * input.stride() + x as usize * format.bytes_per_pixel();
        let pixel = &input.bytes()[offset..];
        Rgb(match format {
            PixelFormat::Gray8 => [pixel[0]; 3],
            PixelFormat::Rgb8 | PixelFormat::Rgba8 => [pixel[2], pixel[1], pixel[0]],
            PixelFormat::Bgr8 | PixelFormat::Bgra8 => [pixel[0], pixel[1], pixel[2]],
        })
    })
}

// Rectify and resize in one sampling pass. Paddle rotates tall text crops 90° counterclockwise.
fn crop(
    image: &RgbImage,
    mut points: [Point; 4],
    orientation: Option<&mut OnnxSession>,
    input: &mut Vec<f32>,
) -> Result<usize, OcrError> {
    let distance = |a: Point, b: Point| ((a.x - b.x) as f32).hypot((a.y - b.y) as f32);
    let mut w = distance(points[0], points[1])
        .max(distance(points[2], points[3]))
        .max(1.);
    let mut h = distance(points[0], points[3])
        .max(distance(points[1], points[2]))
        .max(1.);
    if h >= 1.5 * w {
        points.rotate_left(1);
        std::mem::swap(&mut w, &mut h);
    }
    if let Some(classifier) = orientation {
        input.resize(3 * 80 * 160, 0.);
        sample(image, points, 160, 80, |x, y, pixel| {
            // PP-LCNet uses RGB and ImageNet normalization, while recognition uses BGR.
            for c in 0..3 {
                let mean = [0.485, 0.456, 0.406][c];
                let std = [0.229, 0.224, 0.225][c];
                input[(c * 80 + y) * 160 + x] = (pixel[2 - c] as f32 / 255. - mean) / std;
            }
        });
        if classifier.with_first_output(&[1, 3, 80, 160], input, upside_down)? {
            points.rotate_left(2);
        }
    }
    let scaled = 48. * w / h;
    let width = (scaled as usize).clamp(320, 3200);
    let content = width.min(scaled.ceil() as usize);
    // Recognition samples only the content. Reset right padding even when the width shrinks.
    input.clear();
    input.resize(3 * 48 * width, 0.);
    sample(image, points, content, 48, |x, y, pixel| {
        for c in 0..3 {
            input[(c * 48 + y) * width + x] = pixel[c] as f32 / 127.5 - 1.;
        }
    });
    Ok(width)
}

fn upside_down(shape: &[i64], data: &[f32]) -> Result<bool, OcrError> {
    match data {
        [upright, inverted] if shape == [1, 2] && upright.is_finite() && inverted.is_finite() => {
            Ok(inverted > upright)
        }
        _ => Err(OcrError::at(
            OcrStage::Inference,
            format_args!(
                "expected finite text-line orientation scores [1, 2], got {shape:?} with {} values",
                data.len()
            ),
        )),
    }
}

fn sample(
    image: &RgbImage,
    points: [Point; 4],
    width: usize,
    height: usize,
    mut write: impl FnMut(usize, usize, Rgb<u8>),
) {
    let lerp = |a: i32, b: i32, t: f32| a as f32 + (b - a) as f32 * t;
    let [tl, tr, br, bl] = points;
    for y in 0..height {
        let v = (y as f32 + 0.5) / height as f32;
        let left = (lerp(tl.x, bl.x, v), lerp(tl.y, bl.y, v));
        let right = (lerp(tr.x, br.x, v), lerp(tr.y, br.y, v));
        for x in 0..width {
            let u = (x as f32 + 0.5) / width as f32;
            let sx = left.0 + (right.0 - left.0) * u;
            let sy = left.1 + (right.1 - left.1) * u;
            let pixel = interpolate_bilinear(image, sx, sy).unwrap_or(Rgb([255; 3]));
            write(x, y, pixel);
        }
    }
}

fn decode(shape: &[i64], data: &[f32], labels: &[String]) -> Result<(String, f32), OcrError> {
    if !matches!(shape, [1, steps, classes] if *steps > 0 && *classes == labels.len() as i64) {
        return Err(OcrError::at(
            OcrStage::Recognition,
            format_args!(
                "CTC output shape {:?} incompatible with {} labels",
                shape,
                labels.len()
            ),
        ));
    }
    let mut previous = 0;
    let mut text = String::new();
    let mut sum = 0.;
    let mut count = 0;
    for step in data.chunks_exact(labels.len()) {
        let mut best = 0;
        for (index, &score) in step.iter().enumerate() {
            if score > step[best] {
                best = index;
            }
        }
        if best != 0 && best != previous {
            text.push_str(&labels[best]);
            sum += step[best];
            count += 1;
        }
        previous = best;
    }
    Ok((text, sum / count.max(1) as f32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_names_folders_and_detection_defaults() {
        for (size, name, threshold) in [
            (ModelSize::Tiny, "tiny", 0.4),
            (ModelSize::Small, "small", 0.45),
            (ModelSize::Medium, "medium", 0.45),
        ] {
            assert_eq!(name.parse::<ModelSize>(), Ok(size));
            assert_eq!(size.to_string(), name);
            for task in ["det", "rec"] {
                assert_eq!(
                    size.directory_name(task),
                    format!("PP-OCRv6_{name}_{task}_onnx")
                );
            }
            assert_eq!(
                size.options(),
                OcrOptions {
                    det_limit_side_len: 960,
                    det_box_score_threshold: threshold,
                    det_binary_threshold: 0.2,
                    det_unclip_ratio: 1.4,
                }
            );
        }
        assert!("large".parse::<ModelSize>().is_err());
    }

    #[test]
    fn reused_crop_buffer_resets_padding_after_wide_lines() {
        let image = RgbImage::from_pixel(101, 11, Rgb([0, 127, 255]));
        let mut input = Vec::new();
        for (right, expected_width) in [(100, 480), (20, 320), (10, 320), (100, 480)] {
            let points = [
                Point { x: 0, y: 0 },
                Point { x: right, y: 0 },
                Point { x: right, y: 10 },
                Point { x: 0, y: 10 },
            ];
            let width = crop(&image, points, None, &mut input).unwrap();
            assert_eq!(width, expected_width);
            assert_eq!(input.len(), 3 * 48 * width);
            let content = 48 * right as usize / 10;
            for row in input.chunks_exact(width) {
                assert!(row[..content].iter().all(|&value| value != 0.));
                assert!(row[content..].iter().all(|&value| value == 0.));
            }
        }
    }

    #[test]
    fn missing_orientation_model_reports_path_at_load() {
        let path = Path::new("missing-textline-orientation.onnx");
        let Err(error) = PaddleOcr::load_with_orientation(".", ModelSize::Tiny, 1, Some(path))
        else {
            panic!("missing orientation model loaded");
        };
        assert!(matches!(
            error,
            OcrError::Stage {
                stage: OcrStage::ModelLoad,
                ..
            }
        ));
        assert!(
            error
                .to_string()
                .contains("missing-textline-orientation.onnx")
        );
    }

    #[test]
    fn orientation_requires_two_finite_scores_and_favors_upright_on_ties() {
        assert!(upside_down(&[1, 2], &[0.1, 0.9]).unwrap());
        assert!(!upside_down(&[1, 2], &[0.5, 0.5]).unwrap());
        assert!(upside_down(&[1, 2], &[f32::NAN, 0.5]).is_err());
        assert!(matches!(
            upside_down(&[2, 1], &[0.9, 0.5]),
            Err(OcrError::Stage {
                stage: OcrStage::Inference,
                ..
            })
        ));
        assert!(upside_down(&[1, 2], &[0.9]).is_err());
    }

    #[test]
    fn ctc_collapses_repeats_except_across_blanks() {
        let labels = ["", "字", " "].map(String::from);
        let shape = &[1, 5, 3];
        let data = &[
            0., 0.8, 0., 0., 0.9, 0., 1., 0., 0., 0., 0.7, 0., 0., 0., 0.6,
        ];
        let (text, score) = decode(shape, data, &labels).unwrap();
        assert_eq!(text, "字字 ");
        assert!((score - 0.7).abs() < 0.0001);
        assert!(matches!(
            decode(shape, data, &labels[..2]),
            Err(OcrError::Stage {
                stage: OcrStage::Recognition,
                ..
            })
        ));
    }

    #[test]
    fn respects_stride_and_channel_order() {
        let image =
            ImageInput::new(1, 2, 4, PixelFormat::Rgb8, vec![1, 2, 3, 0, 4, 5, 6, 0]).unwrap();
        assert_eq!(bgr(&image).as_raw(), &[3, 2, 1, 6, 5, 4]);
    }
}
