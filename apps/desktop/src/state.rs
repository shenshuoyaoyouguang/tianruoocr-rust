//! OCR 生命周期的纯逻辑，依据 UI_DESIGN §5.1、§5.2、§5.4 与 §7.4。
//!
//! 类型关系：EngineFailure → EnginePhase；完成结果 → CompletionView → OutcomeKind；
//! EnginePhase + FeedbackInput → FeedbackModel → PillModel / AlertModel。
//! Layer 独立管理互斥模态；历史开关由调用方维护，不属于 Layer。
//!
//! 转换规则：Loading → Ready/Failed；Ready/Failed → Reloading；
//! Reloading → Loading/Ready/Failed；相同阶段幂等，失败原因可在 Failed 内更新。
//! 非法转换返回 false 且不修改原状态，避免迟到的加载结果直接覆盖 Ready。
//! 就绪工作线程停止使用 worker_stopped 专用事件；通用加载转换仍拒绝 Ready → Failed。
//!
//! T04B 集成：调用方持有引擎、generation、进度、最近完成、警告与编辑文本；先按
//! generation 丢弃过期完成，再用 CompletionView 分类。仅 Success 替换文本并写历史。
//! 发起新请求时清除最近完成；取消时清除 pending/进度，并保持 Ready 与已有文本。
//! derive 每帧接收这些快照；它不启动线程、不修改文本、不判断 generation、不计时。
//! “查看详情”由渲染层持有展开布尔值，不属于 AlertAction。

use std::{
    fmt::Display,
    path::{Path, PathBuf},
};
use tianruo_core::{OcrError, OcrResult, OcrStage};

// T04B 尚未接线；仅对各个交付 API 标注未消费，禁止模块级关闭检查。
/// 模型文件缺失标题（UI_DESIGN §5.4、preview E）。
#[allow(dead_code, reason = "T04B 反馈渲染使用集中模型缺失文案")]
pub const MODEL_MISSING_TITLE: &str = "模型文件缺失，无法开始识别";
/// 模型文件缺失的下一步说明。
pub const MODEL_MISSING_BODY: &str = "请检查模型目录，或确认下列文件存在且可访问：";
/// 识别失败标题。
pub const FAILURE_TITLE: &str = "识别失败";
/// 识别失败的数据安全与下一步说明。
pub const FAILURE_BODY: &str = "识别引擎返回错误，已有文本未受影响。可重试或更换图片。";
/// 空结果标题。
pub const EMPTY_TITLE: &str = "未识别到文字";
/// 空结果的操作建议。
pub const EMPTY_BODY: &str = "选区中可能没有清晰文字，或文字过小。请调整选区后重试。";
/// 需要原样保留的 DPI 警告，调用方可放入 warnings。
#[allow(dead_code, reason = "T04B 从截图能力检查处收集此警告")]
pub const DPI_WARNING: &str = "当前进程未处于 Per-Monitor V2 DPI 模式，截图已禁用";
/// 空结果、失败与取消后，已有文字的保留说明。
pub const RETAINED_TEXT: &str = "已有文本已保留。";
/// 识别中编辑区遮罩文案。
pub const RECOGNIZING_BODY: &str = "正在识别新图片，请稍候…";
/// 读图中编辑区遮罩文案。
pub const READING_BODY: &str = "正在读取图片，请稍候…";
/// 错误详情折叠入口；由 T04B 管理展开状态。
#[allow(
    dead_code,
    reason = "T04B 详情折叠入口使用；冻结 AlertAction 不新增变体"
)]
pub const DETAILS_LABEL: &str = "查看详情";
/// 图片解码失败标题（UI_DESIGN §5.4）。
pub const READ_FAILURE_TITLE: &str = "无法读取图片";

/// 引擎不可用原因；缺失文件顺序与调用方提供的必需文件顺序一致。
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(dead_code, reason = "T04B 加载引擎与错误反馈接线")]
pub enum EngineFailure {
    /// 模型根目录与缺失文件，推荐顺序为 det、rec、rec yml、可选方向模型。
    ModelMissing {
        root: PathBuf,
        missing: Vec<PathBuf>,
    },
    /// ONNX Runtime 等运行库不可用。
    Runtime { detail: String },
    /// 配置或模型加载失败；保留原始错误。
    LoadFailed { detail: String },
    /// 已就绪的识别工作线程停止；与初始化失败分开保留原始详情。
    WorkerStopped { detail: String },
}

#[allow(
    dead_code,
    reason = "T04B 替换 main.rs 的 check_model_files 与加载错误处理"
)]
impl EngineFailure {
    /// 检查必需文件；相对文件以 root 为基准检查，返回值仍保留原始文件形式。
    /// 存在性由调用方注入，生产环境可传 Path::is_file，不在纯模块中访问磁盘。
    pub fn check_files(
        root: &Path,
        required: &[PathBuf],
        mut exists: impl FnMut(&Path) -> bool,
    ) -> Result<(), Self> {
        let missing = required
            .iter()
            .filter(|path| {
                let resolved = root.join(path);
                !exists(&resolved)
            })
            .cloned()
            .collect::<Vec<_>>();
        if missing.is_empty() {
            Ok(())
        } else {
            Err(Self::ModelMissing {
                root: root.to_path_buf(),
                missing,
            })
        }
    }

    /// 将配置、模型或工作线程初始化的 Result 转为加载错误，不猜测错误文本含义。
    pub fn from_load_result<T, E: Display>(result: Result<T, E>) -> Result<T, Self> {
        result.map_err(|error| Self::LoadFailed {
            detail: error.to_string(),
        })
    }

