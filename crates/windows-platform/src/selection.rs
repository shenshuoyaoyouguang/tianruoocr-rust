use super::{
    ScreenBounds,
    capture::{CaptureHandles, capture_with_bitmap},
    ensure_escape_available,
};
use std::sync::mpsc::{Receiver, TryRecvError};
use tianruo_core::{ImageInput, OcrError, Point};
use windows::{
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::Gdi::{
            BLACK_BRUSH, BeginPaint, BitBlt, EndPaint, FrameRect, GetStockObject, HBRUSH, HDC,
            InvalidateRect, PAINTSTRUCT, SRCCOPY, WHITE_BRUSH,
        },
        UI::{
            Input::KeyboardAndMouse::{
                GetCapture, GetFocus, MOD_NOREPEAT, RegisterHotKey, ReleaseCapture, SetCapture,
                SetFocus, UnregisterHotKey, VK_ESCAPE,
            },
            WindowsAndMessaging::*,
        },
    },
    core::w,
};

const RELEASING: isize = 1;
const CANCELLED: isize = 2;
const ESCAPE_HOTKEY: i32 = 1;

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        if matches!(message, WM_DESTROY | WM_CANCELMODE | WM_DISPLAYCHANGE)
            || (message == WM_CAPTURECHANGED && GetWindowLongPtrW(hwnd, GWLP_USERDATA) != RELEASING)
        {
            // Sent messages can run inside GetMessageW before an already queued button-up.
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, CANCELLED);
            PostQuitMessage(0);
            return LRESULT(0);
        }
        DefWindowProcW(hwnd, message, wparam, lparam)
    }
}

pub fn select_screen_region(
    parent: isize,
    cancelled: &Receiver<()>,
) -> Result<Option<ImageInput>, OcrError> {
    let (desktop, handles) = capture_with_bitmap()?;
    if !matches!(cancelled.try_recv(), Err(TryRecvError::Empty)) {
        return Ok(None);
    }
    // The popup and its message queue belong to this capture worker only.
    unsafe {
        let instance =
            HINSTANCE(GetWindowLongPtrW(HWND(parent as *mut _), GWLP_HINSTANCE) as *mut _);
        let name = w!("TianruoScreenSelection");
        let mut class = WNDCLASSW::default();
        if GetClassInfoW(Some(instance), name, &mut class).is_err() {
            class = WNDCLASSW {
                hInstance: instance,
                lpszClassName: name,
                hCursor: LoadCursorW(None, IDC_CROSS)
                    .map_err(|err| OcrError::Backend(format!("LoadCursorW failed: {err}")))?,
                lpfnWndProc: Some(window_proc),
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 {
                return Err(OcrError::Backend("RegisterClassW failed".into()));
            }
        }
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            name,
            w!(""),
            WS_POPUP,
            desktop.origin.x,
            desktop.origin.y,
            desktop.width,
            desktop.height,
            None,
            None,
            Some(instance),
            None,
        )
        .map_err(|err| OcrError::Backend(format!("CreateWindowExW failed: {err}")))?;
        // If another app owns Escape, keep focused key and right-click cancellation.
        let registered =
            RegisterHotKey(Some(hwnd), ESCAPE_HOTKEY, MOD_NOREPEAT, VK_ESCAPE.0.into()).is_ok();
        let result = run_selection(hwnd, desktop, &handles, cancelled, registered);
        if registered {
            let _ = UnregisterHotKey(Some(hwnd), ESCAPE_HOTKEY);
        }
        let _ = DestroyWindow(hwnd);
        result
    }
}

