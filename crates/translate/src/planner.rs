//! 文本分段、语言方向与分批：纯函数，不访问网络。
//!
//! 输入编辑区文本后按行切段，空行保留占位但不发送；多个段用换行连接成一次请求，
//! 单批请求体不超过 [`MAX_QUERY_BYTES`]。任一段单独超过上限时整次失败。

use crate::{Lang, TranslateError, TranslateTarget};

/// 百度通用文本翻译单次请求的 `q` 上限（UTF-8 字节）。
pub const MAX_QUERY_BYTES: usize = 6000;

/// 一次翻译的完整计划：与编辑区行号一一对应的段，以及按请求上限切好的批次。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub from: Lang,
    pub to: Lang,
    /// 与编辑区每一行对应；空白行为 `None`，其余为去除首尾空白后的发送文本。
    pub lines: Vec<Option<String>>,
    /// 每批包含的行下标，按行号递增；空行不参与。
    pub batches: Vec<Vec<usize>>,
    /// 需要翻译的行下标，按行号递增。
    pub segments: Vec<usize>,
}

/// 判断文本的主要语言：假名优先判日文，谚文判韩文，汉字占比达到三成判中文，其余英文。
pub fn detect_lang(text: &str) -> Lang {
    let mut cjk = 0usize;
    let mut kana = 0usize;
    let mut hangul = 0usize;
    let mut latin = 0usize;
    for ch in text.chars() {
        let cp = ch as u32;
        if (0x3040..=0x30FF).contains(&cp) {
            kana += 1;
        } else if (0xAC00..=0xD7AF).contains(&cp) || (0x1100..=0x11FF).contains(&cp) {
            hangul += 1;
        } else if (0x4E00..=0x9FFF).contains(&cp) || (0x3400..=0x4DBF).contains(&cp) {
            cjk += 1;
        } else if ch.is_ascii_alphabetic() {
            latin += 1;
        }
    }
    if hangul > 0 && hangul >= kana && hangul >= cjk {
        Lang::Ko
    } else if kana > 0 {
        Lang::Ja
    } else if cjk > 0 && cjk * 10 >= (cjk + latin) * 3 {
        Lang::Zh
    } else {
        Lang::En
    }
}

/// `auto` 规则：源为中文翻成英文，其余翻成中文；显式目标直接采用。
pub fn resolve_target(target: TranslateTarget, from: Lang) -> Lang {
    match target {
        TranslateTarget::Auto if from == Lang::Zh => Lang::En,
        TranslateTarget::Auto => Lang::Zh,
        TranslateTarget::Zh => Lang::Zh,
        TranslateTarget::En => Lang::En,
        TranslateTarget::Ja => Lang::Ja,
        TranslateTarget::Ko => Lang::Ko,
    }
}