    /// 运行库加载处明确调用，避免按错误文本猜测 Runtime 与 LoadFailed。
    pub fn runtime(detail: impl Display) -> Self {
        Self::Runtime {
            detail: detail.to_string(),
        }
    }

    /// 生成引擎错误提示；加载错误保留 §7.4 初始化失败关键串，线程停止保留详情与旧文本说明。
    pub fn alert(&self) -> AlertModel {
        let (title, body, paths, reveal) = match self {
            Self::ModelMissing { root, missing } => (
                MODEL_MISSING_TITLE,
                format!(
                    "初始化失败：模型文件缺失。{MODEL_MISSING_BODY}\n模型目录：{}",
                    root.display()
                ),
                missing
                    .iter()
                    .map(|path| path.display().to_string())
                    .collect(),
                true,
            ),
            Self::Runtime { detail } => (
                "识别运行库不可用",
                format!("初始化失败：{detail}"),
                Vec::new(),
                false,
            ),
            Self::LoadFailed { detail } => (
                "模型加载失败",
                format!("初始化失败：{detail}"),
                Vec::new(),
                true,
            ),
            Self::WorkerStopped { detail } => (
                "识别线程已停止",
                format!("{detail}\n{RETAINED_TEXT}"),
                Vec::new(),
                false,
            ),
        };
        let mut actions = vec![AlertAction::RetryLoad];
        if reveal {
            actions.push(AlertAction::RevealModelDir);
        }
        AlertModel {
            severity: AlertSeverity::Danger,
            title: Some(title.into()),
            body,
            mono_paths: paths,
            actions,
            dismissible: false,
        }
    }
}

/// 引擎生命周期；不携带 worker 或线程接收器。
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(dead_code, reason = "T04B 用于替换旧 EngineState 的界面阶段")]
pub enum EnginePhase {
    Loading,
    Reloading,
    Ready,
    Failed(EngineFailure),
}

#[allow(dead_code, reason = "T04B 启动、重试和异步加载完成处使用")]
impl EnginePhase {
    /// 判断是否允许目标阶段；相同阶段幂等，Failed 可更新失败详情。
    pub fn can_transition_to(&self, next: &Self) -> bool {
        matches!(
            (self, next),
            (Self::Loading, Self::Loading | Self::Ready | Self::Failed(_))
                | (
                    Self::Reloading,
                    Self::Reloading | Self::Loading | Self::Ready | Self::Failed(_)
                )
                | (Self::Ready, Self::Ready | Self::Reloading)
                | (Self::Failed(_), Self::Failed(_) | Self::Reloading)
        )
    }

    /// 合法时更新并返回 true；非法时返回 false，保留原阶段和错误。
    pub fn transition_to(&mut self, next: Self) -> bool {
        if self.can_transition_to(&next) {
            *self = next;
            true
        } else {
            false
        }
    }

    /// 处理当前就绪工作线程停止的专用事件（CONTRACTS §2.4）。
    /// 仅 Ready 转为 Failed(WorkerStopped)，其它阶段拒绝并保留原值；调用方须检查返回值。
    /// 不通过通用加载转换，也不扩大调用方对线程异常退出的探测能力。
    pub fn worker_stopped(&mut self, detail: impl Display) -> bool {
        if matches!(self, Self::Ready) {
            *self = Self::Failed(EngineFailure::WorkerStopped {
                detail: detail.to_string(),
            });
            true
        } else {
            false
        }
    }
}

/// 一次当前请求的完成分类；过期 generation 必须由调用方先过滤。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code, reason = "T04B receive 中判断文本替换与历史写入")]
pub enum OutcomeKind {
    Success,
    Empty,
    Failure,
    Cancelled,
}

#[allow(dead_code, reason = "T04B 接收 OCR 完成与编辑文本保留决策")]
impl OutcomeKind {
    /// 分类真实 OCR 完成；仅空白的块视为空结果，取消不视为失败。
    pub fn from_completion(result: Result<&OcrResult, &OcrError>) -> Self {
        match result {
            Ok(result)
                if result
                    .blocks
                    .iter()
                    .any(|block| !block.text.trim().is_empty()) =>
            {
                Self::Success
            }
            Ok(_) => Self::Empty,
            Err(error) if error.is_cancelled() => Self::Cancelled,
            Err(_) => Self::Failure,
        }
    }

    /// 仅成功可替换已有文本；空结果、失败、取消都保留。
    pub fn retains_existing_text(self) -> bool {
        self != Self::Success
    }
}

/// 完成快照，保留错误阶段与原始详情，供反馈区展示；不拥有 OCR 结果。
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(dead_code, reason = "T04B 保存最近完成问题，避免丢失 OcrStage")]
pub struct CompletionView {
    /// 当前完成分类。
    pub kind: OutcomeKind,
    /// 仅有阶段标注的失败携带阶段，取消始终无阶段。
    pub stage: Option<OcrStage>,
    /// 原始错误的 Display 文本，取消无错误详情。
    pub detail: Option<String>,
    /// 失败来源；区分读图失败与识别失败，避免误导用户。
    pub source: CompletionSource,
}

/// 最近完成来自 OCR 还是图片解码；不依赖图片加载线程。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code, reason = "T04B 区分 poll_image 与 receive 的错误入口")]
pub enum CompletionSource {
    Recognition,
    ImageRead,
}

