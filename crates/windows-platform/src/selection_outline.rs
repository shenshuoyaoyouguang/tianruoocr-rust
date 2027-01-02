//! 四条不激活且输入透明的窄边框，不创建桌面背景窗口。
use super::selection_state::SelectionRect;
use tianruo_core::OcrError;
use windows::{
    Win32::{
        Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM},
        Graphics::Gdi::*,
        UI::WindowsAndMessaging::*,
    },
    core::w,
};
unsafe extern "system" fn outline_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        match message {
            WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_ERASEBKGND => LRESULT(1),
            WM_PAINT => {
                let mut paint = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut paint);
                let brush = HBRUSH(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut _);
                FillRect(dc, &paint.rcPaint, brush);
                let _ = EndPaint(hwnd, &paint);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, message, wparam, lparam),
        }
    }
}
pub(super) struct SelectionOutline {
    windows: [HWND; 4],
    brush: HBRUSH,
}
impl SelectionOutline {
    pub fn new(instance: HINSTANCE) -> Result<Self, OcrError> {
        unsafe {
            let name = w!("TianruoSelectionOutline");
            let mut class = WNDCLASSW::default();
            if GetClassInfoW(Some(instance), name, &mut class).is_err() {
                let class = WNDCLASSW {
                    hInstance: instance,
                    lpszClassName: name,
                    lpfnWndProc: Some(outline_proc),
                    ..Default::default()
                };
                if RegisterClassW(&class) == 0 {
                    return Err(OcrError::Backend("注册选框失败".into()));
                }
            }
            let mut result = Self {
                windows: [HWND::default(); 4],
                brush: CreateSolidBrush(COLORREF(0x00eb6325)),
            };
            if result.brush.is_invalid() {
                return Err(OcrError::Backend("创建选框画刷失败".into()));
            }
            for hwnd in &mut result.windows {
                *hwnd = CreateWindowExW(
                    WS_EX_LAYERED
                        | WS_EX_TRANSPARENT
                        | WS_EX_NOACTIVATE
                        | WS_EX_TOPMOST
                        | WS_EX_TOOLWINDOW,
                    name,
                    w!(""),
                    WS_POPUP,
                    0,
                    0,
                    0,
                    0,
                    None,
                    None,
                    Some(instance),
                    None,
                )
                .map_err(|e| OcrError::Backend(format!("创建选框失败：{e}")))?;
                SetWindowLongPtrW(*hwnd, GWLP_USERDATA, result.brush.0 as isize);
                SetLayeredWindowAttributes(*hwnd, COLORREF(0), 255, LWA_ALPHA)
                    .map_err(|e| OcrError::Backend(format!("设置选框透明输入失败：{e}")))?;
            }
            Ok(result)
        }
    }
    pub fn update(&mut self, rect: SelectionRect) -> Result<(), OcrError> {
        unsafe {
            let width =
                i32::try_from(rect.width).map_err(|_| OcrError::InvalidImage("选框宽度溢出"))?;
            let height =
                i32::try_from(rect.height).map_err(|_| OcrError::InvalidImage("选框高度溢出"))?;
            let x = rect.origin.x;
            let y = rect.origin.y;
            let horizontal = height.min(2);
            let vertical = width.min(2);
            let bottom = i32::try_from(i64::from(y) + i64::from(height - horizontal))
                .map_err(|_| OcrError::InvalidImage("选框坐标溢出"))?;
            let right = i32::try_from(i64::from(x) + i64::from(width - vertical))
                .map_err(|_| OcrError::InvalidImage("选框坐标溢出"))?;
            let middle = (height - 2 * horizontal).max(0);
            let inner_y = y
                .checked_add(horizontal)
                .ok_or(OcrError::InvalidImage("选框坐标溢出"))?;
            let positions = [
                (x, y, width, horizontal),
                (x, bottom, width, horizontal),
                (x, inner_y, vertical, middle),
                (right, inner_y, vertical, middle),
            ];
            let mut batch = BeginDeferWindowPos(4)
                .map_err(|e| OcrError::Backend(format!("准备移动选框失败：{e}")))?;
            for (hwnd, (x, y, width, height)) in self.windows.iter().zip(positions) {
                batch = DeferWindowPos(
                    batch,
                    *hwnd,
                    Some(HWND_TOPMOST),
                    x,
                    y,
                    width,
                    height,
                    SWP_NOACTIVATE
                        | if width > 0 && height > 0 {
                            SWP_SHOWWINDOW
                        } else {
                            SWP_HIDEWINDOW
                        },
                )
                .map_err(|e| OcrError::Backend(format!("移动选框失败：{e}")))?;
            }
            EndDeferWindowPos(batch)
                .map_err(|e| OcrError::Backend(format!("同步选框失败：{e}")))?;
            for hwnd in self.windows {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            Ok(())
        }
    }
    pub fn hide(&mut self) {
        for hwnd in self.windows {
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
        }
    }
}
impl Drop for SelectionOutline {
    fn drop(&mut self) {
        self.hide();
        unsafe {
            for hwnd in self.windows {
                if !hwnd.is_invalid() {
                    let _ = DestroyWindow(hwnd);
                }
            }
            let _ = DeleteObject(self.brush.into());
        }
    }
}
