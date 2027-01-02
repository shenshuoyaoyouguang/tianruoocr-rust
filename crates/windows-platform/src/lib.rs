use tianruo_core::{ImageInput, OcrError, Point};

mod geometry;
pub use geometry::logical_size;

mod clock;
pub use clock::{LocalDateTime, local_now};
pub mod credentials;
pub mod http;
pub use http::WinHttpTransport;

/// 当前平台是否提供云翻译的传输与密钥存储（仅 Windows）。
pub const TRANSLATE_SUPPORTED: bool = cfg!(windows);
#[cfg(any(windows, test))]
mod dialog;
#[cfg(windows)]
pub use dialog::{
    pick_directory, pick_image_file, pick_legacy_config_file, pick_xlsx_save_file,
    replace_file_atomically, reveal_in_explorer,
};

/// 当前平台是否支持原生文件、目录选择和资源管理器定位。
pub const FILE_DIALOG_SUPPORTED: bool = cfg!(windows);

/// 选择 PNG/JPEG；非 Windows 平台返回明确的不支持错误。
#[cfg(not(windows))]
pub fn pick_image_file(_owner: Option<isize>) -> Result<Option<std::path::PathBuf>, OcrError> {
    Err(OcrError::Backend("仅 Windows 支持选择图片".into()))
}

/// 选择旧版配置；非 Windows 平台返回明确的不支持错误。
#[cfg(not(windows))]
pub fn pick_legacy_config_file(
    _owner: Option<isize>,
) -> Result<Option<std::path::PathBuf>, OcrError> {
    Err(OcrError::Backend("仅 Windows 支持选择旧版配置".into()))
}

/// 选择模型目录；非 Windows 平台返回明确的不支持错误。
#[cfg(not(windows))]
pub fn pick_directory(_owner: Option<isize>) -> Result<Option<std::path::PathBuf>, OcrError> {
    Err(OcrError::Backend("仅 Windows 支持选择目录".into()))
}

/// 定位资源管理器中的项目；非 Windows 平台返回明确的不支持错误。
#[cfg(not(windows))]
pub fn reveal_in_explorer(_path: &std::path::Path) -> Result<(), OcrError> {
    Err(OcrError::Backend("仅 Windows 支持资源管理器定位".into()))
}

/// 选择 .xlsx 保存路径；非 Windows 平台返回明确的不支持错误。
#[cfg(not(windows))]
pub fn pick_xlsx_save_file(_owner: Option<isize>) -> Result<Option<std::path::PathBuf>, OcrError> {
    Err(OcrError::Backend(
        "仅 Windows 支持选择 Excel 保存路径".into(),
    ))
}

/// 原子替换目标文件；非 Windows 平台使用标准库重命名语义。
#[cfg(not(windows))]
pub fn replace_file_atomically(
    temp: &std::path::Path,
    destination: &std::path::Path,
) -> Result<(), OcrError> {
    std::fs::rename(temp, destination)
        .map_err(|error| OcrError::Backend(format!("替换文件失败：{error}")))
}

#[cfg(windows)]
mod capture;
#[cfg(windows)]
mod selection;
#[cfg(windows)]
mod window;
#[cfg(windows)]
pub use capture::capture_virtual_screen;
#[cfg(windows)]
pub use selection::select_screen_region;
#[cfg(windows)]
pub use window::{
    dpi_awareness_is_per_monitor_v2, hide_active_window, set_per_monitor_v2_dpi_awareness,
    wait_hidden_frame,
};

#[derive(Debug)]
pub struct CapturedDesktop {
    /// Top-left screen coordinate. The image dimensions give the desktop extent.
    pub origin: Point,
    pub image: ImageInput,
}

#[cfg(not(windows))]
pub fn set_per_monitor_v2_dpi_awareness() -> Result<(), OcrError> {
    Err(OcrError::Backend(
        "Per-monitor V2 DPI awareness is supported only on Windows".into(),
    ))
}

#[cfg(not(windows))]
pub fn dpi_awareness_is_per_monitor_v2() -> bool {
    false
}

