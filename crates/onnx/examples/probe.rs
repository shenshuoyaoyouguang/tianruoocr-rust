use std::{env, error::Error};
use tianruo_onnx::OnnxSession;

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = env::args_os().skip(1);
    let usage = "usage: probe MODEL.onnx 1,3,48,320";
    let model = args.next().ok_or(usage)?;
    let dims = args.next().ok_or(usage)?;
    if args.next().is_some() {
        return Err(usage.into());
    }
    let shape = dims
        .to_str()
        .ok_or(usage)?
        .split(',')
        .map(str::parse::<usize>)
        .collect::<Result<Vec<_>, _>>()?;
    let count = shape
        .iter()
        .copied()
        .try_fold(1usize, usize::checked_mul)
        .ok_or("input shape overflow")?;
    let mut input = Vec::new();
    input.try_reserve_exact(count)?;
    input.resize(count, 0.0);
    let mut session = OnnxSession::load(model, 0)?;
    for outlet in session.inputs() {
        println!("input {} {}", outlet.name(), outlet.dtype());
    }
    let outputs = session.run(&shape, &input)?;
    if outputs.is_empty() || outputs.iter().any(|tensor| tensor.data.is_empty()) {
        return Err("model returned empty output".into());
    }
    for (outlet, tensor) in session.outputs().iter().zip(outputs) {
        println!(
            "output {} {} -> {:?}",
            outlet.name(),
            outlet.dtype(),
            tensor.shape
        );
        if !tensor.data.iter().all(|value| value.is_finite()) {
            return Err("output contains non-finite values".into());
        }
    }
    Ok(())
}
