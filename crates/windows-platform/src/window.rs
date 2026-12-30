use std::time::{Duration, Instant};
use tianruo_core::OcrError;
use windows::Win32::{
    Foundation::HWND,
    Graphics::Dwm::DwmFlush,
    UI::{
        HiDpi::{
            AreDpiAwarenessContextsEqual, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
            GetThreadDpiAwarenessContext, SetProcessDpiAwarenessContext,
        },
        Input::KeyboardAndMouse::GetActiveWindow,
        WindowsAndMessaging::{IsWindow, IsWindowVisible, SW_HIDE, ShowWindow},
    },
};

/// Call once before creating any windows so all monitors use physical pixels.
pub fn set_per_monitor_v2_dpi_awareness() -> Result<(), OcrError> {
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) }
        .map_err(|err| OcrError::Backend(format!("SetProcessDpiAwarenessContext failed: {err}")))
}

/// Check the calling thread's effective context, including manifest settings.
pub fn dpi_awareness_is_per_monitor_v2() -> bool {
    unsafe {
        AreDpiAwarenessContextsEqual(
            GetThreadDpiAwarenessContext(),
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        )
        .as_bool()
    }
}

/// Hide the calling UI thread's active window before starting capture.
pub fn hide_active_window() -> Result<isize, OcrError> {
    let hwnd = unsafe { GetActiveWindow() };
    if hwnd.is_invalid() {
        return Err(OcrError::Backend(
            "No active window on the UI thread".into(),
        ));
    }
    // ShowWindow returns the previous visibility, not the operation's status.
    unsafe {
        let _ = ShowWindow(hwnd, SW_HIDE);
        if IsWindowVisible(hwnd).as_bool() {
            return Err(OcrError::Backend("Active window is still visible".into()));
        }
    }
    Ok(hwnd.0 as isize)
}

/// On the capture worker, wait for the hidden window's next composited frame.
pub fn wait_hidden_frame(hwnd: isize) -> Result<(), OcrError> {
    let hwnd = HWND(hwnd as *mut _);
    let start = Instant::now();
    loop {
        if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
            return Err(OcrError::Backend("Invalid capture window handle".into()));
        }
        if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
            break;
        }
        if start.elapsed() >= Duration::from_millis(500) {
            return Err(OcrError::Backend(
                "Timed out waiting for window to hide".into(),
            ));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    unsafe { DwmFlush() }.map_err(|err| OcrError::Backend(format!("DwmFlush failed: {err}")))?;
    if unsafe { IsWindowVisible(hwnd) }.as_bool() {
        return Err(OcrError::Backend("Window reappeared before capture".into()));
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn rejects_null_window_before_flushing() {
    assert!(matches!(wait_hidden_frame(0), Err(OcrError::Backend(_))));
}
