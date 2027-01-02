//! 专用鼠标线程只更新纯状态；快照覆盖旧移动，窗口通知至多排队一份。
use super::{
    ScreenBounds,
    selection_state::{Button, Input, Phase, SelectionRect, SelectionState},
};
use std::{
    cell::RefCell,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
};
use tianruo_core::{OcrError, Point};
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    System::Threading::GetCurrentThreadId,
    UI::{
        Input::KeyboardAndMouse::{
            GetAsyncKeyState, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON, VK_XBUTTON1, VK_XBUTTON2,
        },
        WindowsAndMessaging::*,
    },
};
pub(super) const INPUT_UPDATE: u32 = WM_APP + 20;
const CANCEL_INPUT: u32 = WM_APP + 21;
#[derive(Clone, Copy)]
pub(super) struct SelectionUpdate {
    pub phase: Phase,
    pub outline: Option<SelectionRect>,
}
#[derive(Default)]
struct Snapshot {
    sequence: AtomicU64,
    phase: AtomicU32,
    x: AtomicI32,
    y: AtomicI32,
    width: AtomicU32,
    height: AtomicU32,
    pending: AtomicBool,
    cancel: AtomicBool,
}
impl Snapshot {
    fn publish(&self, state: &SelectionState) -> bool {
        self.write(state);
        !self.pending.swap(true, Ordering::SeqCst)
    }
    fn acknowledge(&self) {
        self.pending.store(false, Ordering::SeqCst);
    }
    fn write(&self, state: &SelectionState) {
        self.sequence.fetch_add(1, Ordering::SeqCst);
        let rect = state.outline();
        self.x
            .store(rect.map_or(0, |r| r.origin.x), Ordering::SeqCst);
        self.y
            .store(rect.map_or(0, |r| r.origin.y), Ordering::SeqCst);
        self.width
            .store(rect.map_or(0, |r| r.width), Ordering::SeqCst);
        self.height
            .store(rect.map_or(0, |r| r.height), Ordering::SeqCst);
        self.phase.store(state.phase() as u32, Ordering::SeqCst);
        self.sequence.fetch_add(1, Ordering::SeqCst);
    }
    fn read(&self) -> SelectionUpdate {
        loop {
            let before = self.sequence.load(Ordering::SeqCst);
            if before & 1 != 0 {
                continue;
            }
            let phase = match self.phase.load(Ordering::SeqCst) {
                0 => Phase::Arming,
                1 => Phase::Ready,
                2 => Phase::Dragging,
                3 => Phase::Draining,
                _ => Phase::Finished,
            };
            let width = self.width.load(Ordering::SeqCst);
            let height = self.height.load(Ordering::SeqCst);
            let rect = SelectionRect {
                origin: Point {
                    x: self.x.load(Ordering::SeqCst),
                    y: self.y.load(Ordering::SeqCst),
                },
                width,
                height,
            };
            if before == self.sequence.load(Ordering::SeqCst) {
                return SelectionUpdate {
                    phase,
                    outline: if width > 0 && height > 0 {
                        Some(rect)
                    } else {
                        None
                    },
                };
            }
        }
    }
}
struct HookState {
    state: SelectionState,
    notify: HWND,
    snapshot: Arc<Snapshot>,
    error: Option<String>,
}
impl HookState {
    fn publish(&mut self) {
        if self.snapshot.publish(&self.state)
            && unsafe { PostMessageW(Some(self.notify), INPUT_UPDATE, WPARAM(0), LPARAM(0)) }
                .is_err()
        {
            self.error = Some("无法通知框选控制窗口".into());
            self.state.step(Input::Cancel);
            self.snapshot.write(&self.state);
        }
        if self.state.phase() == Phase::Finished {
            unsafe { PostQuitMessage(0) };
        }
    }
    fn step(&mut self, input: Input) -> bool {
        if self.snapshot.cancel.load(Ordering::SeqCst) {
            self.state.step(Input::Cancel);
        }
        let decision = self.state.step(input);
        self.publish();
        decision.consume
    }
}
thread_local! { static HOOK_STATE:RefCell<Option<HookState>>=const{RefCell::new(None)}; }
unsafe extern "system" fn mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code < 0 {
        return unsafe { CallNextHookEx(None, code, wparam, lparam) };
    }
    let data = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
    let point = Point {
        x: data.pt.x,
        y: data.pt.y,
    };
    let input = match wparam.0 as u32 {
        WM_MOUSEMOVE => Some(Input::Move(point)),
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => Some(Input::Down(Button::Left, point)),
        WM_LBUTTONUP => Some(Input::Up(Button::Left, point)),
        WM_RBUTTONDOWN | WM_RBUTTONDBLCLK => Some(Input::Down(Button::Right, point)),
        WM_RBUTTONUP => Some(Input::Up(Button::Right, point)),
        WM_MBUTTONDOWN | WM_MBUTTONDBLCLK => Some(Input::Down(Button::Middle, point)),
        WM_MBUTTONUP => Some(Input::Up(Button::Middle, point)),
        WM_XBUTTONDOWN | WM_XBUTTONDBLCLK => Some(Input::Down(
            if data.mouseData >> 16 == 1 {
                Button::X1
            } else {
                Button::X2
            },
            point,
        )),
        WM_XBUTTONUP => Some(Input::Up(
            if data.mouseData >> 16 == 1 {
                Button::X1
            } else {
                Button::X2
            },
            point,
        )),
        WM_MOUSEWHEEL | WM_MOUSEHWHEEL => Some(Input::Wheel),
        _ => None,
    };
    if let Some(input) = input {
        let consume =
            HOOK_STATE.with(|slot| slot.borrow_mut().as_mut().is_some_and(|s| s.step(input)));
        if consume {
            return LRESULT(1);
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}
fn held_buttons() -> u8 {
    [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON, VK_XBUTTON1, VK_XBUTTON2]
        .iter()
        .enumerate()
        .fold(0, |mask, (i, key)| {
            mask | if unsafe { GetAsyncKeyState(i32::from(key.0)) } < 0 {
                1 << i
            } else {
                0
            }
        })
}
pub(super) struct MouseSession {
    thread_id: u32,
    snapshot: Arc<Snapshot>,
    worker: Option<JoinHandle<Result<Option<SelectionRect>, OcrError>>>,
}
impl MouseSession {
    pub fn start(notify: HWND, bounds: ScreenBounds) -> Result<Self, OcrError> {
        let snapshot = Arc::new(Snapshot::default());
        let shared = Arc::clone(&snapshot);
        let notify = notify.0 as usize;
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let worker = thread::spawn(move || unsafe {
            let mut msg = MSG::default();
            let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
            let thread_id = GetCurrentThreadId();
            let cancel_timer = SetTimer(None, 0, 20, None);
            if cancel_timer == 0 {
                let message = "创建输入取消检查失败".to_owned();
                let _ = ready_tx.send(Err(message.clone()));
                return Err(OcrError::Backend(message));
            }
            HOOK_STATE.with(|slot| {
                *slot.borrow_mut() = Some(HookState {
                    state: SelectionState::new(bounds, held_buttons()),
                    notify: HWND(notify as *mut _),
                    snapshot: shared,
                    error: None,
                })
            });
            let hook = match SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), None, 0) {
                Ok(h) => h,
                Err(err) => {
                    HOOK_STATE.with(|s| *s.borrow_mut() = None);
                    let _ = KillTimer(None, cancel_timer);
                    let message = format!("安装鼠标输入失败：{err}");
                    let _ = ready_tx.send(Err(message.clone()));
                    return Err(OcrError::Backend(message));
                }
            };
            // 安装期间不泵输入；再次读取实际按键，避免把入口按键尾部当新手势。
            HOOK_STATE.with(|slot| {
                let mut slot = slot.borrow_mut();
                let s = slot.as_mut().unwrap();
                s.state = SelectionState::new(bounds, held_buttons());
                s.publish();
            });
            if ready_tx.send(Ok(thread_id)).is_err() {
                HOOK_STATE.with(|s| {
                    s.borrow_mut().as_mut().unwrap().step(Input::Cancel);
                });
            }
            loop {
                let status = GetMessageW(&mut msg, None, 0, 0).0;
                if status == 0 {
                    break;
                }
                if status < 0 {
                    HOOK_STATE.with(|s| {
                        let mut slot = s.borrow_mut();
                        let s = slot.as_mut().unwrap();
                        s.error = Some("鼠标线程读取消息失败".into());
                        s.step(Input::Cancel);
                    });
                    continue;
                }
                let cancel_requested = HOOK_STATE.with(|s| {
                    s.borrow()
                        .as_ref()
                        .unwrap()
                        .snapshot
                        .cancel
                        .load(Ordering::SeqCst)
                });
                if msg.message == CANCEL_INPUT || cancel_requested {
                    HOOK_STATE.with(|s| {
                        s.borrow_mut().as_mut().unwrap().step(Input::Cancel);
                    });
                } else {
                    DispatchMessageW(&msg);
                }
            }
            let unhook = UnhookWindowsHookEx(hook);
            let _ = KillTimer(None, cancel_timer);
            let state = HOOK_STATE.with(|s| s.borrow_mut().take().unwrap());
            unhook.map_err(|e| OcrError::Backend(format!("卸载鼠标输入失败：{e}")))?;
            if let Some(error) = state.error {
                Err(OcrError::Backend(error))
            } else {
                Ok(state.state.result())
            }
        });
        match ready_rx.recv() {
            Ok(Ok(thread_id)) => Ok(Self {
                thread_id,
                snapshot,
                worker: Some(worker),
            }),
            other => {
                let _ = worker.join();
                Err(OcrError::Backend(match other {
                    Ok(Err(e)) => e,
                    _ => "鼠标线程未能启动".into(),
                }))
            }
        }
    }
    pub fn update(&self) -> SelectionUpdate {
        self.snapshot.read()
    }
    pub fn acknowledge_update(&self) {
        self.snapshot.acknowledge();
    }
    pub fn cancel(&self) -> Result<(), OcrError> {
        self.snapshot.cancel.store(true, Ordering::SeqCst);
        if self.worker.as_ref().is_some_and(|w| w.is_finished()) {
            return Ok(());
        }
        unsafe { PostThreadMessageW(self.thread_id, CANCEL_INPUT, WPARAM(0), LPARAM(0)) }
            .map_err(|e| OcrError::Backend(format!("取消鼠标输入失败：{e}")))
    }
    pub fn join(mut self) -> Result<Option<SelectionRect>, OcrError> {
        self.worker
            .take()
            .unwrap()
            .join()
            .map_err(|_| OcrError::Backend("鼠标线程意外结束".into()))?
    }
}
impl Drop for MouseSession {
    fn drop(&mut self) {
        if self.worker.is_some() {
            let _ = self.cancel();
            if let Some(worker) = self.worker.take() {
                let _ = worker.join();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rapid_moves_keep_only_latest_outline_and_terminal_state() {
        let snapshot = Snapshot::default();
        let bounds = ScreenBounds {
            origin: Point::default(),
            width: 20000,
            height: 20000,
        };
        let mut state = SelectionState::new(bounds, 0);
        state.step(Input::Down(Button::Left, Point::default()));
        let mut notifications = 0;
        for value in 1..=10000 {
            state.step(Input::Move(Point { x: value, y: value }));
            if snapshot.publish(&state) {
                notifications += 1;
            }
        }
        assert_eq!(notifications, 1);
        let update = snapshot.read();
        assert_eq!(update.outline.unwrap().width, 10000);
        assert_eq!(update.phase, Phase::Dragging);
        // 定时读取后，原通知仍在队列中，取消只能覆盖快照。
        state.step(Input::Cancel);
        assert!(!snapshot.publish(&state));
        assert_eq!(snapshot.read().phase, Phase::Draining);
        assert!(snapshot.read().outline.is_none());
        snapshot.acknowledge();
        state.step(Input::Up(Button::Left, Point { x: 10000, y: 10000 }));
        assert!(snapshot.publish(&state));
        assert_eq!(snapshot.read().phase, Phase::Finished);
        assert!(state.result().is_none());
    }

    #[test]
    fn terminal_publish_around_acknowledgement_keeps_latest_state_and_unblocks_notifications() {
        for publish_before_acknowledge in [true, false] {
            let snapshot = Snapshot::default();
            let mut state = SelectionState::new(
                ScreenBounds {
                    origin: Point::default(),
                    width: 800,
                    height: 600,
                },
                0,
            );
            state.step(Input::Down(Button::Left, Point::default()));
            assert!(snapshot.publish(&state));
            assert_eq!(snapshot.read().phase, Phase::Dragging);

            // 第一份通知已取走；终态分别落在确认前和确认后。
            state.step(Input::Up(Button::Left, Point { x: 80, y: 60 }));
            if publish_before_acknowledge {
                assert!(!snapshot.publish(&state));
            }
            snapshot.acknowledge();
            if !publish_before_acknowledge {
                assert!(snapshot.publish(&state));
            }
            let update = snapshot.read();
            assert_eq!(update.phase, Phase::Finished);
            assert!(update.outline.is_none());
            assert_eq!(state.result().unwrap().width, 80);

            // 确认后的下一次发布可再次通知；读取本身不会放开占位。
            if !publish_before_acknowledge {
                assert!(!snapshot.publish(&state));
                snapshot.acknowledge();
            }
            assert!(snapshot.publish(&state));
            assert_eq!(snapshot.read().phase, Phase::Finished);
            assert!(!snapshot.publish(&state));
        }
    }
}