/// 为编辑区文本生成翻译计划。
///
/// 错误：没有可翻译文字返回 [`TranslateError::Empty`]；已是目标语言返回
/// [`TranslateError::NothingToTranslate`]；单段超过 [`MAX_QUERY_BYTES`] 返回
/// [`TranslateError::TooLong`]。
pub fn plan(text: &str, target: TranslateTarget) -> Result<Plan, TranslateError> {
    let lines: Vec<Option<String>> = text
        .split('\n')
        .map(|line| {
            let trimmed = line.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        })
        .collect();
    let joined = lines
        .iter()
        .flatten()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join("\n");
    if joined.is_empty() {
        return Err(TranslateError::Empty);
    }
    let from = detect_lang(&joined);
    let to = resolve_target(target, from);
    if to == from {
        return Err(TranslateError::NothingToTranslate);
    }
    let mut segments = Vec::new();
    let mut batches: Vec<Vec<usize>> = Vec::new();
    let mut current: Vec<usize> = Vec::new();
    let mut bytes = 0usize;
    for (index, line) in lines.iter().enumerate() {
        let Some(line) = line else { continue };
        if line.len() > MAX_QUERY_BYTES {
            return Err(TranslateError::TooLong);
        }
        if !current.is_empty() && bytes + 1 + line.len() > MAX_QUERY_BYTES {
            batches.push(std::mem::take(&mut current));
            bytes = 0;
        }
        bytes += if current.is_empty() {
            line.len()
        } else {
            line.len() + 1
        };
        current.push(index);
        segments.push(index);
    }
    if !current.is_empty() {
        batches.push(current);
    }
    Ok(Plan {
        from,
        to,
        lines,
        batches,
        segments,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blank_lines_keep_placeholders_and_are_not_sent() {
        let plan = plan("中文第一行\n\n  \n第二行", TranslateTarget::Auto).unwrap();
        assert_eq!(plan.from, Lang::Zh);
        assert_eq!(plan.to, Lang::En);
        assert_eq!(
            plan.lines,
            vec![Some("中文第一行".into()), None, None, Some("第二行".into())]
        );
        assert_eq!(plan.batches, vec![vec![0, 3]]);
        assert_eq!(plan.segments, vec![0, 3]);
    }

    #[test]
    fn empty_text_and_same_language_are_distinguished() {
        assert_eq!(plan("", TranslateTarget::Auto), Err(TranslateError::Empty));
        assert_eq!(
            plan(" \n\t\n", TranslateTarget::En),
            Err(TranslateError::Empty)
        );
        assert_eq!(
            plan("中文内容", TranslateTarget::Zh),
            Err(TranslateError::NothingToTranslate)
        );
        assert_eq!(
            plan("hello world", TranslateTarget::En),
            Err(TranslateError::NothingToTranslate)
        );
    }

    #[test]
    fn auto_target_flips_between_chinese_and_other_languages() {
        for (text, from, to) in [
            ("中文内容", Lang::Zh, Lang::En),
            ("hello", Lang::En, Lang::Zh),
            ("こんにちは世界", Lang::Ja, Lang::Zh),
            ("안녕하세요", Lang::Ko, Lang::Zh),
        ] {
            let plan = plan(text, TranslateTarget::Auto).unwrap();
            assert_eq!((plan.from, plan.to), (from, to), "{text}");
        }
    }

    #[test]
    fn language_detection_uses_ratio_and_script_rules() {
        assert_eq!(detect_lang("实机验收 2026"), Lang::Zh);
        assert_eq!(detect_lang("天若 OCR 测试样例 2026"), Lang::Zh);
        assert_eq!(detect_lang("The quick brown fox"), Lang::En);
        assert_eq!(detect_lang("これはテストです"), Lang::Ja);
        assert_eq!(detect_lang("漢字とかな"), Lang::Ja);
        assert_eq!(detect_lang("한국어 테스트"), Lang::Ko);
        assert_eq!(detect_lang("123 456"), Lang::En);
    }

    #[test]
    fn long_line_is_rejected_before_batching() {
        let text = "汉".repeat(2001);
        assert!(text.len() > MAX_QUERY_BYTES);
        assert_eq!(
            plan(&text, TranslateTarget::En),
            Err(TranslateError::TooLong)
        );
        let exact = "汉".repeat(2000);
        assert_eq!(exact.len(), MAX_QUERY_BYTES);
        let plan = plan(&exact, TranslateTarget::En).unwrap();
        assert_eq!(plan.batches, vec![vec![0]]);
    }

    #[test]
    fn batches_split_on_byte_budget_without_losing_alignment() {
        let line = "汉".repeat(1000); // 3000 字节
        let text = format!("{line}\n{line}\n{line}");
        let plan = plan(&text, TranslateTarget::En).unwrap();
        // 两行 6001 字节超过上限，必须各占一批。
        assert_eq!(plan.batches, vec![vec![0], vec![1], vec![2]]);
        assert_eq!(plan.segments, vec![0, 1, 2]);
    }

    #[test]
    fn many_short_lines_are_grouped_up_to_the_limit() {
        let unit = "a".repeat(20);
        let lines = vec![unit.as_str(); 300].join("\n");
        let plan = plan(&lines, TranslateTarget::Zh).unwrap();
        assert_eq!(plan.segments.len(), 300);
        let total: usize = plan.batches.iter().map(Vec::len).sum();
        assert_eq!(total, 300);
        for batch in &plan.batches {
            let bytes: usize = batch
                .iter()
                .map(|index| plan.lines[*index].as_ref().unwrap().len())
                .sum::<usize>()
                + batch.len().saturating_sub(1);
            assert!(bytes <= MAX_QUERY_BYTES, "{bytes}");
        }
        assert!(plan.batches.len() > 1);
        assert!(plan.batches.iter().flatten().copied().eq(0..300));
    }

    #[test]
    fn explicit_target_overrides_auto() {
        let planned = plan("中文内容", TranslateTarget::Ko).unwrap();
        assert_eq!((planned.from, planned.to), (Lang::Zh, Lang::Ko));
        assert_eq!(
            plan("中文内容", TranslateTarget::Zh).unwrap_err(),
            TranslateError::NothingToTranslate
        );
    }
}
