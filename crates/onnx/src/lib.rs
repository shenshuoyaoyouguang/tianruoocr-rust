//! CPU inference for single-input OCR models with float32 tensors.

use ort::{
    environment::Environment,
    session::{RunOptions, Session},
    value::{Outlet, TensorElementType, TensorRef, ValueType},
};
use std::{
    path::Path,
    sync::{Arc, Mutex},
};
use tianruo_core::{OcrControl, OcrError, OcrStage};

fn with_run_options<T>(
    control: &OcrControl<'_>,
    run: impl FnOnce(&RunOptions) -> Result<T, OcrError>,
) -> Result<T, OcrError> {
    control.check_cancelled()?;
    // 每次推理独立创建，迟到的取消回调不会污染下一次运行。
    let options = Arc::new(RunOptions::new().map_err(inference_error)?);
    let terminate = Arc::clone(&options);
    let _registration = control.on_cancel(move || {
        let _ = terminate.terminate();
    });
    control.check_cancelled()?;
    let result = run(&options);
    control.check_cancelled()?;
    result
}

fn environment() -> Result<Environment, OcrError> {
    // ort allows one environment per process. Cache only success so Retry can load a repaired DLL.
    static ENV: Mutex<Option<Environment>> = Mutex::new(None);
    let mut cached = ENV
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(env) = &*cached {
        return Ok(env.clone());
    }
    #[cfg(windows)]
    let builder = {
        let path = std::env::var_os("ORT_DYLIB_PATH")
            .filter(|path| !path.is_empty())
            .unwrap_or_else(|| "onnxruntime.dll".into());
        ort::init_from(path).map_err(|error| {
            OcrError::at(
                OcrStage::ModelLoad,
                format_args!("ONNX Runtime 1.31+: {error}"),
            )
        })?
    };
    #[cfg(not(windows))]
    let builder = ort::init();
    let env = builder
        .build()
        .map_err(|error| OcrError::at(OcrStage::ModelLoad, error))?;
    *cached = Some(env.clone());
    Ok(env)
}