fn run_selection(
    hwnd: HWND,
    desktop: ScreenBounds,
    handles: &CaptureHandles,
    cancelled: &Receiver<()>,
    registered: bool,
) -> Result<Option<ImageInput>, OcrError> {
    let mut anchor = None;
    let mut pointer = Point::default();
    let mut msg = MSG::default();
    unsafe {
        if SetTimer(Some(hwnd), 1, 50, None) == 0 {
            return Err(OcrError::Backend("SetTimer failed".into()));
        }
        // Without the global hotkey, require foreground activation before showing the overlay.
        let activated = !registered && SetForegroundWindow(hwnd).as_bool();
        ensure_escape_available(registered, activated && GetForegroundWindow() == hwnd)?;
        let _ = ShowWindow(hwnd, SW_SHOW);
        if registered {
            let _ = SetForegroundWindow(hwnd);
        } else {
            let _ = SetFocus(Some(hwnd));
        }
        if GetForegroundWindow() != hwnd {
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
        let _ = InvalidateRect(Some(hwnd), None, false);
        loop {
            match GetMessageW(&mut msg, None, 0, 0).0 {
                -1 => return Err(OcrError::Backend("GetMessageW failed".into())),
                0 => return Ok(None),
                _ => {}
            }
            if !IsWindow(Some(hwnd)).as_bool()
                || GetWindowLongPtrW(hwnd, GWLP_USERDATA) == CANCELLED
                || (!registered && (GetForegroundWindow() != hwnd || GetFocus() != hwnd))
            {
                return Ok(None);
            }
            if msg.hwnd != hwnd {
                DispatchMessageW(&msg);
                continue;
            }
            match msg.message {
                WM_TIMER => {
                    if !matches!(cancelled.try_recv(), Err(TryRecvError::Empty)) {
                        return Ok(None);
                    }
                }
                WM_HOTKEY if msg.wParam.0 == ESCAPE_HOTKEY as usize => return Ok(None),
                WM_KEYDOWN if msg.wParam.0 == VK_ESCAPE.0 as usize => return Ok(None),
                WM_RBUTTONDOWN => return Ok(None),
                WM_LBUTTONDOWN | WM_MOUSEMOVE | WM_LBUTTONUP => {
                    let previous = pointer;
                    pointer = desktop.local_point(Point {
                        x: msg.pt.x,
                        y: msg.pt.y,
                    });
                    if msg.message == WM_LBUTTONDOWN {
                        SetCapture(hwnd);
                        if GetCapture() != hwnd {
                            return Ok(None);
                        }
                        anchor = Some(pointer);
                    }
                    let Some(start) = anchor else { continue };
                    if msg.message == WM_LBUTTONUP {
                        if GetCapture() != hwnd
                            || !matches!(cancelled.try_recv(), Err(TryRecvError::Empty))
                        {
                            return Ok(None);
                        }
                        // ReleaseCapture synchronously sends WM_CAPTURECHANGED even on success.
                        SetWindowLongPtrW(hwnd, GWLP_USERDATA, RELEASING);
                        if ReleaseCapture().is_err()
                            || GetWindowLongPtrW(hwnd, GWLP_USERDATA) == CANCELLED
                        {
                            return Ok(None);
                        }
                        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                        anchor = None;
                        if let Some(image) = desktop.read_drag(handles.pixels(), start, pointer)? {
                            return Ok(Some(image));
                        }
                    }
                    let dirty = RECT {
                        left: start.x.min(previous.x).min(pointer.x),
                        top: start.y.min(previous.y).min(pointer.y),
                        right: start.x.max(previous.x).max(pointer.x),
                        bottom: start.y.max(previous.y).max(pointer.y),
                    };
                    let _ = InvalidateRect(Some(hwnd), Some(&dirty), false);
                }
                WM_PAINT => paint_selection(hwnd, handles.memory, anchor, pointer)?,
                _ => {
                    DispatchMessageW(&msg);
                }
            }
        }
    }
}

fn paint_selection(
    hwnd: HWND,
    bitmap: HDC,
    anchor: Option<Point>,
    pointer: Point,
) -> Result<(), OcrError> {
    unsafe {
        let mut paint = PAINTSTRUCT::default();
        let dc = BeginPaint(hwnd, &mut paint);
        let rect = paint.rcPaint;
        let copied = BitBlt(
            dc,
            rect.left,
            rect.top,
            rect.right - rect.left,
            rect.bottom - rect.top,
            Some(bitmap),
            rect.left,
            rect.top,
            SRCCOPY,
        );
        if let Some(start) = anchor {
            let mut border = RECT {
                left: start.x.min(pointer.x),
                top: start.y.min(pointer.y),
                right: start.x.max(pointer.x),
                bottom: start.y.max(pointer.y),
            };
            for color in [BLACK_BRUSH, WHITE_BRUSH] {
                if border.left >= border.right || border.top >= border.bottom {
                    break;
                }
                FrameRect(dc, &border, HBRUSH(GetStockObject(color).0));
                border.left += 1;
                border.top += 1;
                border.right -= 1;
                border.bottom -= 1;
            }
        }
        let _ = EndPaint(hwnd, &paint);
        copied.map_err(|err| OcrError::Backend(format!("BitBlt failed: {err}")))
    }
}