#[allow(dead_code, reason = "T04B 从 receive 派生最近完成及其提示")]
impl CompletionView {
    /// 在调用方已确认 generation 当前有效后分类；不访问 worker。
    pub fn from_completion(result: Result<&OcrResult, &OcrError>) -> Self {
        let kind = OutcomeKind::from_completion(result);
        let (stage, detail) = match result {
            Err(error) if kind == OutcomeKind::Failure => (
                match error {
                    OcrError::Stage { stage, .. } => Some(*stage),
                    _ => None,
                },
                Some(error.to_string()),
            ),
            _ => (None, None),
        };
        Self {
            kind,
            stage,
            detail,
            source: CompletionSource::Recognition,
        }
    }

    /// 将读图错误转为独立标题的失败；保留原始错误，不虚构 OCR 阶段。
    pub fn from_read_error(error: impl Display) -> Self {
        Self {
            kind: OutcomeKind::Failure,
            stage: None,
            detail: Some(error.to_string()),
            source: CompletionSource::ImageRead,
        }
    }

    /// 空结果为 Warning，失败为 Danger；成功和取消不产生 Alert。
    pub fn alert(&self, has_text: bool) -> Option<AlertModel> {
        let (severity, title, mut body) = match self.kind {
            OutcomeKind::Empty => (
                AlertSeverity::Warning,
                EMPTY_TITLE,
                format!("{EMPTY_TITLE}。{EMPTY_BODY}"),
            ),
            OutcomeKind::Failure if self.source == CompletionSource::ImageRead => (
                AlertSeverity::Danger,
                READ_FAILURE_TITLE,
                format!(
                    "无法读取图片：{}。可重试或更换图片。",
                    self.detail.as_deref().unwrap_or("未知原因")
                ),
            ),
            OutcomeKind::Failure => (
                AlertSeverity::Danger,
                FAILURE_TITLE,
                FAILURE_BODY.to_owned(),
            ),
            OutcomeKind::Success | OutcomeKind::Cancelled => return None,
        };
        if has_text {
            body.push_str(RETAINED_TEXT);
        }
        if let Some(detail) = &self.detail
            && self.source == CompletionSource::Recognition
        {
            body.push('\n');
            body.push_str(detail);
        }
        Some(AlertModel {
            severity,
            title: Some(title.into()),
            body,
            mono_paths: Vec::new(),
            actions: vec![AlertAction::RetryRequest],
            dismissible: true,
        })
    }
}

/// 互斥次级模态；历史使用外部 show_history，不改变此类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[allow(dead_code, reason = "T03B/T07B 模态互斥接线")]
pub enum Layer {
    #[default]
    None,
    Settings,
    Import,
}

#[allow(dead_code, reason = "T03B/T07B 打开设置、导入与关闭模态时使用")]
impl Layer {
    /// 打开指定模态并替换已有模态；重复打开幂等，None 表示关闭。
    pub fn open(&mut self, layer: Self) {
        *self = layer;
    }
    /// Esc、取消或确认关闭模态；不改变外部历史开关。
    pub fn close(&mut self) {
        *self = Self::None;
    }
}

/// 状态胶囊的语义外观，由渲染层映射到 widgets。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code, reason = "T04B 状态胶囊呈现")]
pub enum PillStatus {
    Ready,
    Busy,
    Loading,
    Error,
    Neutral,
}
/// Alert 的语义外观；Success 保留给操作成功反馈。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code, reason = "T04B 提示横幅呈现；Success 为冻结契约保留")]
pub enum AlertSeverity {
    Success,
    Warning,
    Danger,
    Info,
}
/// 反馈操作；详情展开由渲染层独立控制。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code, reason = "T04B 操作接线；Dismiss 为关闭入口保留")]
pub enum AlertAction {
    RetryLoad,
    RevealModelDir,
    RetryRequest,
    RetryTranslate,
    Dismiss,
}
#[allow(dead_code, reason = "T04B 将操作语义映射成按钮文案")]
impl AlertAction {
    /// 集中按钮文案，保持已有无障碍查询可用。
    pub fn label(self) -> &'static str {
        match self {
            Self::RetryLoad => "重试加载模型",
            Self::RevealModelDir => "检查模型目录",
            Self::RetryRequest => "重试",
            Self::RetryTranslate => "重试翻译",
            Self::Dismiss => "关闭",
        }
    }
}

/// 不含绘制状态的提示横幅。
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(dead_code, reason = "T04B 反馈区消费冻结横幅字段")]
pub struct AlertModel {
    /// 横幅语义颜色。
    pub severity: AlertSeverity,
    /// 可选的独立标题。
    pub title: Option<String>,
    /// 保留兼容关键串的正文。
    pub body: String,
    /// 按原顺序显示的等宽文件列表。
    pub mono_paths: Vec<String>,
    /// 有序操作，最多两个。
    pub actions: Vec<AlertAction>,
    /// 是否显示关闭入口。
    pub dismissible: bool,
}
/// 不含绘制状态的状态胶囊；detail 可进入窄屏 Tooltip。
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(dead_code, reason = "T04B/T03B 头部状态胶囊消费")]
pub struct PillModel {
    /// 胶囊语义外观。
    pub status: PillStatus,
    /// 窄屏也必须显示的状态词。
    pub label: String,
    /// 模型、线程与文本保留提示，可移入 Tooltip。
    pub detail: Option<String>,
}
/// 完整反馈快照，进度以 0–100 百分数表示，None 表示不确定进度或无进度。
#[derive(Debug, Clone, PartialEq)]
#[allow(dead_code, reason = "T04B 反馈区与 T03B 编辑区忙碌态消费")]
pub struct FeedbackModel {
    /// 当前最高优先状态。
    pub pill: PillModel,
    /// 当前问题在先，外部警告在后。
    pub alerts: Vec<AlertModel>,
    /// 引擎加载、读图或识别中。
    pub busy: bool,
    /// 当前有效识别可取消；由后端能力明确决定。
    pub can_cancel: bool,
    /// 有效识别进度，百分数范围 0–100。
    pub progress_percent: Option<f32>,
}

