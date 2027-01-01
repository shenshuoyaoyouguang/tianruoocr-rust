//! CPU PP-OCRv6 detection and recognition using PaddleX's official ONNX model folders.
mod detect;
mod image_load;

pub use image_load::read_image;

use image::{Rgb, RgbImage, imageops::interpolate_bilinear};
use serde::Deserialize;
use std::{
    fmt,
    fs::File,
    io::BufReader,
    path::Path,
    str::FromStr,
    time::{Duration, Instant},
};
use tianruo_core::{
    ImageInput, OcrBackend, OcrCancellation, OcrControl, OcrError, OcrEvent, OcrMetrics,
    OcrOptions, OcrRequest, OcrResult, OcrStage, PixelFormat, Point, TextBlock,
};
use tianruo_onnx::OnnxSession;

pub const MAX_DETECTION_SIDE: u32 = 4000;

/// 转发 ONNX 运行库初始化，只缓存成功结果，失败后可以修复运行库并重试。
///
/// 此入口不加载模型、不创建模型会话（session），也不创建识别工作线程（worker）。
pub fn initialize_runtime() -> Result<(), OcrError> {
    tianruo_onnx::initialize_runtime()
}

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
    image: RgbImage,
    detection_input: Vec<f32>,
    recognition_input: Vec<f32>,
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
            image: RgbImage::new(0, 0),
            detection_input: Vec::new(),
            recognition_input: Vec::new(),
        })
    }

    pub fn options(&self) -> OcrOptions {
        self.size.options()
    }
}

impl OcrBackend for PaddleOcr {
    fn recognize(&mut self, request: &OcrRequest) -> Result<OcrResult, OcrError> {
        let cancellation = OcrCancellation::default();
        self.recognize_with(request, &OcrControl::new(&cancellation, &|_| {}))
    }

    fn recognize_with(
        &mut self,
        request: &OcrRequest,
        control: &OcrControl<'_>,
    ) -> Result<OcrResult, OcrError> {
        let started = Instant::now();
        request.options.validate()?;
        let detect_started = Instant::now();
        let boxes = detect_with_control(control, || {
            bgr_into(&request.image, &mut self.image);
            detect::detect(
                &mut self.detector,
                &self.image,
                request.options,
                &mut self.detection_input,
                control,
            )
        })?;
        let detect_time = detect_started.elapsed();
        let recognize_started = Instant::now();
        let blocks = recognize_boxes(control, boxes, |points| {
            let width = crop_with_control(
                &self.image,
                points,
                self.orientation.as_mut(),
                &mut self.recognition_input,
                Some(control),
            )?;
            self.recognizer.with_first_output_with_control(
                &[1, 3, 48, width],
                &self.recognition_input,
                control,
                |shape, data| decode(shape, data, &self.labels),
            )
        })?;
        let recognize_time = recognize_started.elapsed();
        Ok(result_with_metrics(
            request.generation,
            blocks,
            started,
            detect_time,
            recognize_time,
        ))
    }
}

fn result_with_metrics(
    generation: tianruo_core::Generation,
    blocks: Vec<TextBlock>,
    started: Instant,
    detect_time: Duration,
    recognize_time: Duration,
) -> OcrResult {
    let mut metrics = OcrMetrics::from_blocks(&blocks);
    metrics.detect_ms = detect_time.as_millis() as u64;
    metrics.recognize_ms = recognize_time.as_millis() as u64;
    metrics.total_ms = started.elapsed().as_millis() as u64;
    OcrResult {
        generation,
        blocks,
        metrics,
    }
}

fn detect_with_control(
    control: &OcrControl<'_>,
    detect: impl FnOnce() -> Result<Vec<[Point; 4]>, OcrError>,
) -> Result<Vec<[Point; 4]>, OcrError> {
    control.check_cancelled()?;
    control.report(OcrEvent::Detecting);
    control.check_cancelled()?;
    let boxes = detect()?;
    control.check_cancelled()?;
    Ok(boxes)
}

