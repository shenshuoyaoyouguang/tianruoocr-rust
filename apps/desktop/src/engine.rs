use crate::{settings, state::EngineFailure};
use std::{
    env,
    path::{Path, PathBuf},
};
use tianruo_core::{OcrOptions, OcrWorker};
use tianruo_paddle_ocr::{ModelSize, PaddleOcr};

pub(crate) struct Engine {
    pub(crate) size: ModelSize,
    pub(crate) threads: usize,
    pub(crate) options: OcrOptions,
    pub(crate) worker: OcrWorker,
}

pub(crate) fn check_model_files(
    root: &Path,
    size: ModelSize,
    orientation: Option<&Path>,
) -> Result<(), EngineFailure> {
    let detector = PathBuf::from(size.directory_name("det"));
    let recognizer = PathBuf::from(size.directory_name("rec"));
    let mut required = vec![
        detector.join("inference.onnx"),
        recognizer.join("inference.onnx"),
        recognizer.join("inference.yml"),
    ];
    if let Some(path) = orientation {
        // 方向模型来自独立配置，按原工作目录解析，避免重复拼接模型根目录。
        required.push(if path.is_absolute() {
            path.to_owned()
        } else {
            env::current_dir()
                .map_err(|error| EngineFailure::LoadFailed {
                    detail: error.to_string(),
                })?
                .join(path)
        });
    }
    EngineFailure::check_files(root, &required, Path::is_file).map_err(|failure| {
        if let EngineFailure::ModelMissing { root, missing } = failure {
            EngineFailure::ModelMissing {
                missing: missing.into_iter().map(|path| root.join(path)).collect(),
                root,
            }
        } else {
            failure
        }
    })
}

impl Engine {
    pub(crate) fn load(settings: &settings::Settings) -> Result<Self, EngineFailure> {
        let (size, root) = EngineFailure::from_load_result(settings.model())?;
        let orientation = env::var_os("TIANRUO_TEXTLINE_ORIENTATION_MODEL").map(PathBuf::from);
        check_model_files(&root, size, orientation.as_deref())?;
        // 分类来自明确调用阶段，不能从错误文字猜测运行库与模型错误。
        tianruo_paddle_ocr::initialize_runtime().map_err(EngineFailure::runtime)?;
        let backend = EngineFailure::from_load_result(PaddleOcr::load_with_orientation(
            root,
            size,
            settings.cpu_threads,
            orientation.as_deref(),
        ))?;
        Ok(Self {
            size,
            threads: settings.cpu_threads,
            options: backend.options(),
            worker: EngineFailure::from_load_result(OcrWorker::spawn(backend))?,
        })
    }
}
