//! 历史记录使用的分钟级时间。Windows 通过 GetLocalTime 读取本地时间，
//! 需要 Win32_System_SystemInformation；其它平台使用系统时钟并按 UTC 换算。

/// 历史记录的日历时间；Windows 为本地时间，其它平台为 UTC。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalDateTime {
    pub year: i32,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
}

/// 返回当前分钟的时间，平台差异见 [`LocalDateTime`]。
pub fn local_now() -> LocalDateTime {
    #[cfg(windows)]
    {
        let time = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        LocalDateTime {
            year: i32::from(time.wYear),
            month: time.wMonth as u8,
            day: time.wDay as u8,
            hour: time.wHour as u8,
            minute: time.wMinute as u8,
        }
    }
    #[cfg(not(windows))]
    {
        use std::time::{SystemTime, UNIX_EPOCH};
        let seconds = match SystemTime::now().duration_since(UNIX_EPOCH) {
            Ok(duration) => duration.as_secs().min(i64::MAX as u64) as i64,
            // 负数必须向过去取整，确保纪元前不足一秒仍属于前一天。
            Err(error) => {
                let duration = error.duration();
                let seconds = duration.as_secs().min(i64::MAX as u64) as i64;
                (-seconds).saturating_sub(i64::from(duration.subsec_nanos() != 0))
            }
        };
        unix_secs_to_datetime(seconds)
    }
}

#[cfg(any(not(windows), test))]
fn unix_secs_to_datetime(seconds: i64) -> LocalDateTime {
    // 公历的 400 年周期算法，无逐年循环；输出年份限制在 i32 可表达区间。
    let days = seconds.div_euclid(86_400);
    let time = seconds.rem_euclid(86_400);
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let mut year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = month_index + if month_index < 10 { 3 } else { -9 };
    year += i64::from(month <= 2);
    LocalDateTime {
        year: year.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
        month: month as u8,
        day: day as u8,
        hour: (time / 3_600) as u8,
        minute: (time % 3_600 / 60) as u8,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utc_conversion_covers_epoch_leap_day_and_year_boundary() {
        for (seconds, expected) in [
            (0, (1970, 1, 1, 0, 0)),
            (-1, (1969, 12, 31, 23, 59)),
            (1_709_164_800, (2024, 2, 29, 0, 0)),
            (1_800_789_240, (2027, 1, 24, 11, 14)),
            (1_798_806_840, (2027, 1, 1, 12, 34)),
            (4_107_542_400, (2100, 3, 1, 0, 0)),
            (951_782_400, (2000, 2, 29, 0, 0)),
        ] {
            let actual = unix_secs_to_datetime(seconds);
            assert_eq!(
                (
                    actual.year,
                    actual.month,
                    actual.day,
                    actual.hour,
                    actual.minute
                ),
                expected
            );
        }
    }

    #[test]
    fn current_time_fields_are_valid() {
        let time = local_now();
        assert!(time.year >= 1970);
        assert!((1..=12).contains(&time.month));
        assert!((1..=31).contains(&time.day));
        assert!(time.hour < 24);
        assert!(time.minute < 60);
    }
}