fn recognize_boxes(
    control: &OcrControl<'_>,
    boxes: Vec<[Point; 4]>,
    mut recognize: impl FnMut([Point; 4]) -> Result<(String, f32), OcrError>,
) -> Result<Vec<TextBlock>, OcrError> {
    let total = boxes.len();
    let mut blocks = Vec::with_capacity(total);
    for (index, points) in boxes.into_iter().enumerate() {
        control.check_cancelled()?;
        control.report(OcrEvent::Recognizing {
            index: index + 1,
            total,
        });
        control.check_cancelled()?;
        let (text, confidence) = recognize(points)?;
        control.check_cancelled()?;
        if !text.is_empty() {
            blocks.push(TextBlock {
                text,
                confidence,
                points,
            });
        }
    }
    control.check_cancelled()?;
    Ok(blocks)
}

#[cfg(test)]
fn bgr(input: &ImageInput) -> RgbImage {
    let mut image = RgbImage::new(0, 0);
    bgr_into(input, &mut image);
    image
}

fn bgr_into(input: &ImageInput, image: &mut RgbImage) {
    if image.dimensions() != (input.width(), input.height()) {
        let mut bytes = std::mem::take(image).into_raw();
        bytes.resize(input.width() as usize * input.height() as usize * 3, 0);
        // ImageInput 已验证尺寸和长度，这里固定为每像素三个字节。
        *image =
            RgbImage::from_raw(input.width(), input.height(), bytes).expect("有效的 BGR 缓冲尺寸");
    }
    let format = input.format();
    for (x, y, target) in image.enumerate_pixels_mut() {
        let offset = y as usize * input.stride() + x as usize * format.bytes_per_pixel();
        let pixel = &input.bytes()[offset..];
        *target = Rgb(match format {
            PixelFormat::Gray8 => [pixel[0]; 3],
            PixelFormat::Rgb8 | PixelFormat::Rgba8 => [pixel[2], pixel[1], pixel[0]],
            PixelFormat::Bgr8 | PixelFormat::Bgra8 => [pixel[0], pixel[1], pixel[2]],
        });
    }
}

// Rectify and resize in one sampling pass. Paddle rotates tall text crops 90° counterclockwise.
#[cfg(test)]
fn crop(
    image: &RgbImage,
    points: [Point; 4],
    orientation: Option<&mut OnnxSession>,
    input: &mut Vec<f32>,
) -> Result<usize, OcrError> {
    crop_with_control(image, points, orientation, input, None)
}