/// 初始化 CPU ONNX 运行库，只缓存成功结果，失败后可以修复运行库并重试。
///
/// 此入口不加载模型、不创建模型会话（session），也不创建识别工作线程（worker）。
pub fn initialize_runtime() -> Result<(), OcrError> {
    environment().map(|_| ())
}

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
        let session = Session::builder(&environment()?)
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

    /// 运行期间直接把取消通知传给 ORT terminate；终止统一返回 Cancelled。
    pub fn with_first_output_with_control<T>(
        &mut self,
        shape: &[usize],
        data: &[f32],
        control: &OcrControl<'_>,
        consume: impl FnOnce(&[i64], &[f32]) -> Result<T, OcrError>,
    ) -> Result<T, OcrError> {
        control.check_cancelled()?;
        validate_input(shape, data.len())?;
        with_run_options(control, |options| {
            let input = TensorRef::from_array_view((shape, data)).map_err(inference_error)?;
            let outputs = self
                .0
                .run_with_options(ort::inputs![input], options)
                .map_err(inference_error)?;
            let (name, value) = outputs
                .into_iter()
                .next()
                .ok_or_else(|| inference_error("ONNX model returned no outputs"))?;
            let (shape, data) = float_output(name, &value)?;
            consume(shape, data)
        })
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
    fn pre_cancelled_inference_never_starts_runtime() {
        let cancellation = tianruo_core::OcrCancellation::default();
        cancellation.cancel();
        let control = tianruo_core::OcrControl::new(&cancellation, &|_| {});
        let result: Result<(), _> = with_run_options(&control, |_| panic!("已取消仍启动推理"));
        assert_eq!(result, Err(OcrError::Cancelled));
    }

    #[test]
    fn cancellation_terminates_runtime_options_and_next_run_is_clean() {
        let cancellation = tianruo_core::OcrCancellation::default();
        let control = tianruo_core::OcrControl::new(&cancellation, &|_| {});
        let result = with_run_options(&control, |options| {
            cancellation.cancel();
            // 同一次运行已收到终止信号；包装层应将后端失败映射为取消。
            assert!(options.terminate().is_ok());
            Err::<(), _>(inference_error("runtime terminated"))
        });
        assert_eq!(result, Err(OcrError::Cancelled));
        let fresh = tianruo_core::OcrCancellation::default();
        assert_eq!(
            with_run_options(&tianruo_core::OcrControl::new(&fresh, &|_| {}), |_| Ok(7)),
            Ok(7)
        );
    }

    #[test]
    fn installed_detector_is_terminated_during_run_and_can_run_again() {
        let Some(root) = std::env::var_os("TIANRUO_PADDLE_MODELS") else {
            return;
        };
        let path = Path::new(&root).join("PP-OCRv6_small_det_onnx/inference.onnx");
        let mut session = OnnxSession::load(path, 2).unwrap();
        let data = vec![0_f32; 3 * 960 * 960];
        let cancellation = tianruo_core::OcrCancellation::default();
        let control = OcrControl::new(&cancellation, &|_| {});
        let (started, ready) = std::sync::mpsc::channel();
        let cancel = cancellation.clone();
        let thread = std::thread::spawn(move || {
            ready
                .recv_timeout(std::time::Duration::from_secs(2))
                .unwrap();
            // 给真实 ORT 运行留下 10ms，避免只验证运行前的检查点。
            std::thread::sleep(std::time::Duration::from_millis(10));
            let time = std::time::Instant::now();
            cancel.cancel();
            time
        });
        let result = with_run_options(&control, |options| {
            let input =
                TensorRef::from_array_view(([1usize, 3, 960, 960], data.as_slice())).unwrap();
            started.send(()).unwrap();
            let error = match session.0.run_with_options(ort::inputs![input], options) {
                Ok(_) => panic!("真实 ORT 没有收到运行中终止"),
                Err(error) => error,
            };
            assert!(
                error.to_string().to_lowercase().contains("terminate"),
                "{error}"
            );
            eprintln!("真实 ORT 返回终止错误：{error}");
            Err::<(), _>(inference_error(error))
        });
        let cancelled_at = thread.join().unwrap();
        assert_eq!(result, Err(OcrError::Cancelled));
        eprintln!("真实 ORT 取消返回耗时：{:?}", cancelled_at.elapsed());
        let fresh = tianruo_core::OcrCancellation::default();
        let output = session
            .with_first_output_with_control(
                &[1, 3, 32, 32],
                &vec![0.; 3 * 32 * 32],
                &OcrControl::new(&fresh, &|_| {}),
                |shape, _| Ok(shape.to_vec()),
            )
            .unwrap();
        assert_eq!(output, [1, 1, 32, 32]);
    }

    #[cfg(windows)]
    #[test]
    fn retry_after_installing_missing_runtime() {
        use std::{env, fs, process::Command};

        // Other tests can initialize ort first. Run this one in a fresh process.
        if let Some(source) = env::var_os("TIANRUO_TEST_RUNTIME_SOURCE") {
            let Err(OcrError::Stage {
                stage: OcrStage::ModelLoad,
                message,
            }) = environment()
            else {
                panic!("expected a missing runtime error");
            };
            assert!(message.contains("onnxruntime.dll"));
            let mut dll = fs::File::create_new("onnxruntime.dll").unwrap();
            std::io::copy(&mut fs::File::open(source).unwrap(), &mut dll).unwrap();
            drop(dll);
            environment().unwrap();
            return;
        }
        let Some(source) = env::var_os("ORT_DYLIB_PATH").filter(|p| !p.is_empty()) else {
            return; // The CI setup supplies the runtime to install.
        };
        let source = fs::canonicalize(source).unwrap();
        let dir = env::temp_dir().join(format!("tianruo-ort-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let status = Command::new(env::current_exe().unwrap())
            .args(["--exact", "tests::retry_after_installing_missing_runtime"])
            .current_dir(&dir)
            .env("TIANRUO_TEST_RUNTIME_SOURCE", source)
            .env("ORT_DYLIB_PATH", dir.join("onnxruntime.dll"))
            .status()
            .unwrap();
        fs::remove_dir_all(dir).unwrap();
        assert!(status.success());
    }

    #[cfg(windows)]
    #[test]
    fn initialize_runtime_retries_invalid_dll_without_poisoning_model_load() {
        use std::{env, fs, process::Command};

        if let Some(source) = env::var_os("TIANRUO_TEST_INITIALIZE_RUNTIME_SOURCE") {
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
            eprintln!("无效 DLL 初始化明确失败：{error}");

            fs::copy(source, "onnxruntime.dll").unwrap();
            initialize_runtime().unwrap();
            initialize_runtime().unwrap();
            let Err(error) = OnnxSession::load("missing-model.onnx", 2) else {
                panic!("初始化运行库后错误地接受了缺失模型");
            };
            assert!(matches!(
                error,
                OcrError::Stage {
                    stage: OcrStage::ModelLoad,
                    ..
                }
            ));
            assert!(error.to_string().contains("missing-model.onnx"));
            initialize_runtime().unwrap();
            eprintln!("修复 DLL 后同进程重试、重复初始化及模型缺失校验通过");
            return;
        }
        let Some(source) = env::var_os("ORT_DYLIB_PATH").filter(|p| !p.is_empty()) else {
            return; // 与已有 retry 用例相同，由测试环境提供可安装的运行库。
        };
        let source = fs::canonicalize(source).unwrap();
        let dir = env::temp_dir().join(format!("tianruo-ort-init-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let status = Command::new(env::current_exe().unwrap())
            .args([
                "--exact",
                "tests::initialize_runtime_retries_invalid_dll_without_poisoning_model_load",
                "--nocapture",
            ])
            .current_dir(&dir)
            .env("TIANRUO_TEST_INITIALIZE_RUNTIME_SOURCE", source)
            .env("ORT_DYLIB_PATH", dir.join("onnxruntime.dll"))
            .status()
            .unwrap();
        fs::remove_dir_all(dir).unwrap();
        assert!(status.success());
    }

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
