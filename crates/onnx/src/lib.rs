//! CPU inference for single-input OCR models with float32 tensors.

use ort::{
    session::Session,
    value::{Outlet, TensorElementType, TensorRef, ValueType},
};
use std::{path::Path, sync::LazyLock};
use tianruo_core::{OcrError, OcrStage};

// ort permits one environment per process, shared by detection and recognition.
static ENV: LazyLock<ort::Result<ort::environment::Environment>> =
    LazyLock::new(|| ort::init().build());

pub struct OnnxSession(Session);

#[derive(Debug)]
pub struct FloatTensor {
    pub shape: Vec<i64>,
    pub data: Vec<f32>,
}

fn inference_error(error: impl std::fmt::Display) -> OcrError {
    OcrError::at(OcrStage::Inference, error)
}

fn validate_input(shape: &[usize], len: usize) -> Result<(), OcrError> {
    if shape.is_empty() || shape.contains(&0) {
        return Err(inference_error("expected positive OCR input dimensions"));
    }
    let count = shape
        .iter()
        .copied()
        .try_fold(1usize, usize::checked_mul)
        .ok_or_else(|| inference_error("input shape overflows usize"))?;
    if count != len {
        return Err(inference_error(format_args!(
            "input shape {shape:?} requires {count} values, got {len}"
        )));
    }
    Ok(())
}

fn validate_output(name: &str, data: &[f32]) -> Result<(), OcrError> {
    if let Some(index) = data.iter().position(|value| !value.is_finite()) {
        return Err(inference_error(format_args!(
            "ONNX output {name:?} contains a non-finite value at index {index}: {}",
            data[index]
        )));
    }
    Ok(())
}

fn validate_tensor(
    path: &Path,
    role: &str,
    port: &str,
    actual: &ValueType,
    expected: &[i64],
) -> Result<(), OcrError> {
    if let ValueType::Tensor {
        ty: TensorElementType::Float32,
        shape,
        ..
    } = actual
        && shape.len() == expected.len()
        && shape
            .iter()
            .zip(expected)
            .all(|(&got, &want)| got == -1 || (got > 0 && (want == -1 || got == want)))
    {
        return Ok(());
    }
    Err(OcrError::at(
        OcrStage::ModelLoad,
        format_args!(
            "{role} {} {port}: expected float32 {expected:?}, actual {actual}",
            path.display()
        ),
    ))
}

impl OnnxSession {
    /// Zero lets ONNX Runtime choose the intra-op thread count.
    pub fn load(path: impl AsRef<Path>, intra_threads: usize) -> Result<Self, OcrError> {
        if intra_threads > i32::MAX as usize {
            return Err(OcrError::InvalidOptions(
                "intra-op thread count exceeds i32",
            ));
        }
        let path = path.as_ref();
        let load_error = |error: &dyn std::fmt::Display| {
            OcrError::at(
                OcrStage::ModelLoad,
                format_args!("{}: {error}", path.display()),
            )
        };
        let env = ENV.as_ref().map_err(|error| load_error(error))?;
        let session = Session::builder(env)
            .map_err(|error| load_error(&error))?
            .with_intra_threads(intra_threads)
            .map_err(|error| load_error(&error))?
            .commit_from_file(path)
            .map_err(|error| load_error(&error))?;
        if session.inputs().len() != 1 {
            return Err(load_error(&format_args!(
                "expected 1 OCR model input, actual {}",
                session.inputs().len()
            )));
        }
        Ok(Self(session))
    }

    /// Checks a single-input, single-output float model. -1 allows any positive dimension.
    pub fn load_checked(
        path: impl AsRef<Path>,
        intra_threads: usize,
        role: &str,
        input: &[i64],
        output: &[i64],
    ) -> Result<Self, OcrError> {
        let path = path.as_ref();
        let session = Self::load(path, intra_threads)?;
        validate_tensor(path, role, "input", session.inputs()[0].dtype(), input)?;
        let [outlet] = session.outputs() else {
            return Err(OcrError::at(
                OcrStage::ModelLoad,
                format_args!(
                    "{role} {}: expected 1 output, actual {}",
                    path.display(),
                    session.outputs().len()
                ),
            ));
        };
        validate_tensor(path, role, "output", outlet.dtype(), output)?;
        Ok(session)
    }

    pub fn inputs(&self) -> &[Outlet] {
        self.0.inputs()
    }