#[cfg(not(windows))]
pub fn hide_active_window() -> Result<isize, OcrError> {
    Err(OcrError::Backend("Window hiding requires Windows".into()))
}

#[cfg(not(windows))]
pub fn wait_hidden_frame(_hwnd: isize) -> Result<(), OcrError> {
    Err(OcrError::Backend("DwmFlush requires Windows".into()))
}

#[cfg(not(windows))]
pub fn capture_virtual_screen() -> Result<CapturedDesktop, OcrError> {
    Err(OcrError::Backend(
        "Desktop capture is supported only on Windows".into(),
    ))
}

#[cfg(not(windows))]
pub fn select_screen_region(
    _hwnd: isize,
    _cancelled: &std::sync::mpsc::Receiver<()>,
) -> Result<Option<ImageInput>, OcrError> {
    Err(OcrError::Backend(
        "Screen selection requires Windows".into(),
    ))
}

#[cfg(any(windows, test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ScreenBounds {
    origin: Point,
    width: i32,
    height: i32,
}

#[cfg(any(windows, test))]
impl ScreenBounds {
    #[cfg(test)]
    fn local_point(&self, screen: Point) -> Point {
        Point {
            x: screen.x.saturating_sub(self.origin.x).clamp(0, self.width),
            y: screen.y.saturating_sub(self.origin.y).clamp(0, self.height),
        }
    }

    fn buffer_size(self) -> Result<usize, OcrError> {
        if self.width <= 0 || self.height <= 0 {
            return Err(OcrError::InvalidImage("invalid virtual screen dimensions"));
        }
        (self.width as usize)
            .checked_mul(self.height as usize)
            .and_then(|size| size.checked_mul(4))
            .filter(|&size| size <= isize::MAX as usize)
            .ok_or(OcrError::InvalidImage("screen buffer size overflow"))
    }

    // Both endpoints are local, clamped physical coordinates.
    fn read_drag(self, pixels: &[u8], a: Point, b: Point) -> Result<Option<ImageInput>, OcrError> {
        let width = a.x.abs_diff(b.x);
        let height = a.y.abs_diff(b.y);
        if width == 0 || height == 0 {
            return Ok(None);
        }
        let stride = width as usize * 4;
        let mut bytes = reserve_screen_buffer(stride * height as usize)?;
        for y in a.y.min(b.y)..a.y.max(b.y) {
            let start = (y as usize * self.width as usize + a.x.min(b.x) as usize) * 4;
            bytes.extend_from_slice(&pixels[start..start + stride]);
        }
        // BI_RGB leaves the high byte unused. Screen pixels are opaque.
        for pixel in bytes.as_chunks_mut::<4>().0 {
            pixel[3] = 255;
        }
        ImageInput::new(
            width,
            height,
            stride,
            tianruo_core::PixelFormat::Bgra8,
            bytes,
        )
        .map(Some)
    }
}

fn reserve_screen_buffer(size: usize) -> Result<Vec<u8>, OcrError> {
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(size)
        .map_err(|err| OcrError::Backend(format!("Cannot allocate screen buffer: {err}")))?;
    Ok(bytes)
}

