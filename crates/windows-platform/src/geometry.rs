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

/// 提示条的布局与像素绘制，不接触窗口或修改原始截图。
#[cfg(any(windows, test))]
pub(crate) mod hint {
    use super::Point;
    use crate::ScreenBounds;
    use tianruo_core::OcrError;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) struct HintRect {
        pub left: i32,
        pub top: i32,
        pub right: i32,
        pub bottom: i32,
    }

    impl HintRect {
        fn from_points((a, b): (Point, Point)) -> Self {
            Self {
                left: a.x.min(b.x),
                top: a.y.min(b.y),
                right: a.x.max(b.x),
                bottom: a.y.max(b.y),
            }
        }

        fn contains(self, x: i32, y: i32) -> bool {
            x >= self.left && x < self.right && y >= self.top && y < self.bottom
        }

        fn intersects(self, other: Self) -> bool {
            self.left < other.right
                && self.right > other.left
                && self.top < other.bottom
                && self.bottom > other.top
        }
    }

    /// 先试顶部中/左/右、底部中/左/右，再检查选区外四个完整空带；无空位仍显示顶部提示。
    pub(crate) fn placement(
        screen: HintRect,
        selection: Option<(Point, Point)>,
        size: (i32, i32),
        margin: i32,
    ) -> HintRect {
        let width = size.0.clamp(1, (screen.right - screen.left).max(1));
        let height = size.1.clamp(1, (screen.bottom - screen.top).max(1));
        let center = screen.left + (screen.right - screen.left - width) / 2;
        let left = (screen.left + margin).clamp(screen.left, screen.right - width);
        let right = (screen.right - margin - width).clamp(screen.left, screen.right - width);
        let top = (screen.top + margin).clamp(screen.top, screen.bottom - height);
        let bottom = (screen.bottom - margin - height).clamp(screen.top, screen.bottom - height);
        let make = |x, y| HintRect {
            left: x,
            top: y,
            right: x + width,
            bottom: y + height,
        };
        let preferred = make(center, top);
        let Some(selected) = selection.map(HintRect::from_points) else {
            return preferred;
        };
        for candidate in [
            preferred,
            make(left, top),
            make(right, top),
            make(center, bottom),
            make(left, bottom),
            make(right, bottom),
        ] {
            if !candidate.intersects(selected) {
                return candidate;
            }
        }
        // 首选边距不是硬约束：侧边恰好够宽时允许贴边，不能误判没有空间。
        for band in [
            HintRect {
                right: selected.left.clamp(screen.left, screen.right),
                ..screen
            },
            HintRect {
                left: selected.right.clamp(screen.left, screen.right),
                ..screen
            },
            HintRect {
                bottom: selected.top.clamp(screen.top, screen.bottom),
                ..screen
            },
            HintRect {
                top: selected.bottom.clamp(screen.top, screen.bottom),
                ..screen
            },
        ] {
            if band.right - band.left >= width && band.bottom - band.top >= height {
                return make(
                    center.clamp(band.left, band.right - width),
                    top.clamp(band.top, band.bottom - height),
                );
            }
        }
        preferred
    }

    #[derive(Default)]
    pub(crate) struct HintCache {
        sigma: Option<u32>,
        entries: Vec<(HintRect, Vec<u8>)>,
        output: Vec<u8>,
    }

    fn filled<T: Clone>(length: usize, value: T) -> Result<Vec<T>, OcrError> {
        let mut result = Vec::new();
        result
            .try_reserve_exact(length)
            .map_err(|error| OcrError::Backend(format!("无法分配提示背景：{error}")))?;
        result.resize(length, value);
        Ok(result)
    }

    fn sample(source: &[u8], screen: ScreenBounds, x: i32, y: i32) -> &[u8] {
        let x = (x - screen.origin.x).clamp(0, screen.width - 1) as usize;
        let y = (y - screen.origin.y).clamp(0, screen.height - 1) as usize;
        let index = (y * screen.width as usize + x) * 4;
        &source[index..index + 4]
    }

    /// 可分离高斯模糊，sigma 为物理像素，采样半径为 3σ；屏外采样钳制到原截图边缘。
    fn gaussian_blur(
        source: &[u8],
        screen: ScreenBounds,
        rect: HintRect,
        sigma: u32,
    ) -> Result<Vec<u8>, OcrError> {
        let radius = sigma.saturating_mul(3) as i32;
        let mut kernel: Vec<f32> = (-radius..=radius)
            .map(|offset| {
                if sigma == 0 {
                    1.0
                } else {
                    (-(offset as f32).powi(2) / (2.0 * (sigma as f32).powi(2))).exp()
                }
            })
            .collect();
        let total: f32 = kernel.iter().sum();
        for weight in &mut kernel {
            *weight /= total;
        }
        let width = (rect.right - rect.left) as usize;
        let height = (rect.bottom - rect.top) as usize;
        let mut horizontal = filled(width * (height + radius as usize * 2), [0.0f32; 3])?;
        for row in 0..height + radius as usize * 2 {
            for x in 0..width {
                let pixel = &mut horizontal[row * width + x];
                for (index, weight) in kernel.iter().enumerate() {
                    let input = sample(
                        source,
                        screen,
                        rect.left + x as i32 + index as i32 - radius,
                        rect.top + row as i32 - radius,
                    );
                    for channel in 0..3 {
                        pixel[channel] += f32::from(input[channel]) * weight;
                    }
                }
            }
        }
        let mut blurred = filled(width * height * 4, 255u8)?;
        for y in 0..height {
            for x in 0..width {
                for channel in 0..3 {
                    let value: f32 = kernel
                        .iter()
                        .enumerate()
                        .map(|(offset, weight)| {
                            horizontal[(y + offset) * width + x][channel] * weight
                        })
                        .sum();
                    blurred[(y * width + x) * 4 + channel] = value.round().clamp(0.0, 255.0) as u8;
                }
            }
        }
        Ok(blurred)
    }

    fn blend(front: u8, back: u8, alpha: u32) -> u8 {
        ((u32::from(front) * alpha + u32::from(back) * (255 - alpha) + 127) / 255) as u8
    }

    fn coverage(x: usize, y: usize, width: usize, height: usize) -> u32 {
        let radius = width.min(height) as f32 / 2.0;
        let mut inside = 0;
        for dy in [0.25, 0.75] {
            for dx in [0.25, 0.75] {
                let px = x as f32 + dx;
                let py = y as f32 + dy;
                let cx = px.clamp(radius, width as f32 - radius);
                let cy = py.clamp(radius, height as f32 - radius);
                inside += u32::from((px - cx).powi(2) + (py - cy).powi(2) <= radius * radius);
            }
        }
        inside * 255 / 4
    }

    impl HintCache {
        /// 一次框选复用，最多缓存8个原图模糊区域；DPI改变清空。只读原图，每帧重新合成选区遮罩。
        pub(crate) fn render(
            &mut self,
            source: &[u8],
            screen: ScreenBounds,
            rect: HintRect,
            selection: Option<(Point, Point)>,
            sigma: u32,
        ) -> Result<&[u8], OcrError> {
            if source.len() < screen.buffer_size()?
                || rect.right <= rect.left
                || rect.bottom <= rect.top
            {
                return Err(OcrError::InvalidImage("invalid hint background bounds"));
            }
            if self.sigma != Some(sigma) {
                self.entries.clear();
                self.sigma = Some(sigma);
            }
            let index = if let Some(index) = self.entries.iter().position(|entry| entry.0 == rect) {
                index
            } else {
                let blurred = gaussian_blur(source, screen, rect, sigma)?;
                if self.entries.len() == 8 {
                    self.entries.remove(0);
                }
                self.entries.push((rect, blurred));
                self.entries.len() - 1
            };
            let blurred = &self.entries[index].1;
            if self.output.capacity() < blurred.len() {
                self.output
                    .try_reserve_exact(blurred.len() - self.output.len())
                    .map_err(|error| OcrError::Backend(format!("无法分配提示合成：{error}")))?;
            }
            self.output.resize(blurred.len(), 255);
            let width = (rect.right - rect.left) as usize;
            let height = (rect.bottom - rect.top) as usize;
            let selected = selection.map(HintRect::from_points);
            for y in 0..height {
                for x in 0..width {
                    let sx = rect.left + x as i32;
                    let sy = rect.top + y as i32;
                    let original = sample(source, screen, sx, sy);
                    let masked = !selected.is_some_and(|r| r.contains(sx, sy));
                    let alpha = coverage(x, y, width, height);
                    let offset = (y * width + x) * 4;
                    for (channel, surface) in [42, 23, 15].into_iter().enumerate() {
                        let underlay = if masked {
                            blend(surface, original[channel], 140)
                        } else {
                            original[channel]
                        };
                        let backdrop = if masked {
                            blend(surface, blurred[offset + channel], 140)
                        } else {
                            blurred[offset + channel]
                        };
                        // .82 对应8位 alpha=209；圆角外完全恢复当帧原图/遮罩。
                        self.output[offset + channel] =
                            blend(blend(surface, backdrop, 209), underlay, alpha);
                    }
                    self.output[offset + 3] = 255;
                }
            }
            Ok(&self.output)
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        const SCREEN: HintRect = HintRect {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };

        #[test]
        fn hint_uses_exact_fit_side_band_before_overlapping_selection() {
            assert_eq!(
                placement(
                    SCREEN,
                    Some((Point { x: 600, y: 0 }, Point { x: 1320, y: 1080 })),
                    (600, 34),
                    16
                ),
                HintRect {
                    left: 0,
                    top: 16,
                    right: 600,
                    bottom: 50
                }
            );
        }

        #[test]
        fn gaussian_blur_spreads_in_both_axes_and_uses_eight_pixel_sigma() {
            let screen = ScreenBounds {
                origin: Point::default(),
                width: 3,
                height: 3,
            };
            let mut impulse = [0, 0, 0, 255].repeat(9);
            impulse[16..20].copy_from_slice(&[255, 255, 255, 255]);
            let blurred = gaussian_blur(
                &impulse,
                screen,
                HintRect {
                    left: 0,
                    top: 0,
                    right: 3,
                    bottom: 3,
                },
                1,
            )
            .unwrap();
            assert_eq!(blurred[16], 41);
            assert_eq!(blurred[4], 25);
            assert_eq!(blurred[0], 15);
            let screen = ScreenBounds {
                origin: Point::default(),
                width: 65,
                height: 1,
            };
            let mut impulse = [0, 0, 0, 255].repeat(65);
            impulse[128..132].copy_from_slice(&[255, 255, 255, 255]);
            let blurred = gaussian_blur(
                &impulse,
                screen,
                HintRect {
                    left: 0,
                    top: 0,
                    right: 65,
                    bottom: 1,
                },
                8,
            )
            .unwrap();
            assert_eq!([blurred[128], blurred[96], blurred[64]], [13, 8, 2]);
        }

        #[test]
        fn cached_hint_restore_and_negative_screen_origin_preserve_source() {
            let screen = ScreenBounds {
                origin: Point { x: -20, y: -10 },
                width: 40,
                height: 20,
            };
            let source = [200, 100, 50, 255].repeat(800);
            let original = source.clone();
            let rect = HintRect {
                left: -20,
                top: -10,
                right: 0,
                bottom: 0,
            };
            let mut cache = HintCache::default();
            let first = cache
                .render(&source, screen, rect, None, 8)
                .unwrap()
                .to_vec();
            let _ = cache
                .render(
                    &source,
                    screen,
                    HintRect {
                        left: 0,
                        top: 0,
                        right: 20,
                        bottom: 10,
                    },
                    None,
                    8,
                )
                .unwrap();
            let restored = cache.render(&source, screen, rect, None, 8).unwrap();
            assert_eq!(restored, first);
            assert_eq!(
                &restored[(5 * 20 + 10) * 4..(5 * 20 + 10) * 4 + 4],
                &[55, 29, 18, 255]
            );
            let scaled = cache.render(&source, screen, rect, None, 12).unwrap();
            assert_eq!(
                &scaled[(5 * 20 + 10) * 4..(5 * 20 + 10) * 4 + 4],
                &[55, 29, 18, 255]
            );
            assert_eq!(source, original);
        }

        #[test]
        fn hint_uses_side_space_and_handles_reverse_negative_origin_and_restore() {
            let selection = (Point { x: 950, y: 0 }, Point { x: 970, y: 1080 });
            let expected = HintRect {
                left: 16,
                top: 16,
                right: 616,
                bottom: 50,
            };
            assert_eq!(placement(SCREEN, Some(selection), (600, 34), 16), expected);
            assert_eq!(
                placement(SCREEN, Some((selection.1, selection.0)), (600, 34), 16),
                expected
            );
            let negative = HintRect {
                left: -1920,
                top: -1080,
                right: 0,
                bottom: 0,
            };
            assert_eq!(
                placement(
                    negative,
                    Some((Point { x: -970, y: -1080 }, Point { x: -950, y: 0 })),
                    (600, 34),
                    16
                ),
                HintRect {
                    left: -1904,
                    top: -1064,
                    right: -1304,
                    bottom: -1030
                }
            );
            assert_eq!(
                placement(SCREEN, None, (600, 34), 16),
                HintRect {
                    left: 660,
                    top: 16,
                    right: 1260,
                    bottom: 50
                }
            );
        }

        #[test]
        fn hint_tries_right_then_bottom_and_keeps_fullscreen_fallback_visible() {
            assert_eq!(
                placement(
                    SCREEN,
                    Some((Point { x: 0, y: 0 }, Point { x: 1300, y: 80 })),
                    (600, 34),
                    16
                ),
                HintRect {
                    left: 1304,
                    top: 16,
                    right: 1904,
                    bottom: 50
                }
            );
            assert_eq!(
                placement(
                    SCREEN,
                    Some((Point::default(), Point { x: 1920, y: 80 })),
                    (600, 34),
                    16
                ),
                HintRect {
                    left: 660,
                    top: 1030,
                    right: 1260,
                    bottom: 1064
                }
            );
            assert_eq!(
                placement(
                    SCREEN,
                    Some((Point::default(), Point { x: 1920, y: 1080 })),
                    (600, 34),
                    16
                ),
                HintRect {
                    left: 660,
                    top: 16,
                    right: 1260,
                    bottom: 50
                }
            );
            assert_eq!(
                placement(
                    HintRect {
                        left: -5,
                        top: -3,
                        right: 5,
                        bottom: 3
                    },
                    None,
                    (600, 34),
                    16
                ),
                HintRect {
                    left: -5,
                    top: -3,
                    right: 5,
                    bottom: 3
                }
            );
        }

        #[test]
        fn hint_composites_82_percent_surface_and_preserves_rounded_corners() {
            let screen = ScreenBounds {
                origin: Point::default(),
                width: 20,
                height: 10,
            };
            let source = [200, 100, 50, 255].repeat(200);
            let original = source.clone();
            let rect = HintRect {
                left: 0,
                top: 0,
                right: 20,
                bottom: 10,
            };
            let mut cache = HintCache::default();
            let inside = cache
                .render(
                    &source,
                    screen,
                    rect,
                    Some((Point::default(), Point { x: 20, y: 10 })),
                    8,
                )
                .unwrap();
            assert_eq!(
                &inside[(5 * 20 + 10) * 4..(5 * 20 + 10) * 4 + 4],
                &[71, 37, 21, 255]
            );
            assert_eq!(&inside[..4], &[200, 100, 50, 255]);
            let outside = cache.render(&source, screen, rect, None, 8).unwrap();
            assert_eq!(
                &outside[(5 * 20 + 10) * 4..(5 * 20 + 10) * 4 + 4],
                &[55, 29, 18, 255]
            );
            assert_eq!(&outside[..4], &[113, 58, 31, 255]);
            assert_eq!(source, original);

            // 同一位置改变DPI模糊半径时不能沿用旧模糊像素。
            let line = ScreenBounds {
                origin: Point::default(),
                width: 65,
                height: 1,
            };
            let mut impulse = [0, 0, 0, 255].repeat(65);
            impulse[128..132].copy_from_slice(&[255, 255, 255, 255]);
            let rect = HintRect {
                left: 0,
                top: 0,
                right: 65,
                bottom: 1,
            };
            let selection = Some((Point::default(), Point { x: 65, y: 1 }));
            assert_eq!(
                &cache.render(&impulse, line, rect, selection, 8).unwrap()[128..132],
                &[37, 21, 15, 255]
            );
            assert_eq!(
                &cache.render(&impulse, line, rect, selection, 1).unwrap()[128..132],
                &[53, 37, 31, 255]
            );
        }
    }
}