    pub fn outputs(&self) -> &[Outlet] {
        self.0.outputs()
    }

    fn infer(
        &mut self,
        shape: &[usize],
        data: &[f32],
    ) -> Result<ort::session::SessionOutputs<'_>, OcrError> {
        validate_input(shape, data.len())?;
        let input = TensorRef::from_array_view((shape, data)).map_err(inference_error)?;
        self.0.run(ort::inputs![input]).map_err(inference_error)
    }

    /// Borrows the first output for postprocessing while ONNX Runtime owns its buffer.
    pub fn with_first_output<T>(
        &mut self,
        shape: &[usize],
        data: &[f32],
        consume: impl FnOnce(&[i64], &[f32]) -> Result<T, OcrError>,
    ) -> Result<T, OcrError> {
        let (name, value) = self
            .infer(shape, data)?
            .into_iter()
            .next()
            .ok_or_else(|| inference_error("ONNX model returned no outputs"))?;
        let (shape, data) = float_output(name, &value)?;
        consume(shape, data)
    }

    /// Returns owned float tensors in model output order.
    pub fn run(&mut self, shape: &[usize], data: &[f32]) -> Result<Vec<FloatTensor>, OcrError> {
        self.infer(shape, data)?
            .into_iter()
            .map(|(name, value)| {
                let (shape, data) = float_output(name, &value)?;
                Ok(FloatTensor {
                    shape: shape.to_vec(),
                    data: data.to_vec(),
                })
            })
            .collect()
    }
}

fn float_output<'a>(
    name: &str,
    value: &'a ort::value::DynValue,
) -> Result<(&'a [i64], &'a [f32]), OcrError> {
    let (shape, data) = value.try_extract_tensor::<f32>().map_err(inference_error)?;
    validate_output(name, data)?;
    Ok((shape, data))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_static_tensor_contracts_and_defers_dynamic_axes() {
        let check = |ty, shape: &[i64], expected: &[i64]| {
            let actual = ValueType::Tensor {
                ty,
                shape: shape.into(),
                dimension_symbols: ort::value::SymbolicDimensions::empty(shape.len()),
            };
            validate_tensor(
                Path::new("rec.onnx"),
                "recognizer",
                "output",
                &actual,
                expected,
            )
        };
        let float = TensorElementType::Float32;
        let input = [1, 3, 48, -1];
        assert!(check(float, &[-1, 3, 48, 320], &input).is_ok());
        assert!(check(float, &[1, 1, 48, 320], &input).is_err());
        assert!(check(float, &[1, 3, 32, 320], &input).is_err());
        assert!(check(float, &[1, 3, 48, 0], &input).is_err());
        assert!(check(TensorElementType::Int64, &input, &input).is_err());
        let ctc = [1, -1, 5];
        assert!(check(float, &[1, -1, -1], &ctc).is_ok());
        assert!(check(float, &[1, 1, 32, 32], &ctc).is_err());
        let error = check(float, &[1, 80, 6], &ctc).unwrap_err();
        assert!(matches!(
            error,
            OcrError::Stage {
                stage: OcrStage::ModelLoad,
                ..
            }
        ));
        let message = error.to_string();
        assert!(message.contains("recognizer rec.onnx output"));
        assert!(message.contains("expected float32 [1, -1, 5]"));
        assert!(message.contains("actual") && message.contains("80, 6"));
    }

    #[test]
    fn float_output_borrows_the_runtime_buffer() {
        let values = vec![0.25_f32, 0.75];
        let ptr = values.as_ptr();
        let value = ort::value::Tensor::from_array(([1usize, 2], values))
            .unwrap()
            .into_dyn();
        let (shape, data) = float_output("scores", &value).unwrap();
        assert_eq!(shape, [1, 2]);
        assert_eq!(data.as_ptr(), ptr);
    }

    #[test]
    fn identifies_non_finite_outputs_before_copying_them() {
        assert_eq!(validate_output("scores", &[0., f32::MAX, -1.]), Ok(()));
        for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let error = validate_output("scores", &[0., value, 1.]).unwrap_err();
            assert!(matches!(
                error,
                OcrError::Stage {
                    stage: OcrStage::Inference,
                    ..
                }
            ));
            assert!(error.to_string().contains("scores"));
            assert!(error.to_string().contains("index 1"));
        }
    }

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
