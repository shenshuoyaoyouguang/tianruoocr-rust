use super::{CapturedDesktop, ScreenBounds};
use tianruo_core::{OcrError, Point};
use windows::Win32::{
    Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleDC,
        CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GdiFlush, GetDC, HBITMAP, HDC,
        ReleaseDC, SRCCOPY, SelectObject,
    },
    UI::WindowsAndMessaging::{
        GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
        SM_YVIRTUALSCREEN,
    },
};

pub(super) struct CaptureHandles {
    screen: HDC,
    pub(super) memory: HDC,
    bitmap: HBITMAP,
    pixels: *mut std::ffi::c_void,
    size: usize,
}

impl Drop for CaptureHandles {
    fn drop(&mut self) {
        // Delete the private DC first in case the bitmap is still selected.
        unsafe {
            if !self.memory.is_invalid() {
                let _ = DeleteDC(self.memory);
            }
            if !self.bitmap.is_invalid() {
                let _ = DeleteObject(self.bitmap.into());
            }
            if !self.screen.is_invalid() {
                ReleaseDC(None, self.screen);
            }
        }
    }
}

impl CaptureHandles {
    pub(super) fn pixels(&self) -> &[u8] {
        // The flushed, top-down 32-bit DIB lives until Drop and is only a blit source.
        unsafe { std::slice::from_raw_parts(self.pixels.cast(), self.size) }
    }
}

pub fn capture_virtual_screen() -> Result<CapturedDesktop, OcrError> {
    let (bounds, handles) = capture_with_bitmap()?;
    let end = Point {
        x: bounds.width,
        y: bounds.height,
    };
    let image = bounds
        .read_drag(handles.pixels(), Point::default(), end)?
        .ok_or(OcrError::InvalidImage("empty virtual screen"))?;
    Ok(CapturedDesktop {
        origin: bounds.origin,
        image,
    })
}

pub(super) fn virtual_screen_bounds() -> Result<ScreenBounds, OcrError> {
    let bounds = unsafe {
        ScreenBounds {
            origin: Point {
                x: GetSystemMetrics(SM_XVIRTUALSCREEN),
                y: GetSystemMetrics(SM_YVIRTUALSCREEN),
            },
            width: GetSystemMetrics(SM_CXVIRTUALSCREEN),
            height: GetSystemMetrics(SM_CYVIRTUALSCREEN),
        }
    };
    bounds.buffer_size()?;
    Ok(bounds)
}

pub(super) fn capture_region(
    origin: Point,
    width: u32,
    height: u32,
) -> Result<tianruo_core::ImageInput, OcrError> {
    let bounds = ScreenBounds {
        origin,
        width: i32::try_from(width).map_err(|_| OcrError::InvalidImage("区域宽度溢出"))?,
        height: i32::try_from(height).map_err(|_| OcrError::InvalidImage("区域高度溢出"))?,
    };
    let handles = capture_bounds_with_bitmap(bounds)?;
    bounds
        .read_drag(
            handles.pixels(),
            Point::default(),
            Point {
                x: bounds.width,
                y: bounds.height,
            },
        )?
        .ok_or(OcrError::InvalidImage("选区为空"))
}

pub(super) fn capture_with_bitmap() -> Result<(ScreenBounds, CaptureHandles), OcrError> {
    let bounds = virtual_screen_bounds()?;
    Ok((bounds, capture_bounds_with_bitmap(bounds)?))
}

fn capture_bounds_with_bitmap(bounds: ScreenBounds) -> Result<CaptureHandles, OcrError> {
    let size = bounds.buffer_size()?;
    let ScreenBounds {
        origin,
        width,
        height,
    } = bounds;
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height, // Negative DIB height requests top-down rows.
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let handles = unsafe {
        let mut handles = CaptureHandles {
            screen: GetDC(None),
            size,
            memory: HDC::default(),
            bitmap: HBITMAP::default(),
            pixels: std::ptr::null_mut(),
        };
        if handles.screen.is_invalid() {
            return Err(OcrError::Backend("GetDC failed".into()));
        }
        handles.memory = CreateCompatibleDC(Some(handles.screen));
        if handles.memory.is_invalid() {
            return Err(OcrError::Backend("CreateCompatibleDC failed".into()));
        }
        handles.bitmap = CreateDIBSection(
            Some(handles.screen),
            &info,
            DIB_RGB_COLORS,
            &mut handles.pixels,
            None,
            0,
        )
        .map_err(|err| OcrError::Backend(format!("CreateDIBSection failed: {err}")))?;
        if handles.pixels.is_null() {
            return Err(OcrError::Backend("Missing DIB pixels".into()));
        }
        let previous = SelectObject(handles.memory, handles.bitmap.into());
        if previous.is_invalid() {
            return Err(OcrError::Backend("SelectObject failed".into()));
        }
        BitBlt(
            handles.memory,
            0,
            0,
            width,
            height,
            Some(handles.screen),
            origin.x,
            origin.y,
            SRCCOPY | CAPTUREBLT,
        )
        .map_err(|err| OcrError::Backend(format!("BitBlt failed: {err}")))?;
        if !GdiFlush().as_bool() {
            return Err(OcrError::Backend("GdiFlush failed".into()));
        }
        handles
    };
    Ok(handles)
}
