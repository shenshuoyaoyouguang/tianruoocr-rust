//! CPU inference for single-input OCR models with float32 tensors.

use ort::{
    session::Session,
    value::{Outlet, TensorRef},
};
use std::{path::Path, sync::LazyLock};
use tianruo_core::OcrError;

// ort permits one environment per process, shared by detection and recognition.
static ENV: LazyLock<ort::Result<ort::environment::Environment>> =
    LazyLock::new(|| ort::init().build());

pub struct OnnxSession(Session);

#[derive(Debug)]
pub struct FloatTensor {
    pub shape: Vec<i64>,
    pub data: Vec<f32>,
}

fn backend(error: impl std::fmt::Display) -> OcrError {
    OcrError::Backend(error.to_string())
}

fn validate_input(shape: &[usize], len: usize) -> Result<(), OcrError> {
    if shape.is_empty() || shape.contains(&0) {
        return Err(backend("expected positive OCR input dimensions"));
    }
    let count = shape
        .iter()
        .copied()
        .try_fold(1usize, usize::checked_mul)
        .ok_or_else(|| backend("input shape overflows usize"))?;
    if count != len {
        return Err(backend(format!(
            "input shape {shape:?} requires {count} values, got {len}"
        )));
    }
    Ok(())
}

impl OnnxSession {
    /// Zero lets ONNX Runtime choose the intra-op thread count.
    pub fn load(path: impl AsRef<Path>, intra_threads: usize) -> Result<Self, OcrError> {
        if intra_threads > i32::MAX as usize {
            return Err(OcrError::InvalidOptions(
                "intra-op thread count exceeds i32",
            ));
        }
        let env = ENV.as_ref().map_err(backend)?;
        let session = Session::builder(env)
            .map_err(backend)?
            .with_intra_threads(intra_threads)
            .map_err(backend)?
            .commit_from_file(path)
            .map_err(backend)?;
        if session.inputs().len() != 1 {
            return Err(backend("expected a single OCR model input"));
        }
        Ok(Self(session))
    }

    pub fn inputs(&self) -> &[Outlet] {
        self.0.inputs()
    }

    pub fn outputs(&self) -> &[Outlet] {
        self.0.outputs()
    }

    /// Returns float tensors in model output order.
    pub fn run(&mut self, shape: &[usize], data: &[f32]) -> Result<Vec<FloatTensor>, OcrError> {
        validate_input(shape, data.len())?;
        let input = TensorRef::from_array_view((shape, data)).map_err(backend)?;
        let outputs = self.0.run(ort::inputs![input]).map_err(backend)?;
        outputs
            .into_iter()
            .map(|(_, value)| {
                let (shape, data) = value.try_extract_tensor::<f32>().map_err(backend)?;
                Ok(FloatTensor {
                    shape: shape.to_vec(),
                    data: data.to_vec(),
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_shape_before_creating_a_tensor() {
        assert_eq!(validate_input(&[1, 3, 2, 4], 24), Ok(()));
        assert!(validate_input(&[], 1).is_err());
        assert!(validate_input(&[1, 0], 0).is_err());
        assert!(validate_input(&[usize::MAX, 2], 0).is_err());
        assert!(validate_input(&[3, 2], 5).is_err());
        assert!(validate_input(&[3, 2], 7).is_err());
    }
}
