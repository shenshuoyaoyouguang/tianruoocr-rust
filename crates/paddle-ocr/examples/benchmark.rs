use std::{
    env, error::Error, ffi::OsString, fmt::Write, fs, path::Path, sync::Mutex, time::Instant,
};
use tianruo_core::{Generation, OcrBackend, OcrCancellation, OcrControl, OcrEvent, OcrRequest};
use tianruo_evaluator::latency_stats;
use tianruo_paddle_ocr::{ModelSize, PaddleOcr, read_image};

fn json_string(value: &str) -> String {
    let mut quoted = String::from("\"");
    for c in value.chars() {
        match c {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            '\0'..='\x1f' => write!(quoted, "\\u{:04x}", c as u32).unwrap(),
            _ => quoted.push(c),
        }
    }
    quoted.push('"');
    quoted
}

#[cfg(windows)]
fn rss_mb() -> Option<f64> {
    let query = format!("(Get-Process -Id {}).WorkingSet64", std::process::id());
    let output = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &query])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let bytes = std::str::from_utf8(&output.stdout)
        .ok()?
        .trim()
        .parse::<u64>()
        .ok()?;
    Some(bytes as f64 / (1024. * 1024.))
}

#[cfg(not(windows))]
fn rss_mb() -> Option<f64> {
    let status = fs::read_to_string("/proc/self/status").ok()?;
    let rss = status
        .lines()
        .find_map(|line| line.strip_prefix("VmRSS:"))?;
    Some(rss.split_whitespace().next()?.parse::<f64>().ok()? / 1024.0)
}

fn cpu_name() -> String {
    fs::read_to_string("/proc/cpuinfo")
        .ok()
        .and_then(|info| {
            info.lines().find_map(|line| {
                let (key, value) = line.split_once(':')?;
                key.trim()
                    .eq_ignore_ascii_case("model name")
                    .then(|| value.trim().to_owned())
            })
        })
        .or_else(|| env::var("PROCESSOR_IDENTIFIER").ok())
        .unwrap_or_else(|| env::consts::ARCH.to_owned())
}

const USAGE: &str =
    "usage: benchmark MODEL_ROOT IMAGE [IMAGE ...] tiny|small|medium [WARMUP] [RUNS] [THREADS]";

struct Args<'a> {
    root: &'a Path,
    images: &'a [OsString],
    size: ModelSize,
    warmup: usize,
    runs: usize,
    threads: usize,
}

fn parse_args(args: &[OsString]) -> Result<Args<'_>, Box<dyn Error>> {
    let (root, rest) = args.split_first().ok_or(USAGE)?;
    let (index, size) = rest
        .iter()
        .enumerate()
        .rev()
        .find_map(|(i, arg)| {
            arg.to_str()?
                .parse::<ModelSize>()
                .ok()
                .map(|size| (i, size))
        })
        .ok_or(USAGE)?;
    let images = &rest[..index];
    let mut counts = rest[index + 1..].iter();
    let warmup = counts
        .next()
        .map(|x| x.to_string_lossy().parse())
        .transpose()?
        .unwrap_or(2);
    let runs = counts
        .next()
        .map(|x| x.to_string_lossy().parse())
        .transpose()?
        .unwrap_or(7);
    let threads = counts
        .next()
        .map(|x| x.to_string_lossy().parse())
        .transpose()?
        .unwrap_or(2);
    if images.is_empty() || counts.next().is_some() || runs == 0 {
        return Err(USAGE.into());
    }
    Ok(Args {
        root: Path::new(root),
        images,
        size,
        warmup,
        runs,
        threads,
    })
}

