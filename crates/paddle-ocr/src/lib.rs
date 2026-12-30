//! CPU PP-OCRv6 detection and recognition using PaddleX's official ONNX model folders.
mod detect;

use image::{Rgb, RgbImage, imageops::interpolate_bilinear};
use serde::Deserialize;
use std::{fs::File, io::BufReader, path::Path};
use tianruo_core::{
    ImageInput, OcrBackend, OcrError, OcrOptions, OcrRequest, OcrResult, PixelFormat, Point,
    TextBlock,
};
use tianruo_onnx::{FloatTensor, OnnxSession};

#[derive(Clone, Copy, Debug)]
pub enum ModelSize {
    Tiny,
    Small,
    Medium,
}

pub struct PaddleOcr {
    detector: OnnxSession,
    recognizer: OnnxSession,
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
    pub fn load(
        root: impl AsRef<Path>,
        size: ModelSize,
        intra_threads: usize,
    ) -> Result<Self, OcrError> {
        let variant = match size {
            ModelSize::Tiny => "tiny",
            ModelSize::Small => "small",
            ModelSize::Medium => "medium",
        };
        let folder = |task: &str| {
            root.as_ref()
                .join(format!("PP-OCRv6_{variant}_{task}_onnx"))
        };
        let config = folder("rec").join("inference.yml");
        let error = |message: String| OcrError::Backend(format!("{}: {message}", config.display()));
        let file = File::open(&config).map_err(|e| error(e.to_string()))?;
        let config: RecConfig =
            serde_yaml_ng::from_reader(BufReader::new(file)).map_err(|e| error(e.to_string()))?;
        let mut labels = config.post_process.character_dict;
        labels.insert(0, String::new());
        labels.push(" ".into());
        Ok(Self {
            detector: OnnxSession::load(folder("det").join("inference.onnx"), intra_threads)?,
            recognizer: OnnxSession::load(folder("rec").join("inference.onnx"), intra_threads)?,
            labels,
            size,
        })
    }

    pub fn options(&self) -> OcrOptions {
        OcrOptions {
            det_limit_side_len: 960,
            det_box_score_threshold: match self.size {
                ModelSize::Tiny => 0.4,
                ModelSize::Small | ModelSize::Medium => 0.45,
            },
            det_binary_threshold: 0.2,
            det_unclip_ratio: 1.4,
        }
    }
}

impl OcrBackend for PaddleOcr {
    fn recognize(&mut self, request: &OcrRequest) -> Result<OcrResult, OcrError> {
        request.options.validate()?;
        let image = bgr(&request.image);
        let boxes = detect::detect(&mut self.detector, &image, request.options)?;
        let mut blocks = Vec::with_capacity(boxes.len());
        for points in boxes {
            let (input, width) = crop(&image, points);
            let output = infer(&mut self.recognizer, 48, width, &input)?;
            let (text, confidence) = decode(&output, &self.labels)?;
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

fn infer(
    session: &mut OnnxSession,
    height: usize,
    width: usize,
    input: &[f32],
) -> Result<FloatTensor, OcrError> {
    session
        .run(&[1, 3, height, width], input)?
        .into_iter()
        .next()
        .ok_or_else(|| OcrError::Backend("PP-OCRv6 model returned no outputs".into()))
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
fn crop(image: &RgbImage, mut points: [Point; 4]) -> (Vec<f32>, usize) {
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
    let scaled = 48. * w / h;
    let width = (scaled as usize).clamp(320, 3200);
    let content = width.min(scaled.ceil() as usize);
    let mut input = vec![0.; 3 * 48 * width];
    let lerp = |a: i32, b: i32, t: f32| a as f32 + (b - a) as f32 * t;
    let [tl, tr, br, bl] = points;
    for y in 0..48 {
        let v = (y as f32 + 0.5) / 48.;
        let left = (lerp(tl.x, bl.x, v), lerp(tl.y, bl.y, v));
        let right = (lerp(tr.x, br.x, v), lerp(tr.y, br.y, v));
        for x in 0..content {
            let u = (x as f32 + 0.5) / content as f32;
            let sx = left.0 + (right.0 - left.0) * u;
            let sy = left.1 + (right.1 - left.1) * u;
            let pixel = interpolate_bilinear(image, sx, sy).unwrap_or(Rgb([255; 3]));
            for c in 0..3 {
                input[(c * 48 + y) * width + x] = pixel[c] as f32 / 127.5 - 1.;
            }
        }
    }
    (input, width)
}

fn decode(output: &FloatTensor, labels: &[String]) -> Result<(String, f32), OcrError> {
    if !matches!(output.shape.as_slice(), [1, steps, classes] if *steps > 0 && *classes == labels.len() as i64)
    {
        return Err(OcrError::Backend(format!(
            "CTC output shape {:?} incompatible with {} labels",
            output.shape,
            labels.len()
        )));
    }
    let mut previous = 0;
    let mut text = String::new();
    let mut sum = 0.;
    let mut count = 0;
    for step in output.data.chunks_exact(labels.len()) {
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
    fn ctc_collapses_repeats_except_across_blanks() {
        let labels = ["", "字", " "].map(String::from);
        let output = FloatTensor {
            shape: vec![1, 5, 3],
            data: vec![
                0., 0.8, 0., 0., 0.9, 0., 1., 0., 0., 0., 0.7, 0., 0., 0., 0.6,
            ],
        };
        let (text, score) = decode(&output, &labels).unwrap();
        assert_eq!(text, "字字 ");
        assert!((score - 0.7).abs() < 0.0001);
        assert!(decode(&output, &labels[..2]).is_err());
    }

    #[test]
    fn respects_stride_and_channel_order() {
        let image =
            ImageInput::new(1, 2, 4, PixelFormat::Rgb8, vec![1, 2, 3, 0, 4, 5, 6, 0]).unwrap();
        assert_eq!(bgr(&image).as_raw(), &[3, 2, 1, 6, 5, 4]);
    }
}
