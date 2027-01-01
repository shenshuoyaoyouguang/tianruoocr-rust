//! 框选浮层的尺寸换算与标签避让；不依赖窗口句柄。
#[cfg(any(windows, test))]
use tianruo_core::Point;

/// 将物理像素四舍五入为逻辑像素，零尺寸也至少显示 1。
pub fn logical_size(px_w: u32, px_h: u32, dpi: u32) -> (u32, u32) {
    let dpi = u64::from(dpi.max(1));
    let convert = |px| ((u64::from(px) * 96 + dpi / 2) / dpi).clamp(1, u64::from(u32::MAX)) as u32;
    (convert(px_w), convert(px_h))
}

#[cfg(any(windows, test))]
pub(crate) fn label_placement(
    selection: (Point, Point),
    cursor: Point,
    screen: (i32, i32),
    label: (i32, i32),
) -> Point {
    let place = |value: i32, extent: i32, size: i32, low_edge: i32| {
        let after = value.saturating_add(12);
        let before = value.saturating_sub(size).saturating_sub(12);
        let position = if after.saturating_add(size) > extent || (value <= low_edge && before >= 0)
        {
            before
        } else {
            after
        };
        position.clamp(0, extent.saturating_sub(size).max(0))
    };
    Point {
        x: place(
            cursor.x,
            screen.0,
            label.0,
            selection.0.x.min(selection.1.x),
        ),
        y: place(
            cursor.y,
            screen.1,
            label.1,
            selection.0.y.min(selection.1.y),
        ),
    }
}

#[cfg(any(windows, test))]
pub(crate) fn selection_is_large_enough(a: Point, b: Point) -> bool {
    a.x.abs_diff(b.x) >= 4 && a.y.abs_diff(b.y) >= 4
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

    #[test]
    fn label_flips_at_edges_and_clamps_outside_screen() {
        let selection = (Point { x: 10, y: 10 }, Point { x: 50, y: 50 });
        for (cursor, expected) in [
            (Point { x: 50, y: 50 }, Point { x: 62, y: 62 }),
            (Point { x: 190, y: 50 }, Point { x: 98, y: 62 }),
            (Point { x: 50, y: 190 }, Point { x: 62, y: 154 }),
            (Point { x: -100, y: -100 }, Point { x: 0, y: 0 }),
        ] {
            assert_eq!(
                label_placement(selection, cursor, (200, 200), (80, 24)),
                expected
            );
        }
    }

    #[test]
    fn reverse_drag_keeps_label_outside_selection_when_space_allows() {
        assert_eq!(
            label_placement(
                (Point { x: 100, y: 100 }, Point { x: 180, y: 180 }),
                Point { x: 100, y: 100 },
                (300, 300),
                (80, 24)
            ),
            Point { x: 8, y: 64 }
        );
        assert_eq!(
            label_placement(
                (Point::default(), Point { x: 20, y: 20 }),
                Point::default(),
                (10, 10),
                (80, 24)
            ),
            Point::default()
        );
    }

    #[test]
    fn tiny_selection_cancels_in_both_directions() {
        assert!(!selection_is_large_enough(
            Point::default(),
            Point { x: 3, y: 50 }
        ));
        assert!(!selection_is_large_enough(
            Point { x: 50, y: 3 },
            Point::default()
        ));
        assert!(selection_is_large_enough(
            Point { x: 4, y: 4 },
            Point::default()
        ));
    }
}