/// Copy a rectangle in virtual screen coordinates into tightly packed rows.
pub fn crop_region(
    desktop: &CapturedDesktop,
    origin: Point,
    width: u32,
    height: u32,
) -> Result<ImageInput, OcrError> {
    let image = &desktop.image;
    let x = i64::from(origin.x) - i64::from(desktop.origin.x);
    let y = i64::from(origin.y) - i64::from(desktop.origin.y);
    if width == 0
        || height == 0
        || x < 0
        || y < 0
        || x + i64::from(width) > i64::from(image.width())
        || y + i64::from(height) > i64::from(image.height())
    {
        return Err(OcrError::InvalidImage(
            "empty or out-of-bounds screen region",
        ));
    }

    // The validated source image bounds both the row size and total allocation.
    let pixel_size = image.format().bytes_per_pixel();
    let stride = width as usize * pixel_size;
    let mut bytes = reserve_screen_buffer(stride * height as usize)?;
    for row in y as usize..y as usize + height as usize {
        let start = row * image.stride() + x as usize * pixel_size;
        bytes.extend_from_slice(&image.bytes()[start..start + stride]);
    }
    ImageInput::new(width, height, stride, image.format(), bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tianruo_core::PixelFormat;

    fn desktop() -> CapturedDesktop {
        CapturedDesktop {
            origin: Point { x: -2, y: -1 },
            image: ImageInput::new(3, 2, 16, PixelFormat::Bgra8, (0..32).collect()).unwrap(),
        }
    }

    #[test]
    fn reverse_drag_uses_physical_pixels_across_negative_origin() {
        let desktop = ScreenBounds {
            origin: Point { x: -2, y: -1 },
            width: 3,
            height: 2,
        };
        let pixels: Vec<u8> = (0..desktop.buffer_size().unwrap() as u8).collect();
        let a = desktop.local_point(Point { x: 1, y: 1 });
        let b = desktop.local_point(Point { x: -1, y: -1 });
        assert_eq!(a, Point { x: 3, y: 2 });
        assert_eq!(b, Point { x: 1, y: 0 });
        let crop = desktop.read_drag(&pixels, a, b).unwrap().unwrap();
        assert_eq!(
            crop.bytes(),
            &[
                4, 5, 6, 255, 8, 9, 10, 255, 16, 17, 18, 255, 20, 21, 22, 255
            ]
        );
        assert_eq!(crop.stride(), 8);
        assert!(desktop.read_drag(&pixels, a, a).unwrap().is_none());
        assert_eq!(
            desktop.local_point(Point { x: -20, y: 10 }),
            Point { x: 0, y: 2 }
        );
    }

    #[test]
    fn dib_size_must_fit_a_slice() {
        for (width, height) in [(0, 1), (1, -1), (i32::MAX, i32::MAX)] {
            assert!(
                ScreenBounds {
                    origin: Point::default(),
                    width,
                    height
                }
                .buffer_size()
                .is_err()
            );
        }
    }

    #[test]
    fn crops_across_zero_preserving_bgra_and_skipping_padding() {
        let crop = crop_region(&desktop(), Point { x: -1, y: -1 }, 2, 2).unwrap();
        assert_eq!(crop.format(), PixelFormat::Bgra8);
        assert_eq!(crop.stride(), 8);
        assert_eq!(
            crop.bytes(),
            &[4, 5, 6, 7, 8, 9, 10, 11, 20, 21, 22, 23, 24, 25, 26, 27]
        );
        let corner = crop_region(&desktop(), Point::default(), 1, 1).unwrap();
        assert_eq!(corner.bytes(), &[24, 25, 26, 27]);
    }

    #[test]
    fn rejects_empty_and_outside_regions_without_coordinate_overflow() {
        for (x, y, width, height) in [
            (-2, -1, 0, 1),
            (-2, -1, 1, 0),
            (-3, -1, 1, 1),
            (-2, -2, 1, 1),
            (0, 0, 2, 1),
            (0, 0, 1, 2),
            (i32::MAX, i32::MIN, u32::MAX, 1),
            (-2, -1, 1, u32::MAX),
        ] {
            assert!(matches!(
                crop_region(&desktop(), Point { x, y }, width, height),
                Err(OcrError::InvalidImage(_))
            ));
        }
    }

    #[test]
    fn reports_unrepresentable_buffer_capacity() {
        assert!(matches!(
            reserve_screen_buffer(usize::MAX),
            Err(OcrError::Backend(_))
        ));
    }

    #[cfg(not(windows))]
    #[test]
    fn reports_unsupported_platform() {
        assert!(!dpi_awareness_is_per_monitor_v2());
        assert!(matches!(hide_active_window(), Err(OcrError::Backend(_))));
        assert!(matches!(wait_hidden_frame(0), Err(OcrError::Backend(_))));
        assert!(matches!(
            set_per_monitor_v2_dpi_awareness(),
            Err(OcrError::Backend(_))
        ));
        assert!(matches!(
            capture_virtual_screen(),
            Err(OcrError::Backend(_))
        ));
    }
}

#[cfg(any(windows, test))]
mod selection_state;

#[cfg(windows)]
mod selection_input;
#[cfg(windows)]
mod selection_outline;
