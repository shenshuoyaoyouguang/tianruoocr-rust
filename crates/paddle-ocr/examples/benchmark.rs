use std::{env, error::Error, path::PathBuf, time::Instant};
use tianruo_core::{Generation, ImageInput, OcrBackend, OcrRequest, PixelFormat};
use tianruo_evaluator::latency_stats;
use tianruo_paddle_ocr::{ModelSize, PaddleOcr};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = env::args_os().skip(1);
    let usage = "usage: benchmark MODEL_ROOT IMAGE tiny|small [WARMUP] [RUNS]";
    let root = PathBuf::from(args.next().ok_or(usage)?);
    let path = PathBuf::from(args.next().ok_or(usage)?);
    let size = match args.next().and_then(|x| x.into_string().ok()).as_deref() {
        Some("tiny") => ModelSize::Tiny,
        Some("small") => ModelSize::Small,
        Some("medium") => ModelSize::Medium,
        _ => return Err("model size must be tiny, small or medium".into()),
    };
    let warmup = args
        .next()
        .map(|x| x.to_string_lossy().parse())
        .transpose()?
        .unwrap_or(2);
    let runs: usize = args
        .next()
        .map(|x| x.to_string_lossy().parse())
        .transpose()?
        .unwrap_or(7);
    if args.next().is_some() || runs == 0 {
        return Err(usage.into());
    }

    let started = Instant::now();
    let mut engine = PaddleOcr::load(root, size, 2)?;
    let model_load_ms = started.elapsed().as_secs_f64() * 1000.;
    let rgb = image::open(path)?.to_rgb8();
    let (width, height) = rgb.dimensions();
    let request = OcrRequest {
        generation: Generation(1),
        image: ImageInput::new(
            width,
            height,
            width as usize * 3,
            PixelFormat::Rgb8,
            rgb.into_raw(),
        )?,
        options: engine.options(),
    };
    for _ in 0..warmup {
        engine.recognize(&request)?;
    }
    let mut samples = Vec::with_capacity(runs);
    let mut result = None;
    for _ in 0..runs {
        let started = Instant::now();
        result = Some(engine.recognize(&request)?);
        samples.push(started.elapsed().as_secs_f64() * 1000.);
    }
    let stats = latency_stats(&samples).expect("validated positive run count");
    println!(
        "model={size:?} input={width}x{height} threads=2 warmup={warmup} runs={runs} load_ms={model_load_ms:.1} p50_ms={:.1} p95_ms={:.1} max_ms={:.1}",
        stats.p50, stats.p95, stats.max
    );
    println!("{}", result.expect("at least one run").text());
    Ok(())
}