fn crop_with_control(
    image: &RgbImage,
    mut points: [Point; 4],
    orientation: Option<&mut OnnxSession>,
    input: &mut Vec<f32>,
    control: Option<&OcrControl<'_>>,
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
        let inverted = if let Some(control) = control {
            classifier.with_first_output_with_control(
                &[1, 3, 80, 160],
                input,
                control,
                upside_down,
            )?
        } else {
            classifier.with_first_output(&[1, 3, 80, 160], input, upside_down)?
        };
        if inverted {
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
    let mut text = String::with_capacity(shape[1] as usize * 3);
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

    #[cfg(windows)]
    #[test]
    fn initialize_runtime_forwards_retry_without_loading_models() {
        use std::{env, fs, process::Command};

        if let Some(source) = env::var_os("TIANRUO_TEST_PADDLE_RUNTIME_SOURCE") {
            fs::write("onnxruntime.dll", b"invalid runtime DLL").unwrap();
            let error = initialize_runtime().unwrap_err();
            assert!(matches!(
                error,
                OcrError::Stage {
                    stage: OcrStage::ModelLoad,
                    ..
                }
            ));
            assert!(error.to_string().contains("onnxruntime.dll"));
            eprintln!("Paddle 入口转发无效 DLL 错误：{error}");

            fs::copy(source, "onnxruntime.dll").unwrap();
            initialize_runtime().unwrap();
            initialize_runtime().unwrap();
            let Err(error) = PaddleOcr::load(".", ModelSize::Small, 2) else {
                panic!("初始化运行库后错误地接受了缺失模型");
            };
            assert!(matches!(
                error,
                OcrError::Stage {
                    stage: OcrStage::ModelLoad,
                    ..
                }
            ));
            assert!(error.to_string().contains("inference.yml"));
            initialize_runtime().unwrap();
            if let Some(root) = env::var_os("TIANRUO_PADDLE_MODELS") {
                PaddleOcr::load(root, ModelSize::Small, 2).unwrap();
                eprintln!("重复初始化后真实 Small 模型加载成功");
            }
            eprintln!("Paddle 入口同进程修复重试、重复初始化及模型缺失校验通过");
            return;
        }
        let Some(source) = env::var_os("ORT_DYLIB_PATH").filter(|p| !p.is_empty()) else {
            return; // 与 onnx retry 用例相同，由测试环境提供可安装的运行库。
        };
        let source = fs::canonicalize(source).unwrap();
        let dir = env::temp_dir().join(format!("tianruo-paddle-init-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let status = Command::new(env::current_exe().unwrap())
            .args([
                "--exact",
                "tests::initialize_runtime_forwards_retry_without_loading_models",
                "--nocapture",
            ])
            .current_dir(&dir)
            .env("TIANRUO_TEST_PADDLE_RUNTIME_SOURCE", source)
            .env("ORT_DYLIB_PATH", dir.join("onnxruntime.dll"))
            .status()
            .unwrap();
        fs::remove_dir_all(dir).unwrap();
        assert!(status.success());
    }

    fn assert_result_metrics(result: &OcrResult) {
        let metrics = result.metrics;
        let text = result.text();
        assert_eq!(metrics.blocks, result.blocks.len());
        assert_eq!(metrics.chars, text.chars().count());
        assert_eq!(metrics.lines, text.lines().count());
        assert!(
            metrics
                .confidence
                .is_some_and(|value| (0.0..=1.0).contains(&value))
        );
        assert!(metrics.total_ms + 1 >= metrics.detect_ms + metrics.recognize_ms);
    }

    fn assert_same_recognition(first: &OcrResult, next: &OcrResult) {
        assert_eq!(first.generation, next.generation);
        assert_eq!(first.blocks, next.blocks);
        assert_eq!(
            (
                first.metrics.blocks,
                first.metrics.chars,
                first.metrics.lines,
                first.metrics.confidence
            ),
            (
                next.metrics.blocks,
                next.metrics.chars,
                next.metrics.lines,
                next.metrics.confidence
            ),
        );
        assert_result_metrics(first);
        assert_result_metrics(next);
    }

    #[test]
    fn result_metrics_preserve_text_and_truncate_stage_milliseconds() {
        let started = Instant::now() - Duration::from_millis(20);
        let result = result_with_metrics(
            tianruo_core::Generation(9),
            vec![
                TextBlock {
                    text: "😀a".into(),
                    points: [Point::default(); 4],
                    confidence: 0.5,
                },
                TextBlock {
                    text: "ab\ncd\n".into(),
                    points: [Point::default(); 4],
                    confidence: 1.0,
                },
            ],
            started,
            Duration::from_micros(2750),
            Duration::from_micros(3500),
        );
        assert_eq!(result.generation, tianruo_core::Generation(9));
        assert_eq!(result.text(), "😀a\nab\ncd\n");
        let metrics = result.metrics;
        assert_eq!((metrics.blocks, metrics.chars, metrics.lines), (2, 9, 3));
        assert_eq!(metrics.chars, result.text().chars().count());
        assert_eq!(metrics.lines, result.text().lines().count());
        assert!((metrics.confidence.unwrap() - 0.875).abs() < 1e-6);
        assert_eq!((metrics.detect_ms, metrics.recognize_ms), (2, 3));
        assert!(metrics.total_ms >= 20);
        assert!(metrics.total_ms + 1 >= metrics.detect_ms + metrics.recognize_ms);
    }

    #[test]
    fn result_metrics_allow_empty_detection_without_confidence() {
        let result = result_with_metrics(
            tianruo_core::Generation(3),
            Vec::new(),
            Instant::now(),
            Duration::ZERO,
            Duration::ZERO,
        );
        assert_eq!(result.text(), "");
        let metrics = result.metrics;
        assert_eq!((metrics.blocks, metrics.chars, metrics.lines), (0, 0, 0));
        assert_eq!(metrics.confidence, None);
        assert_eq!((metrics.detect_ms, metrics.recognize_ms), (0, 0));
        assert!(metrics.total_ms + 1 >= metrics.detect_ms + metrics.recognize_ms);
    }

    #[test]
    fn progress_and_cancellation_never_return_partial_blocks() {
        use std::sync::Mutex;
        use tianruo_core::{OcrCancellation, OcrControl, OcrEvent};
        let cancellation = OcrCancellation::default();
        let events = Mutex::new(Vec::new());
        let report = |event| events.lock().unwrap().push(event);
        let control = OcrControl::new(&cancellation, &report);
        let points = [Point::default(); 4];
        let boxes = detect_with_control(&control, || Ok(vec![points, points])).unwrap();
        let blocks = recognize_boxes(&control, boxes, |_| Ok(("字".into(), 0.75))).unwrap();
        assert_eq!(
            blocks
                .iter()
                .map(|b| (b.text.as_str(), b.confidence))
                .collect::<Vec<_>>(),
            [("字", 0.75), ("字", 0.75)]
        );
        assert_eq!(
            *events.lock().unwrap(),
            [
                OcrEvent::Detecting,
                OcrEvent::Recognizing { index: 1, total: 2 },
                OcrEvent::Recognizing { index: 2, total: 2 }
            ]
        );
        let mut calls = 0;
        let result = recognize_boxes(&control, vec![points, points], |_| {
            calls += 1;
            cancellation.cancel();
            Ok(("半成品".into(), 1.))
        });
        assert_eq!(result, Err(OcrError::Cancelled));
        assert_eq!(calls, 1);
        assert_eq!(
            detect_with_control(&control, || panic!("取消后仍检测")),
            Err(OcrError::Cancelled)
        );
    }

    #[test]
    fn bgr_and_detection_buffers_reuse_storage_without_numeric_changes() {
        let input = ImageInput::new(
            2,
            2,
            7,
            PixelFormat::Rgb8,
            vec![1, 2, 3, 4, 5, 6, 0, 7, 8, 9, 10, 11, 12, 0],
        )
        .unwrap();
        let mut image = RgbImage::new(0, 0);
        bgr_into(&input, &mut image);
        assert_eq!(image.as_raw(), &[3, 2, 1, 6, 5, 4, 9, 8, 7, 12, 11, 10]);
        let pointer = image.as_ptr();
        let mut buffer = Vec::new();
        let first_shape = detect::normalize(&image, OcrOptions::default(), &mut buffer);
        let expected = buffer.clone();
        let tensor_pointer = buffer.as_ptr();
        bgr_into(&input, &mut image);
        assert_eq!(image.as_ptr(), pointer);
        assert_eq!(
            detect::normalize(&image, OcrOptions::default(), &mut buffer),
            first_shape
        );
        assert_eq!(buffer.as_ptr(), tensor_pointer);
        assert_eq!(buffer, expected);
        // 左上角采样由双线性插值取整，首像素 B 通道是 3。
        assert_eq!(buffer[0], (3. / 255. - 0.485) / 0.229);
    }

    #[test]
    fn normalized_pixels_match_legacy_allocation_path_exactly() {
        let source = RgbImage::from_fn(61, 43, |x, y| {
            Rgb([(x * 3) as u8, (y * 5) as u8, (x + y) as u8])
        });
        let input = ImageInput::new(61, 43, 61 * 3, PixelFormat::Rgb8, source.into_raw()).unwrap();
        // 保留优化前独立的整图转换和归一化，逐位比较所有浮点数。
        let legacy = RgbImage::from_fn(61, 43, |x, y| {
            let offset = y as usize * input.stride() + x as usize * 3;
            let p = &input.bytes()[offset..];
            Rgb([p[2], p[1], p[0]])
        });
        let mut image = RgbImage::new(0, 0);
        bgr_into(&input, &mut image);
        let mut actual = Vec::new();
        let (w, h, dx, dy) = detect::normalize(&image, OcrOptions::default(), &mut actual);
        assert_eq!((w, h), (64, 32));
        let mut expected = vec![0.; 3 * w * h];
        for y in 0..h {
            let sy = ((y as f32 + 0.5) * dy - 0.5).clamp(0., 42.);
            for x in 0..w {
                let sx = ((x as f32 + 0.5) * dx - 0.5).clamp(0., 60.);
                let pixel = interpolate_bilinear(&legacy, sx, sy).unwrap_or(Rgb([255; 3]));
                for c in 0..3 {
                    expected[(c * h + y) * w + x] = (pixel[c] as f32 / 255.
                        - [0.485, 0.456, 0.406][c])
                        / [0.229, 0.224, 0.225][c];
                }
            }
        }
        assert_eq!(actual, expected);
        let labels = ["", "甲", "乙"].map(String::from);
        let points = [[Point { x: 20, y: 0 }; 4], [Point { x: 1, y: 0 }; 4]];
        let cancellation = OcrCancellation::default();
        let blocks = recognize_boxes(
            &OcrControl::new(&cancellation, &|_| {}),
            points.to_vec(),
            |p| {
                if p[0].x == 20 {
                    decode(&[1, 1, 3], &[0., 0.75, 0.25], &labels)
                } else {
                    decode(&[1, 1, 3], &[0., 0.25, 0.875], &labels)
                }
            },
        )
        .unwrap();
        assert_eq!(
            blocks,
            [
                TextBlock {
                    text: "甲".into(),
                    points: points[0],
                    confidence: 0.75
                },
                TextBlock {
                    text: "乙".into(),
                    points: points[1],
                    confidence: 0.875
                }
            ]
        );
    }

    #[test]
    fn installed_fixture_progress_reuses_buffers_and_cancellation_keeps_engine_usable() {
        use std::sync::Mutex;
        let Some(root) = std::env::var_os("TIANRUO_PADDLE_MODELS") else {
            return;
        };
        let fixture = std::env::var_os("TIANRUO_OCR_FIXTURE")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| {
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../apps/desktop/tests/fixtures/ocr_sample.png")
            });
        let mut engine = PaddleOcr::load(root, ModelSize::Small, 2).unwrap();
        let request = OcrRequest {
            generation: tianruo_core::Generation(1),
            image: read_image(&fixture).unwrap(),
            options: engine.options(),
        };
        let first = engine.recognize(&request).unwrap();
        assert_eq!(
            first.text(),
            "天若 OCR 测试样例 2026\n第二行：实机验收 ABC 123"
        );
        let pointers = (
            engine.image.as_ptr(),
            engine.detection_input.as_ptr(),
            engine.recognition_input.as_ptr(),
        );
        let events = Mutex::new(Vec::new());
        let cancellation = OcrCancellation::default();
        let report = |event| events.lock().unwrap().push(event);
        let second = engine
            .recognize_with(&request, &OcrControl::new(&cancellation, &report))
            .unwrap();
        assert_same_recognition(&first, &second);
        assert_eq!(
            pointers,
            (
                engine.image.as_ptr(),
                engine.detection_input.as_ptr(),
                engine.recognition_input.as_ptr()
            )
        );
        let events = events.into_inner().unwrap();
        assert_eq!(events[0], OcrEvent::Detecting);
        let total = events.len() - 1;
        assert_eq!(total, 2);
        for (index, event) in events[1..].iter().enumerate() {
            assert_eq!(
                *event,
                OcrEvent::Recognizing {
                    index: index + 1,
                    total
                }
            );
        }
        let cancel_second = |event| {
            if matches!(event, OcrEvent::Recognizing { index: 2, .. }) {
                cancellation.cancel();
            }
        };
        assert_eq!(
            engine.recognize_with(&request, &OcrControl::new(&cancellation, &cancel_second)),
            Err(OcrError::Cancelled)
        );
        assert_same_recognition(&first, &engine.recognize(&request).unwrap());
        let before = |event| {
            if event == OcrEvent::Detecting {
                cancellation.cancel();
            }
        };
        let fresh = OcrCancellation::default();
        fresh.cancel();
        assert_eq!(
            engine.recognize_with(&request, &OcrControl::new(&fresh, &before)),
            Err(OcrError::Cancelled)
        );
    }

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
