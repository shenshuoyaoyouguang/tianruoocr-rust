//! 将物理尺寸换算为界面逻辑尺寸。
/// 将物理像素四舍五入为逻辑像素，零尺寸也至少显示 1。
pub fn logical_size(px_w: u32, px_h: u32, dpi: u32) -> (u32, u32) {
    let dpi = u64::from(dpi.max(1));
    let convert = |px| ((u64::from(px) * 96 + dpi / 2) / dpi).clamp(1, u64::from(u32::MAX)) as u32;
    (convert(px_w), convert(px_h))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn logical_dimensions_round_and_never_show_zero() {
        assert_eq!(logical_size(570, 138, 144), (380, 92));
        assert_eq!(logical_size(96, 96, 96), (96, 96));
        assert_eq!(logical_size(1, 1, 144), (1, 1));
        assert_eq!(logical_size(0, 0, 0), (1, 1));
        assert_eq!(logical_size(5, 8, 192), (3, 4));
    }
}