/// 调用方维护的数据快照；不接管计时、generation 或编辑内容。
#[derive(Debug, Clone, PartialEq)]
#[allow(dead_code, reason = "T04B 每帧组装反馈输入")]
pub struct FeedbackInput<'a> {
    /// 当前引擎阶段。
    pub phase: &'a EnginePhase,
    /// 是否有当前 generation 的待完成识别。
    pub recognizing: bool,
    /// 当前图片是否正在解码。
    pub reading_image: bool,
    /// 后端是否明确支持取消识别。
    pub cancellation_supported: bool,
    /// 最近一次有效完成；新任务开始时由调用方清除。
    pub last_completion: Option<&'a CompletionView>,
    /// 原样保留、按输入顺序追加的警告（如 DPI、热键冲突）。
    pub warnings: &'a [String],
    /// 模型系列，如 PP-OCRv6。
    pub model_name: &'a str,
    /// 可见档位，如“均衡 small”。
    pub model_tier: &'a str,
    /// 0 为自动线程数。
    pub threads: usize,
    /// 截图能力，不限制拖图识别。
    pub capture_available: bool,
    /// 编辑区是否已有文字，仅控制保留提示。
    pub has_text: bool,
    /// 外部当前请求的进度；不接受 NaN 或无穷值。
    pub progress_percent: Option<f32>,
}

