use super::{CapturedDesktop, reserve_screen_buffer};
use tianruo_core::{ImageInput, OcrError, PixelFormat, Point};
use windows::Win32::{
    Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleBitmap,
        CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, HBITMAP, HDC,
        ReleaseDC, SRCCOPY, SelectObject,
    },
    UI::WindowsAndMessaging::{
        GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
        SM_YVIRTUALSCREEN,
    },
};

#[derive(Default)]
pub(super) struct CaptureHandles {
    screen: HDC,
    pub(super) memory: HDC,
    bitmap: HBITMAP,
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

pub fn capture_virtual_screen() -> Result<CapturedDesktop, OcrError> {
    capture_with_bitmap().map(|(desktop, _)| desktop)
}

pub(super) fn capture_with_bitmap() -> Result<(CapturedDesktop, CaptureHandles), OcrError> {
    let (origin, width, height) = unsafe {
        (
            Point {
                x: GetSystemMetrics(SM_XVIRTUALSCREEN),
                y: GetSystemMetrics(SM_YVIRTUALSCREEN),
            },
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    };
    if width <= 0 || height <= 0 {
        return Err(OcrError::InvalidImage("invalid virtual screen dimensions"));
    }
    let stride = (width as usize)
        .checked_mul(4)
        .ok_or(OcrError::InvalidImage("screen row size overflow"))?;
    let size = stride
        .checked_mul(height as usize)
        .ok_or(OcrError::InvalidImage("screen buffer size overflow"))?;
    let mut bytes = reserve_screen_buffer(size)?;
    bytes.resize(size, 0);

    let mut info = BITMAPINFO {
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
    // All handles are owned locally. GetDIBits writes height DWORD-aligned
    // rows of width * 4 bytes into the checked buffer above.
    let handles = unsafe {
        let mut handles = CaptureHandles {
            screen: GetDC(None),
            ..Default::default()
        };
        if handles.screen.is_invalid() {
            return Err(OcrError::Backend("GetDC failed".into()));
        }
        handles.memory = CreateCompatibleDC(Some(handles.screen));
        if handles.memory.is_invalid() {
            return Err(OcrError::Backend("CreateCompatibleDC failed".into()));
        }
        handles.bitmap = CreateCompatibleBitmap(handles.screen, width, height);
        if handles.bitmap.is_invalid() {
            return Err(OcrError::Backend("CreateCompatibleBitmap failed".into()));
        }
        let previous = SelectObject(handles.memory, handles.bitmap.into());
        if previous.is_invalid() {
            return Err(OcrError::Backend("SelectObject failed".into()));
        }
        let copied = BitBlt(
            handles.memory,
            0,
            0,
            width,
            height,
            Some(handles.screen),
            origin.x,
            origin.y,
            SRCCOPY | CAPTUREBLT,
        );
        // GetDIBits requires the bitmap to be deselected.
        if SelectObject(handles.memory, previous).is_invalid() {
            return Err(OcrError::Backend("Restoring GDI bitmap failed".into()));
        }
        copied.map_err(|err| OcrError::Backend(format!("BitBlt failed: {err}")))?;
        let rows = GetDIBits(
            handles.screen,
            handles.bitmap,
            0,
            height as u32,
            Some(bytes.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        );
        if rows != height {
            return Err(OcrError::Backend(format!(
                "GetDIBits read {rows} of {height} rows"
            )));
        }
        if SelectObject(handles.memory, handles.bitmap.into()).is_invalid() {
            return Err(OcrError::Backend("Selecting capture bitmap failed".into()));
        }
        handles
    };
    // BI_RGB leaves the high byte unused. Screen pixels are opaque.
    for pixel in bytes.as_chunks_mut::<4>().0 {
        pixel[3] = 255;
    }
    let image = ImageInput::new(
        width as u32,
        height as u32,
        stride,
        PixelFormat::Bgra8,
        bytes,
    )?;
    Ok((CapturedDesktop { origin, image }, handles))
}
