//! 框选仅显示四条边；输入排空后同步桌面，再读取最终选区。
use super::{
    capture::{capture_region, virtual_screen_bounds},
    selection_input::{INPUT_UPDATE, MouseSession},
    selection_outline::SelectionOutline,
    selection_state::{Phase, SelectionRect},
};
use std::sync::mpsc::{Receiver, TryRecvError};
use tianruo_core::{ImageInput, OcrError};
use windows::{
    Win32::{
        Foundation::{HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM},
        Graphics::Dwm::DwmFlush,
        UI::{
            Input::KeyboardAndMouse::{MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey, VK_ESCAPE},
            WindowsAndMessaging::*,
        },
    },
    core::w,
};
const CANCELLED: isize = 1;
const ESCAPE_HOTKEY: i32 = 1;
unsafe extern "system" fn control_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        if matches!(
            message,
            WM_DISPLAYCHANGE | WM_CANCELMODE | WM_CLOSE | WM_DESTROY
        ) {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, CANCELLED);
            return LRESULT(0);
        }
        DefWindowProcW(hwnd, message, wparam, lparam)
    }
}
struct ControlWindow {
    hwnd: HWND,
    hotkey: bool,
}
impl Drop for ControlWindow {
    fn drop(&mut self) {
        unsafe {
            let _ = RemovePropW(self.hwnd, w!("TianruoSelectionReady"));
            let _ = KillTimer(Some(self.hwnd), 1);
            if self.hotkey {
                let _ = UnregisterHotKey(Some(self.hwnd), ESCAPE_HOTKEY);
            }
            let _ = DestroyWindow(self.hwnd);
        }
    }
}
fn requested(cancelled: &Receiver<()>) -> bool {
    !matches!(cancelled.try_recv(), Err(TryRecvError::Empty))
}
fn refresh_outline(
    last_outline: &mut Option<SelectionRect>,
    next: Option<SelectionRect>,
    render: impl FnOnce(Option<SelectionRect>) -> Result<(), OcrError>,
) -> Result<(), OcrError> {
    if *last_outline != next {
        render(next)?;
        *last_outline = next;
    }
    Ok(())
}
/// 在持续更新的真实桌面上框选；松开后抓取选区，取消不返回图片。
pub fn select_screen_region(
    parent: isize,
    cancelled: &Receiver<()>,
) -> Result<Option<ImageInput>, OcrError> {
    if requested(cancelled) {
        return Ok(None);
    }
    let bounds = virtual_screen_bounds()?;
    unsafe {
        let instance =
            HINSTANCE(GetWindowLongPtrW(HWND(parent as *mut _), GWLP_HINSTANCE) as *mut _);
        let name = w!("TianruoScreenSelection");
        let mut class = WNDCLASSW::default();
        if GetClassInfoW(Some(instance), name, &mut class).is_err() {
            let class = WNDCLASSW {
                hInstance: instance,
                lpszClassName: name,
                lpfnWndProc: Some(control_proc),
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 {
                return Err(OcrError::Backend("注册框选控制窗口失败".into()));
            }
        }
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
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
        .map_err(|e| OcrError::Backend(format!("创建框选控制窗口失败：{e}")))?;
        let mut control = ControlWindow {
            hwnd,
            hotkey: false,
        };
        RegisterHotKey(
            Some(hwnd),
            ESCAPE_HOTKEY,
            MOD_NOREPEAT,
            u32::from(VK_ESCAPE.0),
        )
        .map_err(|e| OcrError::Backend(format!("无法注册 Esc 取消截图，请检查热键冲突：{e}")))?;
        control.hotkey = true;
        if SetTimer(Some(hwnd), 1, 20, None) == 0 {
            return Err(OcrError::Backend("创建框选取消检查失败".into()));
        }
        let mut outline = Some(SelectionOutline::new(instance)?);
        let session = MouseSession::start(hwnd, bounds)?;
        let mut ready = false;
        let mut error = None;
        let mut was_cancelled = false;
        let mut last_outline = None;
        // 此闭包的所有错误都进入同一条先撤框、再取消排空的收尾路径。
        let run: Result<(), OcrError> = (|| {
            loop {
                let update = session.update();
                if matches!(update.phase, Phase::Draining | Phase::Finished) {
                    drop(outline.take());
                    let _ = RemovePropW(hwnd, w!("TianruoSelectionReady"));
                    ready = false;
                } else if update.phase != Phase::Arming && !ready && !was_cancelled {
                    SetPropW(
                        hwnd,
                        w!("TianruoSelectionReady"),
                        Some(HANDLE(std::ptr::dangling_mut::<std::ffi::c_void>())),
                    )
                    .map_err(|e| OcrError::Backend(format!("公布框选就绪失败：{e}")))?;
                    ready = true;
                }
                refresh_outline(&mut last_outline, update.outline, |next| {
                    if let Some(outline) = outline.as_mut() {
                        match next {
                            Some(rect) => outline.update(rect)?,
                            None => outline.hide(),
                        }
                    }
                    Ok(())
                })?;
                if update.phase == Phase::Finished {
                    break;
                }
                let mut msg = MSG::default();
                let status = GetMessageW(&mut msg, None, 0, 0).0;
                if status <= 0 {
                    return Err(OcrError::Backend("框选读取消息失败".into()));
                }
                if msg.message == INPUT_UPDATE && msg.hwnd == hwnd {
                    session.acknowledge_update();
                }
                if (msg.message == WM_HOTKEY && msg.wParam.0 == ESCAPE_HOTKEY as usize)
                    || requested(cancelled)
                    || GetWindowLongPtrW(hwnd, GWLP_USERDATA) == CANCELLED
                {
                    was_cancelled = true;
                    drop(outline.take());
                    let _ = RemovePropW(hwnd, w!("TianruoSelectionReady"));
                    ready = false;
                    session.cancel()?;
                }
                if msg.message != INPUT_UPDATE {
                    DispatchMessageW(&msg);
                }
                // 同步发送的显示布局变化可能发生在 GetMessageW 内。
                if GetWindowLongPtrW(hwnd, GWLP_USERDATA) == CANCELLED {
                    was_cancelled = true;
                    drop(outline.take());
                    let _ = RemovePropW(hwnd, w!("TianruoSelectionReady"));
                    ready = false;
                    session.cancel()?;
                }
            }
            Ok(())
        })();
        drop(outline.take());
        let _ = RemovePropW(hwnd, w!("TianruoSelectionReady"));
        if let Err(err) = run {
            error = Some(err);
            let _ = session.cancel();
        }
        let result = session.join();
        if let Some(err) = error {
            return Err(err);
        }
        let candidate = result?;
        if was_cancelled
            || requested(cancelled)
            || GetWindowLongPtrW(hwnd, GWLP_USERDATA) == CANCELLED
            || virtual_screen_bounds()? != bounds
        {
            return Ok(None);
        }
        let Some(rect) = candidate else {
            return Ok(None);
        };
        DwmFlush().map_err(|e| OcrError::Backend(format!("等待桌面完成绘制失败：{e}")))?;
        if requested(cancelled) || virtual_screen_bounds()? != bounds {
            return Ok(None);
        }
        let image = capture_region(rect.origin, rect.width, rect.height)?;
        // 抓图期间收到的同步布局消息和外部取消同样作废本次候选。
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, Some(hwnd), 0, 0, PM_REMOVE).as_bool() {
            if msg.message == WM_HOTKEY {
                was_cancelled = true;
            }
            DispatchMessageW(&msg);
        }
        if was_cancelled
            || requested(cancelled)
            || GetWindowLongPtrW(hwnd, GWLP_USERDATA) == CANCELLED
            || virtual_screen_bounds()? != bounds
        {
            return Ok(None);
        }
        Ok(Some(image))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ScreenBounds,
        selection_state::{Button, Input, SelectionState},
    };
    use tianruo_core::Point;

    #[test]
    fn zero_width_or_height_hides_outline_and_restoring_same_rect_shows_it_again() {
        for collapsed in [Point { x: 20, y: 60 }, Point { x: 80, y: 20 }] {
            let mut state = SelectionState::new(
                ScreenBounds {
                    origin: Point::default(),
                    width: 800,
                    height: 600,
                },
                0,
            );
            let endpoint = Point { x: 80, y: 60 };
            state.step(Input::Down(Button::Left, Point { x: 20, y: 20 }));
            let mut last_outline = None;
            let mut rendered = Vec::new();
            for pointer in [endpoint, collapsed, endpoint, endpoint] {
                state.step(Input::Move(pointer));
                refresh_outline(&mut last_outline, state.outline(), |next| {
                    rendered.push(next);
                    Ok(())
                })
                .unwrap();
                assert_eq!(last_outline, state.outline());
            }
            let rect = SelectionRect {
                origin: Point { x: 20, y: 20 },
                width: 60,
                height: 40,
            };
            assert_eq!(rendered, [Some(rect), None, Some(rect)]);
            assert_eq!(state.phase(), Phase::Dragging);
        }
    }
}
