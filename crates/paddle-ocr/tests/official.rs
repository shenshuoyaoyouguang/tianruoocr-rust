use std::env;
use tianruo_core::{Generation, ImageInput, OcrBackend, OcrRequest, PixelFormat};
use tianruo_paddle_ocr::{ModelSize, PaddleOcr};

#[test]
#[ignore = "requires official PP-OCRv6 model files and a labeled crop fixture"]
fn all_sizes_match_paddleocr_38_on_known_crop() {
    let root = env::var_os("TIANRUO_PADDLE_MODELS")
        .expect("set TIANRUO_PADDLE_MODELS to official PP-OCRv6 model directories");
    let fixture = env::var_os("TIANRUO_OCR_FIXTURE")
        .expect("set TIANRUO_OCR_FIXTURE to the labeled PNG crop");
    let expected = "先有三星后有仙，曲面大屏赛神仙\nnote7已经能炸天，买了三星当神仙";
    for size in [ModelSize::Tiny, ModelSize::Small, ModelSize::Medium] {
        let rgb = image::open(&fixture).unwrap().to_rgb8();
        let (w, h) = rgb.dimensions();
        let mut engine = PaddleOcr::load(&root, size, 2).unwrap();
        let request = OcrRequest {
            generation: Generation(7),
            image: ImageInput::new(w, h, w as usize * 3, PixelFormat::Rgb8, rgb.into_raw())
                .unwrap(),
            options: engine.options(),
        };
        let result = engine.recognize(&request).unwrap();
        assert_eq!(result.generation, request.generation);
        assert_eq!(result.text(), expected, "{size:?}: {:?}", result.blocks);
        for block in result.blocks {
            assert!((0.0..=1.0).contains(&block.confidence));
            assert!(
                block
                    .points
                    .iter()
                    .all(|p| (0..w as i32).contains(&p.x) && (0..h as i32).contains(&p.y))
            );
        }
    }
}
