use std::{
    env,
    path::{Path, PathBuf},
};
use tianruo_core::{Generation, ImageInput, OcrBackend, OcrError, OcrRequest, OcrStage};
use tianruo_paddle_ocr::{ModelSize, PaddleOcr};

#[test]
#[ignore = "requires at least one official PP-OCRv6 ONNX model pair"]
fn installed_sizes_match_the_official_fixture() {
    let root = env::var_os("TIANRUO_PADDLE_MODELS")
        .expect("set TIANRUO_PADDLE_MODELS to official PP-OCRv6 model directories");
    let sizes: Vec<_> = ModelSize::ALL
        .into_iter()
        .filter(|size| {
            ["det", "rec"].into_iter().all(|task| {
                Path::new(&root)
                    .join(size.directory_name(task))
                    .join("inference.onnx")
                    .is_file()
            })
        })
        .collect();
    assert!(
        !sizes.is_empty(),
        "no official model pair found in {root:?}"
    );
    let detector = Path::new(&root)
        .join(sizes[0].directory_name("det"))
        .join("inference.onnx");
    let Err(error) = PaddleOcr::load_with_orientation(&root, sizes[0], 2, Some(&detector)) else {
        panic!("accepted a detector as the orientation model");
    };
    assert!(matches!(
        error,
        OcrError::Stage {
            stage: OcrStage::ModelLoad,
            ..
        }
    ));
    let message = error.to_string();
    assert!(
        message.contains("text-line orientation")
            && message.contains(&detector.display().to_string()),
        "{message}"
    );

    let orientation = env::var_os("TIANRUO_TEXTLINE_ORIENTATION_MODEL").map(PathBuf::from);
    let fixture = env::var_os("TIANRUO_OCR_FIXTURE")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../apps/desktop/tests/fixtures/ocr_sample.png")
        });
    let rgb = image::open(&fixture)
        .unwrap_or_else(|error| panic!("open OCR fixture {}: {error}", fixture.display()))
        .into_rgb8();
    let (w, h) = rgb.dimensions();
    let expected = "天若 OCR 测试样例2026\n第二行：实机验收 ABC 123";
    let normalize = |text: String| text.replace("样例 2026", "样例2026");
    for size in sizes {
        let mut engine = PaddleOcr::load_with_orientation(&root, size, 2, orientation.as_deref())
            .unwrap_or_else(|err| panic!("load {size:?} from {root:?}: {err}"));
        let request = OcrRequest {
            generation: Generation(7),
            image: ImageInput::from_rgb8(w, h, rgb.as_raw().clone()).unwrap(),
            options: engine.options(),
        };
        let result = engine.recognize(&request).unwrap();
        assert_eq!(result.generation, request.generation);
        assert_eq!(
            normalize(result.text()),
            expected,
            "{size:?}: {:?}",
            result.blocks
        );
        assert_eq!(result.blocks.len(), 2, "{size:?}");
        for block in &result.blocks {
            assert!(
                (0.0..=1.0).contains(&block.confidence),
                "{size:?}: {block:?}"
            );
        }
        if size == ModelSize::Small {
            use imageproc::geometric_transformations::{
                Border, Interpolation, rotate_about_center_no_crop,
            };
            let tilted = rotate_about_center_no_crop(
                &rgb,
                20_f32.to_radians(),
                Interpolation::Bilinear,
                Border::Constant(image::Rgb([255; 3])),
            );
            let result = engine
                .recognize(&OcrRequest {
                    image: ImageInput::from_rgb8(
                        tilted.width(),
                        tilted.height(),
                        tilted.into_raw(),
                    )
                    .unwrap(),
                    ..request
                })
                .unwrap();
            assert_eq!(
                normalize(result.text()),
                expected,
                "clockwise 20°: {:?}",
                result.blocks
            );
        }
        if orientation.is_some() {
            let rotated = image::imageops::rotate180(&rgb);
            let inverted = OcrRequest {
                image: ImageInput::from_rgb8(w, h, rotated.into_raw()).unwrap(),
                ..request
            };
            let result = engine.recognize(&inverted).unwrap();
            // The classifier corrects each line, while boxes stay in screenshot order.
            let reversed = expected.lines().rev().collect::<Vec<_>>().join("\n");
            assert_eq!(
                normalize(result.text()),
                reversed,
                "{size:?}: {:?}",
                result.blocks
            );
        }
    }
}
