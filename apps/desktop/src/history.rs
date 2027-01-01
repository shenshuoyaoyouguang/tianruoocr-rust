//! 仅保留本次会话的识别快照；文本由 Arc 共享，指标使用识别结果原值。
//!
//! 抽屉接收最新在前的切片，动作索引与该切片一致。主界面若使用
//! push_back/pop_front 的 VecDeque，应反向收集后显示，并按 len - 1 - i 取回条目。
//! 相对时间先判断不足一分钟，再按本地日历区分今天、昨天与更早日期。
//! INTEGRATION(T04B)：接线时由唯一 record_history 入口读取两种时间；
//! receive 只在成功且非空、非取消、非过期时写入，复制交给 copy_with_toast。

#![allow(dead_code)] // T06B：W3 独立模块阶段尚未接线，接线时移除此临时允许。

use std::{sync::Arc, time::Instant};
use tianruo_core::OcrMetrics;
use tianruo_windows_platform::LocalDateTime;

/// 一条不可变的识别快照；克隆条目共享正文，不复制整串文字。
#[derive(Clone, Debug)]
pub struct HistoryEntry {
    pub text: Arc<str>,
    pub metrics: OcrMetrics,
    pub at: Instant,
    pub local: LocalDateTime,
}

/// 抽屉动作；Load/Copy 的索引严格对应传入切片，0 为最新条目。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryAction {
    Load(usize),
    Copy(usize),
    Clear,
    AdjustLimit,
}

/// 不足 60 秒（含时钟回拨）显示“刚刚”；今天 HH:MM，昨天“昨天 HH:MM”，
/// 更早固定显示 MM-DD，跨年也不附加年份。日期判断使用本地日历，不以 24 小时代替。
pub fn format_relative(now: Instant, now_local: LocalDateTime, entry: &HistoryEntry) -> String {
    if now.saturating_duration_since(entry.at).as_secs() < 60 {
        return "刚刚".into();
    }
    let date = |local: LocalDateTime| (local.year, local.month, local.day);
    let time = || format!("{:02}:{:02}", entry.local.hour, entry.local.minute);
    if date(now_local) == date(entry.local) {
        time()
    } else if previous_date(now_local) == Some(date(entry.local)) {
        format!("昨天 {}", time())
    } else {
        format!("{:02}-{:02}", entry.local.month, entry.local.day)
    }
}

fn previous_date(local: LocalDateTime) -> Option<(i32, u8, u8)> {
    if local.day > 1 {
        return Some((local.year, local.month, local.day - 1));
    }
    let (year, month) = if local.month == 1 {
        (local.year.checked_sub(1)?, 12)
    } else {
        (local.year, local.month.checked_sub(1)?)
    };
    let day = match month {
        4 | 6 | 9 | 11 => 30,
        2 if year.rem_euclid(4) == 0
            && (year.rem_euclid(100) != 0 || year.rem_euclid(400) == 0) =>
        {
            29
        }
        2 => 28,
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        _ => return None,
    };
    Some((year, month, day))
}

/// 毫秒按最接近的百分之一秒四舍五入，固定两位小数与 s 后缀；纯整数避免大值丢精度。
pub fn format_duration(ms: u64) -> String {
    let hundredths = ms / 10 + u64::from(ms % 10 >= 5);
    format!("{}.{:02} s", hundredths / 100, hundredths % 100)
}

/// 折叠换行和连续空白，最多保留 max_chars 个 Unicode 字符，超出追加“…”；
/// 中文按字符计数，不截断 UTF-8 字节。显示层再按实际宽度限制为两行。
pub fn summarize(text: &str, max_chars: usize) -> String {
    let mut chars = text
        .split_whitespace()
        .flat_map(|word| std::iter::once(' ').chain(word.chars()))
        .skip(1);
    let mut summary: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        summary.truncate(summary.trim_end().len());
        summary.push('…');
    }
    summary
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn local(year: i32, month: u8, day: u8) -> LocalDateTime {
        LocalDateTime {
            year,
            month,
            day,
            hour: 9,
            minute: 5,
        }
    }

    fn entry(at: Instant, local: LocalDateTime) -> HistoryEntry {
        HistoryEntry {
            text: Arc::from("中文识别"),
            metrics: OcrMetrics {
                chars: 4,
                total_ms: 720,
                ..OcrMetrics::default()
            },
            at,
            local,
        }
    }

    #[test]
    fn relative_time_uses_minute_boundary_and_handles_clock_rollback() {
        let at = Instant::now();
        let local = local(2027, 1, 2);
        let snapshot = entry(at, local);
        for seconds in [0, 59] {
            assert_eq!(
                format_relative(at + Duration::from_secs(seconds), local, &snapshot),
                "刚刚"
            );
        }
        for seconds in [60, 300] {
            assert_eq!(
                format_relative(at + Duration::from_secs(seconds), local, &snapshot),
                "09:05"
            );
        }
        assert_eq!(
            format_relative(at, local, &entry(at + Duration::from_secs(10), local)),
            "刚刚"
        );
    }

    #[test]
    fn relative_time_uses_calendar_yesterday_across_month_year_and_leap_days() {
        let at = Instant::now();
        let now = at + Duration::from_secs(300);
        for (today, yesterday) in [
            (local(2027, 1, 2), local(2027, 1, 1)),
            (local(2027, 2, 1), local(2027, 1, 31)),
            (local(2027, 1, 1), local(2026, 12, 31)),
            (local(2024, 3, 1), local(2024, 2, 29)),
            (local(2000, 3, 1), local(2000, 2, 29)),
            (local(2100, 3, 1), local(2100, 2, 28)),
        ] {
            assert_eq!(
                format_relative(now, today, &entry(at, yesterday)),
                "昨天 09:05"
            );
        }
        assert_eq!(
            format_relative(now, local(2027, 1, 2), &entry(at, local(2026, 12, 31))),
            "12-31"
        );
        assert_eq!(
            format_relative(now, local(2027, 3, 1), &entry(at, local(2027, 2, 27))),
            "02-27"
        );
    }

    #[test]
    fn duration_has_fixed_precision_and_rounds_without_overflow() {
        for (ms, expected) in [
            (0, "0.00 s"),
            (720, "0.72 s"),
            (999, "1.00 s"),
            (1000, "1.00 s"),
            (1234, "1.23 s"),
            (1235, "1.24 s"),
            (2000, "2.00 s"),
            (u64::MAX, "18446744073709551.62 s"),
        ] {
            assert_eq!(format_duration(ms), expected);
        }
    }

    #[test]
    fn summary_counts_unicode_characters_and_collapses_whitespace() {
        for (text, limit, expected) in [
            ("短中文", 4, "短中文"),
            ("中文识别测试", 4, "中文识别…"),
            ("  第一行\r\n第二行\t ABC  ", 20, "第一行 第二行 ABC"),
            ("a b", 2, "a…"),
            ("文字", 0, "…"),
            (" \n", 0, ""),
        ] {
            assert_eq!(summarize(text, limit), expected);
        }
    }

    #[test]
    fn cloning_entry_shares_text_and_preserves_metrics_and_timestamps() {
        let original = entry(Instant::now(), local(2027, 1, 1));
        let cloned = original.clone();
        assert!(Arc::ptr_eq(&original.text, &cloned.text));
        assert_eq!(Arc::strong_count(&original.text), 2);
        assert_eq!(original.metrics, cloned.metrics);
        assert_eq!(original.at, cloned.at);
        assert_eq!(original.local, cloned.local);
    }
}
