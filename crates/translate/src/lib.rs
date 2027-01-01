//! 云翻译的纯逻辑：分段与分批、百度通用文本翻译协议、内存缓存与翻译工作线程。
//!
//! 本 crate 不包含任何平台 HTTP 实现；调用方通过 [`HttpTransport`] 注入。
//! 网络传输由 `tianruo-windows-platform` 的 WinHTTP 实现提供，测试注入替身。

mod baidu;
mod cache;
mod google;
mod planner;
mod worker;

pub use baidu::{BaiduConfig, BaiduTranslator, ENDPOINT, form_encode, sign};
pub use cache::{CacheKey, TranslateCache};
pub use google::{GOOGLE_ENDPOINT, GoogleTranslator};
pub use planner::{MAX_QUERY_BYTES, Plan, detect_lang, plan, resolve_target};
pub use worker::{
    MAX_RETRIES, RETRY_DELAY, TOTAL_DEADLINE, TranslateCompletion, TranslateJob, TranslateWorker,
    TranslatedLines, WorkerClosed, WorkerPolicy,
};

/// 单次 HTTP 尝试的超时时间（毫秒）；总时限与重试由 [`TranslateWorker`] 控制。
pub const ATTEMPT_TIMEOUT_MS: u32 = 8000;

use std::fmt;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// 与百度 `from`/`to` 对应的四种常用语言。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lang {
    Zh,
    En,
    Ja,
    Ko,
}

impl Lang {
    /// 百度接口使用的语言代码。
    pub fn code(self) -> &'static str {
        match self {
            Self::Zh => "zh",
            Self::En => "en",
            Self::Ja => "ja",
            Self::Ko => "ko",
        }
    }

    /// 界面显示的中文名。
    pub fn label(self) -> &'static str {
        match self {
            Self::Zh => "中文",
            Self::En => "英文",
            Self::Ja => "日文",
            Self::Ko => "韩文",
        }
    }
}

/// 设置项 `translate_target`：`auto` 时中文翻成英文，其他语言翻成中文。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TranslateTarget {
    Auto,
    Zh,
    En,
    Ja,
    Ko,
}

impl TranslateTarget {
    pub const ALL: [Self; 5] = [Self::Auto, Self::Zh, Self::En, Self::Ja, Self::Ko];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Zh => "zh",
            Self::En => "en",
            Self::Ja => "ja",
            Self::Ko => "ko",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "auto" => Some(Self::Auto),
            "zh" => Some(Self::Zh),
            "en" => Some(Self::En),
            "ja" => Some(Self::Ja),
            "ko" => Some(Self::Ko),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "自动",
            Self::Zh => "中文",
            Self::En => "英文",
            Self::Ja => "日文",
            Self::Ko => "韩文",
        }
    }
}

/// 设置项 `translate_provider`。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TranslateProvider {
    Off,
    Google,
    Baidu,
}

impl TranslateProvider {
    pub const ALL: [Self; 3] = [Self::Off, Self::Google, Self::Baidu];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Google => "google",
            Self::Baidu => "baidu",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "off" => Some(Self::Off),
            "google" => Some(Self::Google),
            "baidu" => Some(Self::Baidu),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "关闭",
            Self::Google => "谷歌翻译",
            Self::Baidu => "百度翻译",
        }
    }
}

/// 翻译失败的有限分类；`message` 直接作为界面提示，不含原文、译文与密钥。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TranslateError {
    NotConfigured,
    ConsentRequired,
    UnsupportedPlatform,
    /// 全部文字为空。
    Empty,
    /// 源语言与目标语言相同。
    NothingToTranslate,
    Unauthorized,
    QuotaExceeded,
    RateLimited,
    ContentRejected,
    UnsupportedLanguage,
    TooLong,
    Timeout,
    Network,
    Server,
    Protocol,
    /// 未映射的百度业务码或服务端异常状态。
    Unknown(i32),
    Cancelled,
}

impl TranslateError {
    /// 仅这些分类值得自动重试一次；鉴权、额度与参数错误重试没有意义。
    pub fn retryable(&self) -> bool {
        matches!(
            self,
            Self::Timeout | Self::Network | Self::Server | Self::RateLimited
        )
    }

    /// 面向用户的完整提示，不包含待翻译文本、密钥或业务码。
    pub fn message(&self) -> &'static str {
        match self {
            Self::NotConfigured => "翻译未配置：请在 设置 → 翻译 填写 AppID 与密钥。",
            Self::ConsentRequired => "翻译未启用：请在 设置 → 翻译 确认文字将发送至所选翻译服务。",
            Self::UnsupportedPlatform => "翻译功能仅支持 Windows。",
            Self::Empty => "没有可翻译的文字。",
            Self::NothingToTranslate => "内容已是目标语言，无需翻译。",
            Self::Unauthorized => "翻译服务未授权或配置有误，请在 设置 → 翻译 检查 AppID 与密钥。",
            Self::QuotaExceeded => "翻译服务额度不足，请到百度翻译开放平台检查余额。",
            Self::RateLimited => "翻译服务繁忙，请稍后再试。识别结果已保留。",
            Self::ContentRejected => "翻译服务拒绝了这段内容。",
            Self::UnsupportedLanguage => "当前目标语言不受支持，请在设置中更换。",
            Self::TooLong => "无法翻译：有一段文字超过 6000 字节，请拆分后重试。",
            Self::Timeout => "翻译失败：请求超时。识别结果已保留，可稍后重试。",
            Self::Network => "翻译失败：无法连接翻译服务。识别结果已保留，可稍后重试。",
            Self::Server => "翻译服务暂时不可用，请稍后再试。识别结果已保留。",
            Self::Protocol => "翻译服务返回异常，请重试。",
            Self::Unknown(_) => "翻译服务返回错误，请稍后重试。",
            Self::Cancelled => "翻译已取消。",
        }
    }
}

impl fmt::Display for TranslateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for TranslateError {}

/// 跨线程的一次性取消标记；置位后不可恢复。
#[derive(Clone, Debug, Default)]
pub struct CancelFlag(Arc<AtomicBool>);

impl CancelFlag {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

/// 一次批量翻译请求：`texts` 中的元素会按顺序翻译，结果数量必须一致。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TranslateRequest {
    pub from: Lang,
    pub to: Lang,
    pub texts: Vec<String>,
}

/// 与 `TranslateRequest::texts` 一一对应的译文。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Translated {
    pub texts: Vec<String>,
}

/// 单个翻译后端的批量实现；`BaiduTranslator` 是正式实现，测试可注入替身。
pub trait Translator: Send {
    fn translate(
        &mut self,
        request: &TranslateRequest,
        cancel: &CancelFlag,
    ) -> Result<Translated, TranslateError>;
}

impl<T: Translator + ?Sized> Translator for Box<T> {
    fn translate(
        &mut self,
        request: &TranslateRequest,
        cancel: &CancelFlag,
    ) -> Result<Translated, TranslateError> {
        (**self).translate(request, cancel)
    }
}

/// 传输层返回的原始响应；状态码与正文由协议层解释。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub body: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransportError {
    Timeout,
    Network,
    Cancelled,
    /// 响应超过大小上限或无法读取。
    Protocol,
}

/// 平台 HTTP 传输抽象；实现必须支持 `cancel` 在读取循环中生效。
pub trait HttpTransport: Send + Sync {
    fn post_form(
        &self,
        url: &str,
        form: &[(String, String)],
        timeout_ms: u32,
        cancel: &CancelFlag,
    ) -> Result<HttpResponse, TransportError>;
}