fn benchmark_image(
    engine: &mut PaddleOcr,
    path: &Path,
    warmup: usize,
    runs: usize,
) -> Result<String, Box<dyn Error>> {
    let image = read_image(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let (width, height) = (image.width(), image.height());
    let request = OcrRequest {
        generation: Generation(1),
        image,
        options: engine.options(),
    };
    let started = Instant::now();
    let mut result = engine.recognize(&request)?;
    let first_ms = started.elapsed().as_secs_f64() * 1000.;
    for _ in 0..warmup {
        engine.recognize(&request)?;
    }
    let mut samples = Vec::with_capacity(runs);
    let mut detect_ms = 0.;
    let mut recognize_ms = 0.;
    for _ in 0..runs {
        let started = Instant::now();
        let recognition_started = Mutex::new(None);
        let report = |event| {
            if matches!(event, OcrEvent::Recognizing { .. }) {
                recognition_started
                    .lock()
                    .unwrap()
                    .get_or_insert_with(Instant::now);
            }
        };
        let cancellation = OcrCancellation::default();
        result = engine.recognize_with(&request, &OcrControl::new(&cancellation, &report))?;
        let finished = Instant::now();
        let split = recognition_started
            .into_inner()
            .unwrap()
            .unwrap_or(finished);
        detect_ms += split.duration_since(started).as_secs_f64() * 1000.;
        recognize_ms += finished.duration_since(split).as_secs_f64() * 1000.;
        samples.push(finished.duration_since(started).as_secs_f64() * 1000.);
    }
    let detect_ms = detect_ms / runs as f64;
    let recognize_ms = recognize_ms / runs as f64;
    let stats = latency_stats(&samples).expect("validated positive run count");
    Ok(format!(
        r#"  {{
    "path": {path},
    "width": {width},
    "height": {height},
    "first_ms": {first_ms},
    "detect_ms": {detect_ms},
    "recognize_ms": {recognize_ms},
    "stage_timing_statistic": "arithmetic-mean",
    "latency_ms": {{
      "samples": {samples:?},
      "p50": {p50},
      "p95": {p95},
      "max": {max}
    }},
    "block_count": {blocks},
    "text": {text}
  }}"#,
        path = json_string(&path.to_string_lossy()),
        p50 = stats.p50,
        p95 = stats.p95,
        max = stats.max,
        blocks = result.blocks.len(),
        text = json_string(&result.text()),
    ))
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let Args {
        root,
        images,
        size,
        warmup,
        runs,
        threads,
    } = parse_args(&args)?;
    let started = Instant::now();
    let mut engine = PaddleOcr::load(root, size, threads)?;
    let model_load_ms = started.elapsed().as_secs_f64() * 1000.;
    let mut inputs = Vec::with_capacity(images.len());
    for path in images {
        inputs.push(benchmark_image(&mut engine, Path::new(path), warmup, runs)?);
    }
    println!(
        r#"{{
  "model": "PP-OCRv6_{size}",
  "engine": "onnxruntime-cpu",
  "intra_threads": {threads},
  "percentile_method": "nearest-rank",
  "timing_scope": "predecoded-image-to-ocr-result",
  "cpu": {cpu},
  "pipeline_init_ms": {model_load_ms},
  "warmup_runs": {warmup},
  "measured_runs_per_image": {runs},
  "inputs": [
{inputs}
  ],
  "rss_mb": {rss}
}}"#,
        cpu = json_string(&cpu_name()),
        inputs = inputs.join(",\n"),
        rss = rss_mb().map_or_else(|| "null".to_owned(), |mb| mb.to_string()),
    );
    Ok(())
}

#[test]
fn escapes_paths_and_raw_ocr_text_as_json() {
    assert_eq!(
        json_string("C:\\图\n\"\t\0"),
        r#""C:\\图\u000a\"\u0009\u0000""#
    );
}

#[test]
fn accepts_one_or_more_images_with_optional_counts() {
    let single = ["models", "a.png", "tiny"].map(OsString::from);
    let args = parse_args(&single).unwrap();
    assert_eq!(args.images, &single[1..2]);
    assert_eq!((args.size, args.warmup, args.runs), (ModelSize::Tiny, 2, 7));

    let multi = ["models", "a.png", "图 b.png", "small", "0", "3"].map(OsString::from);
    let args = parse_args(&multi).unwrap();
    assert_eq!(args.images, &multi[1..3]);
    assert_eq!(
        (args.size, args.warmup, args.runs),
        (ModelSize::Small, 0, 3)
    );
}

#[test]
fn keeps_warmup_compatibility_and_accepts_explicit_threads() {
    let old = ["models", "a.png", "small", "2", "7"].map(OsString::from);
    let args = parse_args(&old).unwrap();
    assert_eq!((args.warmup, args.runs, args.threads), (2, 7, 2));
    let new = ["models", "a.png", "small", "2", "7", "4"].map(OsString::from);
    assert_eq!(parse_args(&new).unwrap().threads, 4);
}

#[test]
fn rejects_missing_images_or_invalid_counts() {
    assert!(parse_args(&["models", "tiny"].map(OsString::from)).is_err());
    assert!(parse_args(&["models", "a.png", "tiny", "1", "0"].map(OsString::from)).is_err());
    assert!(parse_args(&["models", "a.png", "tiny", "-1"].map(OsString::from)).is_err());
}
