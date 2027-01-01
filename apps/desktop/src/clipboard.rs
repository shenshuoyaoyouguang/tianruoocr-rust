//! 应用内复制的唯一出口：写入系统剪贴板并返回可判定成败的结果。
//!
//! Windows 通过 arboard 直接写入并取回错误；其他平台没有截图能力，保留 egui
//! 的命令通道作为尽力而为的写入，无法判定失败。测试构建只把文本交给 egui
//! 的命令队列供断言收集，不访问系统剪贴板。

use eframe::egui;

/// 复制失败的有限类别；面向用户的原因不包含被复制的文本。
#[cfg_attr(
    not(windows),
    allow(
        dead_code,
        reason = "非 Windows 平台不判定剪贴板失败，仍保留统一错误类别"
    )
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyError {
    /// 没有可写入的文字；空内容不触碰剪贴板。
    Empty,
    /// 剪贴板正被其他程序占用，底层短重试后仍无法打开。
    Occupied,
    /// 会话不支持、远程桌面或策略限制、内存不足等无法访问剪贴板的情况。
    Unavailable,
}

impl std::fmt::Display for CopyError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Empty => "没有可复制的文字",
            Self::Occupied => "剪贴板被其他程序占用",
            Self::Unavailable => "无法访问剪贴板",
        })
    }
}

/// 写入纯文本。文本为空时直接失败，不调用系统剪贴板。
pub fn write_text(ctx: &egui::Context, text: &str) -> Result<(), CopyError> {
    if text.is_empty() {
        return Err(CopyError::Empty);
    }
    #[cfg(all(windows, not(test)))]
    {
        // 直接写入不需要 egui 的延迟命令，错误也不会被只记日志的通道吞掉。
        let _ = ctx;
        let mut clipboard = arboard::Clipboard::new().map_err(classify)?;
        clipboard.set_text(text).map_err(classify)
    }
    #[cfg(not(all(windows, not(test))))]
    {
        ctx.copy_text(text.to_owned());
        Ok(())
    }
}

/// arboard 在 Windows 打开剪贴板时已做有上限的短重试，占用耗尽后归为 Occupied。
#[cfg(windows)]
fn classify(error: arboard::Error) -> CopyError {
    match error {
        arboard::Error::ClipboardOccupied => CopyError::Occupied,
        _ => CopyError::Unavailable,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_text_is_rejected_without_writing() {
        let ctx = egui::Context::default();
        assert_eq!(write_text(&ctx, ""), Err(CopyError::Empty));
    }

    #[cfg(windows)]
    #[test]
    fn write_errors_map_to_short_user_facing_reasons() {
        assert_eq!(
            classify(arboard::Error::ClipboardOccupied),
            CopyError::Occupied
        );
        assert_eq!(
            classify(arboard::Error::ClipboardNotSupported),
            CopyError::Unavailable
        );
        assert_eq!(
            classify(arboard::Error::Unknown {
                description: "Could not place the specified text to the clipboard".into()
            }),
            CopyError::Unavailable
        );
        assert_eq!(CopyError::Empty.to_string(), "没有可复制的文字");
        assert_eq!(CopyError::Occupied.to_string(), "剪贴板被其他程序占用");
        assert_eq!(CopyError::Unavailable.to_string(), "无法访问剪贴板");
    }
}