#[allow(dead_code, reason = "T04B 反馈区和 T03B 忙碌遮罩使用")]
impl FeedbackModel {
    /// 按 §5.1 派生：模型失败 > 加载 > 读图 > 识别 > 就绪。
    /// 取消按钮仅在有效识别中且后端支持时出现；读图不可借用 OCR 取消能力。
    /// 忙碌/模型不可用时隐藏旧完成提示；警告始终原序追加。
    /// 旧文本保留说明放入 detail/Alert，实际文本由调用方保留。
    pub fn derive(input: &FeedbackInput<'_>) -> Self {
        let mut alerts = Vec::new();
        let mut recognizing = false;
        let (status, label, busy, overlay) = match input.phase {
            EnginePhase::Failed(failure) => {
                alerts.push(failure.alert());
                let label = if matches!(failure, EngineFailure::WorkerStopped { .. }) {
                    "识别不可用"
                } else {
                    "模型未加载"
                };
                (PillStatus::Error, label, false, None)
            }
            EnginePhase::Loading | EnginePhase::Reloading => {
                (PillStatus::Loading, "模型加载中…", true, None)
            }
            EnginePhase::Ready if input.reading_image => {
                (PillStatus::Busy, "正在读取图片…", true, Some(READING_BODY))
            }
            EnginePhase::Ready if input.recognizing => {
                recognizing = true;
                (PillStatus::Busy, "正在识别…", true, Some(RECOGNIZING_BODY))
            }
            EnginePhase::Ready => {
                if let Some(alert) = input
                    .last_completion
                    .and_then(|view| view.alert(input.has_text))
                {
                    alerts.push(alert);
                }
                if input.capture_available {
                    (PillStatus::Ready, "就绪", false, None)
                } else {
                    (PillStatus::Neutral, "截图不可用", false, None)
                }
            }
        };
        alerts.extend(input.warnings.iter().map(|warning| AlertModel {
            severity: AlertSeverity::Warning,
            title: None,
            body: warning.clone(),
            mono_paths: Vec::new(),
            actions: Vec::new(),
            dismissible: true,
        }));
        let threads = if input.threads == 0 {
            "自动线程".into()
        } else {
            format!("{} 线程", input.threads)
        };
        let mut detail = format!(
            "{} {} · 本地 CPU · {threads}",
            input.model_name, input.model_tier
        );
        if let Some(overlay) = overlay {
            detail.push('\n');
            detail.push_str(overlay);
        }
        let retains_text = busy
            || matches!(input.phase, EnginePhase::Failed(_))
            || input
                .last_completion
                .is_some_and(|view| view.kind.retains_existing_text());
        if input.has_text && retains_text {
            detail.push('\n');
            detail.push_str(RETAINED_TEXT);
        }
        Self {
            pill: PillModel {
                status,
                label: label.into(),
                detail: Some(detail),
            },
            alerts,
            busy,
            can_cancel: recognizing && input.cancellation_supported,
            progress_percent: if recognizing {
                input
                    .progress_percent
                    .filter(|value| value.is_finite())
                    .map(|value| value.clamp(0.0, 100.0))
            } else {
                None
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tianruo_core::{Generation, Point, TextBlock};

    fn failed() -> EnginePhase {
        EnginePhase::Failed(EngineFailure::LoadFailed {
            detail: "错误详情".into(),
        })
    }

    fn result(texts: &[&str]) -> OcrResult {
        OcrResult {
            generation: Generation(1),
            metrics: tianruo_core::OcrMetrics::default(),
            blocks: texts
                .iter()
                .map(|text| TextBlock {
                    text: (*text).into(),
                    points: [Point::default(); 4],
                    confidence: 0.9,
                })
                .collect(),
        }
    }

    fn input(phase: &EnginePhase) -> FeedbackInput<'_> {
        FeedbackInput {
            phase,
            recognizing: false,
            reading_image: false,
            cancellation_supported: true,
            last_completion: None,
            warnings: &[],
            model_name: "PP-OCRv6",
            model_tier: "均衡 small",
            threads: 2,
            capture_available: true,
            has_text: false,
            progress_percent: None,
        }
    }

    #[test]
    fn engine_transition_matrix_rejects_direct_replacement_and_keeps_original() {
        let phases = [
            EnginePhase::Loading,
            EnginePhase::Reloading,
            EnginePhase::Ready,
            failed(),
        ];
        // 行列顺序均为 Loading、Reloading、Ready、Failed；明确列出业务允许矩阵。
        let expected = [
            [true, false, true, true],
            [true, true, true, true],
            [false, true, true, false],
            [false, true, false, true],
        ];
        for (from_index, from) in phases.iter().enumerate() {
            for (to_index, to) in phases.iter().enumerate() {
                let allowed = expected[from_index][to_index];
                assert_eq!(from.can_transition_to(to), allowed, "{from:?} → {to:?}");
                let mut current = from.clone();
                assert_eq!(current.transition_to(to.clone()), allowed);
                assert_eq!(&current, if allowed { to } else { from });
            }
        }
    }

    #[test]
    fn engine_load_retry_lifecycle_and_failed_detail_refresh() {
        let mut phase = EnginePhase::Loading;
        for next in [
            EnginePhase::Ready,
            EnginePhase::Reloading,
            EnginePhase::Ready,
            EnginePhase::Reloading,
            failed(),
            EnginePhase::Reloading,
            EnginePhase::Loading,
            failed(),
        ] {
            assert!(phase.transition_to(next.clone()));
            assert_eq!(phase, next);
        }
        let changed = EnginePhase::Failed(EngineFailure::runtime("DLL 不可用"));
        assert!(phase.transition_to(changed.clone()));
        assert_eq!(phase, changed);
    }

    #[test]
    fn worker_stopped_moves_ready_to_failed_without_relaxing_generic_transitions() {
        let mut phase = EnginePhase::Ready;
        let stopped = EnginePhase::Failed(EngineFailure::WorkerStopped {
            detail: "OCR 结果通道已断开（7）".into(),
        });
        assert!(!phase.can_transition_to(&stopped));
        assert!(!phase.transition_to(stopped.clone()));
        assert_eq!(phase, EnginePhase::Ready);

        assert!(phase.worker_stopped(format_args!("OCR 结果通道已断开（{}）", 7)));
        assert_eq!(phase, stopped);
    }

    #[test]
    fn worker_stopped_rejects_loading_reloading_and_every_existing_failure() {
        let phases = [
            EnginePhase::Loading,
            EnginePhase::Reloading,
            EnginePhase::Failed(EngineFailure::ModelMissing {
                root: "models".into(),
                missing: vec!["det/inference.onnx".into()],
            }),
            EnginePhase::Failed(EngineFailure::runtime("运行库错误详情")),
            failed(),
            EnginePhase::Failed(EngineFailure::WorkerStopped {
                detail: "先前停止详情".into(),
            }),
        ];
        for original in phases {
            let mut phase = original.clone();
            assert!(!phase.worker_stopped("迟到的线程停止事件"));
            assert_eq!(phase, original);
        }
    }

    #[test]
    fn worker_stopped_alert_preserves_detail_and_text_with_only_retry_load() {
        let failure = EngineFailure::WorkerStopped {
            detail: "OCR 结果通道已断开".into(),
        };
        let alert = failure.alert();
        assert_eq!(alert.severity, AlertSeverity::Danger);
        assert_eq!(alert.title.as_deref(), Some("识别线程已停止"));
        assert!(alert.body.contains("OCR 结果通道已断开"));
        assert!(alert.body.contains("已有文本已保留。"));
        for misleading in ["初始化失败", "模型文件缺失", "模型目录"] {
            assert!(!alert.body.contains(misleading));
        }
        assert!(alert.mono_paths.is_empty());
        assert_eq!(alert.actions, [AlertAction::RetryLoad]);
        assert!(!alert.dismissible);
    }

    #[test]
    fn worker_stopped_feedback_reports_recognition_unavailable_without_busy_controls() {
        let phase = EnginePhase::Failed(EngineFailure::WorkerStopped {
            detail: "OCR 结果通道已断开".into(),
        });
        let mut snapshot = input(&phase);
        snapshot.recognizing = true;
        snapshot.reading_image = true;
        snapshot.has_text = true;
        snapshot.progress_percent = Some(42.0);

        let feedback = FeedbackModel::derive(&snapshot);
        assert_eq!(feedback.pill.status, PillStatus::Error);
        assert_eq!(feedback.pill.label, "识别不可用");
        assert!(
            feedback
                .pill
                .detail
                .as_deref()
                .unwrap()
                .contains("已有文本已保留。")
        );
        assert_eq!(
            feedback.alerts,
            [AlertModel {
                severity: AlertSeverity::Danger,
                title: Some("识别线程已停止".into()),
                body: "OCR 结果通道已断开\n已有文本已保留。".into(),
                mono_paths: Vec::new(),
                actions: vec![AlertAction::RetryLoad],
                dismissible: false,
            }]
        );
        assert!(!feedback.busy);
        assert!(!feedback.can_cancel);
        assert_eq!(feedback.progress_percent, None);
    }

    #[test]
    fn model_missing_retains_root_file_order_and_resolves_relative_checks() {
        let root = Path::new("models");
        let required: Vec<PathBuf> = [
            "det/inference.onnx",
            "rec/inference.onnx",
            "rec/inference.yml",
            "orientation.onnx",
        ]
        .into_iter()
        .map(PathBuf::from)
        .collect();
        let mut visited = Vec::new();
        let error = EngineFailure::check_files(root, &required, |path| {
            visited.push(path.to_path_buf());
            path == root.join(&required[0]) || path == root.join(&required[2])
        })
        .unwrap_err();
        assert_eq!(
            visited,
            required
                .iter()
                .map(|path| root.join(path))
                .collect::<Vec<_>>()
        );
        assert_eq!(
            error,
            EngineFailure::ModelMissing {
                root: root.into(),
                missing: vec![required[1].clone(), required[3].clone()]
            }
        );
        let alert = error.alert();
        assert_eq!(
            alert.mono_paths,
            [
                required[1].display().to_string(),
                required[3].display().to_string()
            ]
        );
        assert_eq!(alert.severity, AlertSeverity::Danger);
        assert!(!alert.dismissible);
        assert_eq!(alert.title.as_deref(), Some("模型文件缺失，无法开始识别"));
        assert!(alert.body.contains("初始化失败：模型文件缺失"));
        assert!(alert.body.contains(MODEL_MISSING_BODY));
        assert!(alert.body.contains("models"));
        assert_eq!(
            alert.actions,
            [AlertAction::RetryLoad, AlertAction::RevealModelDir]
        );
    }

    #[test]
    fn model_files_all_present_empty_list_and_absolute_paths() {
        assert_eq!(
            EngineFailure::check_files(Path::new("models"), &[], |_| panic!("空列表不可检查文件")),
            Ok(())
        );
        let absolute = std::env::current_dir().unwrap().join("det.onnx");
        assert!(absolute.is_absolute());
        assert_eq!(
            EngineFailure::check_files(
                Path::new("models"),
                std::slice::from_ref(&absolute),
                |path| path == absolute
            ),
            Ok(())
        );
    }

    #[test]
    fn loading_error_constructors_keep_original_text_and_success_value() {
        assert_eq!(EngineFailure::from_load_result::<_, &str>(Ok(42)), Ok(42));
        let error = EngineFailure::from_load_result::<(), _>(Err("TIANRUO_OCR_MODEL 不是有效文本"))
            .unwrap_err();
        assert!(matches!(error, EngineFailure::LoadFailed { .. }));
        assert!(
            error
                .alert()
                .body
                .contains("初始化失败：TIANRUO_OCR_MODEL 不是有效文本")
        );
        assert_eq!(
            error.alert().actions,
            [AlertAction::RetryLoad, AlertAction::RevealModelDir]
        );
        let runtime = EngineFailure::runtime("onnxruntime.dll API 不兼容");
        assert!(matches!(runtime, EngineFailure::Runtime { .. }));
        assert!(runtime.alert().body.contains("onnxruntime.dll API 不兼容"));
        assert!(runtime.alert().mono_paths.is_empty());
        assert_eq!(runtime.alert().actions, [AlertAction::RetryLoad]);
    }

    #[test]
    fn layers_are_mutually_exclusive_and_idempotent() {
        assert_eq!(Layer::default(), Layer::None);
        let states = [Layer::None, Layer::Settings, Layer::Import];
        for from in states {
            for to in states {
                let mut layer = from;
                layer.open(to);
                assert_eq!(layer, to);
                layer.open(to);
                assert_eq!(layer, to);
                layer.close();
                assert_eq!(layer, Layer::None);
            }
        }
    }

    #[test]
    fn completion_success_multiple_blocks_empty_whitespace_and_cancelled() {
        for texts in [&["第一行", "第二行"][..], &["", "有效文字"][..]] {
            let completed = result(texts);
            let view = CompletionView::from_completion(Ok(&completed));
            assert_eq!(view.kind, OutcomeKind::Success);
            assert!(!view.kind.retains_existing_text());
            assert_eq!(view.alert(true), None);
            assert_eq!((view.stage, view.detail), (None, None));
        }
        for texts in [&[][..], &[""][..], &[" \t", "\n　"][..]] {
            let completed = result(texts);
            let view = CompletionView::from_completion(Ok(&completed));
            assert_eq!(view.kind, OutcomeKind::Empty);
            assert!(view.kind.retains_existing_text());
        }
        let cancelled = CompletionView::from_completion(Err(&OcrError::Cancelled));
        assert_eq!(
            cancelled,
            CompletionView {
                kind: OutcomeKind::Cancelled,
                stage: None,
                detail: None,
                source: CompletionSource::Recognition,
            }
        );
        assert!(cancelled.kind.retains_existing_text());
        assert_eq!(cancelled.alert(true), None);
    }

    #[test]
    fn failure_preserves_each_stage_and_original_error() {
        for stage in [
            OcrStage::ModelLoad,
            OcrStage::Inference,
            OcrStage::Detection,
            OcrStage::Recognition,
            OcrStage::Worker,
        ] {
            let error = OcrError::at(stage, "识别失败：算子异常");
            let view = CompletionView::from_completion(Err(&error));
            assert_eq!(view.kind, OutcomeKind::Failure);
            assert_eq!(view.stage, Some(stage));
            assert_eq!(view.detail.as_deref(), Some(error.to_string().as_str()));
            assert!(view.kind.retains_existing_text());
            let alert = view.alert(true).unwrap();
            assert_eq!(alert.severity, AlertSeverity::Danger);
            assert_eq!(alert.title.as_deref(), Some("识别失败"));
            assert!(alert.body.contains(FAILURE_BODY));
            assert!(alert.body.contains("识别失败：算子异常"));
            assert!(alert.body.contains(RETAINED_TEXT));
            assert_eq!(alert.actions, [AlertAction::RetryRequest]);
        }
    }

    #[test]
    fn untagged_failures_do_not_invent_stage() {
        for error in [
            OcrError::InvalidImage("损坏"),
            OcrError::InvalidOptions("超限"),
            OcrError::Backend("后端错误".into()),
        ] {
            let view = CompletionView::from_completion(Err(&error));
            assert_eq!(view.kind, OutcomeKind::Failure);
            assert_eq!(view.stage, None);
            assert!(view.alert(false).unwrap().body.contains(&error.to_string()));
        }
    }

    #[test]
    fn read_failure_preserves_legacy_body_and_existing_text_without_ocr_stage() {
        let view = CompletionView::from_read_error("不支持的图片格式");
        assert_eq!(view.kind, OutcomeKind::Failure);
        assert_eq!(view.stage, None);
        assert_eq!(view.source, CompletionSource::ImageRead);
        assert!(view.kind.retains_existing_text());
        let alert = view.alert(true).unwrap();
        assert_eq!(alert.title.as_deref(), Some("无法读取图片"));
        assert_eq!(alert.severity, AlertSeverity::Danger);
        assert!(alert.body.contains("无法读取图片：不支持的图片格式"));
        assert!(alert.body.contains(RETAINED_TEXT));
        let ready = EnginePhase::Ready;
        let mut snapshot = input(&ready);
        snapshot.last_completion = Some(&view);
        assert_eq!(
            FeedbackModel::derive(&snapshot).alerts,
            [view.alert(false).unwrap()]
        );
    }

    #[test]
    fn empty_completion_is_warning_and_never_danger() {
        let empty = result(&[]);
        let view = CompletionView::from_completion(Ok(&empty));
        for has_text in [false, true] {
            let alert = view.alert(has_text).unwrap();
            assert_eq!(alert.severity, AlertSeverity::Warning);
            assert_ne!(alert.severity, AlertSeverity::Danger);
            assert_eq!(alert.title.as_deref(), Some("未识别到文字"));
            assert!(alert.body.contains("未识别到文字"));
            assert!(
                alert
                    .body
                    .contains("选区中可能没有清晰文字，或文字过小。请调整选区后重试。")
            );
            assert_eq!(alert.body.contains("已有文本已保留。"), has_text);
            assert!(alert.dismissible);
        }
    }

    #[test]
    fn feedback_six_primary_states_have_expected_pill_alerts_and_activity() {
        let phase = EnginePhase::Ready;
        let loading = EnginePhase::Loading;
        let unavailable = failed();
        let error = OcrError::Backend("原始错误".into());
        let failure = CompletionView::from_completion(Err(&error));
        let empty_result = result(&[]);
        let empty = CompletionView::from_completion(Ok(&empty_result));
        let mut recognizing = input(&phase);
        recognizing.recognizing = true;
        let mut failure_input = input(&phase);
        failure_input.last_completion = Some(&failure);
        let mut empty_input = input(&phase);
        empty_input.last_completion = Some(&empty);
        let cases = [
            (input(&phase), PillStatus::Ready, "就绪", None, false, false),
            (recognizing, PillStatus::Busy, "正在识别…", None, true, true),
            (
                input(&loading),
                PillStatus::Loading,
                "模型加载中…",
                None,
                true,
                false,
            ),
            (
                input(&unavailable),
                PillStatus::Error,
                "模型未加载",
                Some("模型加载失败"),
                false,
                false,
            ),
            (
                failure_input,
                PillStatus::Ready,
                "就绪",
                Some("识别失败"),
                false,
                false,
            ),
            (
                empty_input,
                PillStatus::Ready,
                "就绪",
                Some("未识别到文字"),
                false,
                false,
            ),
        ];
        for (snapshot, status, label, title, busy, can_cancel) in cases {
            let model = FeedbackModel::derive(&snapshot);
            assert_eq!(model.pill.status, status);
            assert_eq!(model.pill.label, label);
            assert_eq!(model.alerts.len(), usize::from(title.is_some()));
            assert_eq!(
                model
                    .alerts
                    .first()
                    .and_then(|alert| alert.title.as_deref()),
                title
            );
            assert_eq!(
                (model.busy, model.can_cancel, model.progress_percent),
                (busy, can_cancel, None)
            );
        }
    }

    #[test]
    fn feedback_priority_matrix_ignores_lower_priority_flags_and_stale_completion() {
        let phases = [
            failed(),
            EnginePhase::Loading,
            EnginePhase::Reloading,
            EnginePhase::Ready,
        ];
        let failure = CompletionView::from_completion(Err(&OcrError::Backend("旧错误".into())));
        for phase in &phases {
            for reading in [false, true] {
                for recognizing in [false, true] {
                    for supported in [false, true] {
                        let mut snapshot = input(phase);
                        snapshot.reading_image = reading;
                        snapshot.recognizing = recognizing;
                        snapshot.cancellation_supported = supported;
                        snapshot.last_completion = Some(&failure);
                        snapshot.progress_percent = Some(35.0);
                        let model = FeedbackModel::derive(&snapshot);
                        let (label, busy, active, alerts) = match phase {
                            EnginePhase::Failed(_) => ("模型未加载", false, false, 1),
                            EnginePhase::Loading | EnginePhase::Reloading => {
                                ("模型加载中…", true, false, 0)
                            }
                            EnginePhase::Ready if reading => ("正在读取图片…", true, false, 0),
                            EnginePhase::Ready if recognizing => ("正在识别…", true, true, 0),
                            _ => ("就绪", false, false, 1),
                        };
                        assert_eq!(model.pill.label, label, "{snapshot:?}");
                        assert_eq!(model.busy, busy);
                        assert_eq!(model.can_cancel, active && supported);
                        assert_eq!(
                            model.progress_percent,
                            if active { Some(35.0) } else { None }
                        );
                        assert_eq!(model.alerts.len(), alerts);
                    }
                }
            }
        }
    }

    #[test]
    fn feedback_warnings_follow_problem_in_stable_order_and_preserve_original_strings() {
        let phase = failed();
        let warnings = [
            DPI_WARNING.to_owned(),
            "热键冲突：Ctrl+Shift+F4 已被占用".into(),
        ];
        let mut snapshot = input(&phase);
        snapshot.warnings = &warnings;
        let model = FeedbackModel::derive(&snapshot);
        assert_eq!(model.alerts.len(), 3);
        assert_eq!(model.alerts[0].severity, AlertSeverity::Danger);
        for (alert, warning) in model.alerts[1..].iter().zip(&warnings) {
            assert_eq!(&alert.body, warning);
            assert_eq!(alert.severity, AlertSeverity::Warning);
            assert!(alert.dismissible);
            assert!(alert.actions.is_empty());
        }
        assert_eq!(
            model.alerts[1].body,
            "当前进程未处于 Per-Monitor V2 DPI 模式，截图已禁用"
        );
    }

    #[test]
    fn cancelled_returns_ready_without_alert_and_retains_old_text_only_when_present() {
        let ready = EnginePhase::Ready;
        let cancelled = CompletionView::from_completion(Err(&OcrError::Cancelled));
        for has_text in [false, true] {
            let mut snapshot = input(&ready);
            snapshot.last_completion = Some(&cancelled);
            snapshot.has_text = has_text;
            snapshot.progress_percent = Some(87.0);
            let model = FeedbackModel::derive(&snapshot);
            assert_eq!(model.pill.label, "就绪");
            assert_eq!(
                (model.busy, model.can_cancel, model.progress_percent),
                (false, false, None)
            );
            assert!(model.alerts.is_empty());
            assert_eq!(model.pill.detail.unwrap().contains(RETAINED_TEXT), has_text);
        }
    }

    #[test]
    fn busy_detail_carries_overlay_model_threads_and_optional_text_retention() {
        let ready = EnginePhase::Ready;
        for reading in [false, true] {
            for has_text in [false, true] {
                let mut snapshot = input(&ready);
                snapshot.reading_image = reading;
                snapshot.recognizing = !reading;
                snapshot.has_text = has_text;
                let model = FeedbackModel::derive(&snapshot);
                let detail = model.pill.detail.unwrap();
                assert!(detail.contains("PP-OCRv6 均衡 small · 本地 CPU · 2 线程"));
                assert!(detail.contains(if reading {
                    READING_BODY
                } else {
                    RECOGNIZING_BODY
                }));
                assert_eq!(detail.contains(RETAINED_TEXT), has_text);
            }
        }
    }

    #[test]
    fn capture_unavailable_keeps_ready_engine_usable_for_recognition() {
        let ready = EnginePhase::Ready;
        let mut snapshot = input(&ready);
        snapshot.capture_available = false;
        snapshot.threads = 0;
        let idle = FeedbackModel::derive(&snapshot);
        assert_eq!(idle.pill.status, PillStatus::Neutral);
        assert_eq!(idle.pill.label, "截图不可用");
        assert!(idle.pill.detail.unwrap().contains("自动线程"));
        assert!(!idle.busy);
        snapshot.recognizing = true;
        let active = FeedbackModel::derive(&snapshot);
        assert_eq!(active.pill.label, "正在识别…");
        assert!(active.can_cancel);
    }

    #[test]
    fn progress_is_clamped_only_for_effective_recognition_and_rejects_non_finite() {
        let ready = EnginePhase::Ready;
        let mut snapshot = input(&ready);
        snapshot.recognizing = true;
        for (value, expected) in [
            (None, None),
            (Some(-4.0), Some(0.0)),
            (Some(25.5), Some(25.5)),
            (Some(150.0), Some(100.0)),
            (Some(f32::NAN), None),
            (Some(f32::INFINITY), None),
            (Some(f32::NEG_INFINITY), None),
        ] {
            snapshot.progress_percent = value;
            assert_eq!(FeedbackModel::derive(&snapshot).progress_percent, expected);
        }
        snapshot.recognizing = false;
        snapshot.progress_percent = Some(70.0);
        assert_eq!(FeedbackModel::derive(&snapshot).progress_percent, None);
    }

    #[test]
    fn action_and_detail_labels_match_design_and_legacy_queries() {
        assert_eq!(AlertAction::RetryLoad.label(), "重试加载模型");
        assert_eq!(AlertAction::RevealModelDir.label(), "检查模型目录");
        assert_eq!(AlertAction::RetryRequest.label(), "重试");
        assert_eq!(AlertAction::Dismiss.label(), "关闭");
        assert_eq!(DETAILS_LABEL, "查看详情");
    }
}
