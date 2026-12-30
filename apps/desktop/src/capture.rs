use eframe::egui::{Context, ViewportCommand};
use std::{
    sync::mpsc::{self, Receiver, Sender, TryRecvError},
    thread,
    time::Duration,
};
use tianruo_core::{ImageInput, OcrError};
use tianruo_windows_platform::{select_screen_region, wait_hidden_frame};

#[derive(Default)]
pub enum Capture {
    #[default]
    Idle,
    Waiting {
        result: Receiver<Result<Option<ImageInput>, OcrError>>,
        // Dropping the sender cancels the popup when the tray hides the app.
        _cancel: Sender<()>,
    },
}

impl Capture {
    pub fn start(ctx: &Context, frame: &eframe::Frame) -> Result<Self, OcrError> {
        let hwnd = window_handle(frame)?;
        ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        let (tx, result) = mpsc::channel();
        let (cancel, cancelled) = mpsc::channel();
        let repaint = ctx.clone();
        let spawned = thread::Builder::new().spawn(move || {
            let selection =
                wait_hidden_frame(hwnd).and_then(|()| select_screen_region(hwnd, &cancelled));
            let _ = tx.send(selection);
            repaint.request_repaint();
        });
        if let Err(error) = spawned {
            ctx.send_viewport_cmd(ViewportCommand::Visible(true));
            return Err(OcrError::Backend(format!(
                "Cannot start screen-capture thread: {error}"
            )));
        }
        Ok(Self::Waiting {
            result,
            _cancel: cancel,
        })
    }

    pub fn poll(&mut self, ctx: &Context) -> Result<Option<ImageInput>, OcrError> {
        let Self::Waiting { result, .. } = self else {
            return Ok(None);
        };
        let selection = match result.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(50));
                return Ok(None);
            }
            Err(TryRecvError::Disconnected) => Err(OcrError::Backend("截图线程已停止".into())),
        };
        *self = Self::Idle;
        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(ViewportCommand::Focus);
        selection
    }
}

#[cfg(windows)]
fn window_handle(frame: &eframe::Frame) -> Result<isize, OcrError> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    // A global shortcut may arrive while a different application has focus.
    match frame.window_handle().map(|handle| handle.as_raw()) {
        Ok(RawWindowHandle::Win32(window)) => Ok(window.hwnd.get()),
        _ => Err(OcrError::Backend("无法获取截图窗口句柄".into())),
    }
}

#[cfg(not(windows))]
fn window_handle(_: &eframe::Frame) -> Result<isize, OcrError> {
    tianruo_windows_platform::hide_active_window()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disconnected_capture_resets_capture_state() {
        let (tx, result) = mpsc::channel();
        drop(tx);
        let mut capture = Capture::Waiting {
            result,
            _cancel: mpsc::channel().0,
        };
        assert!(capture.poll(&Context::default()).is_err());
        assert!(matches!(capture, Capture::Idle));
    }

    #[test]
    fn cancellation_restores_window_without_submitting_an_image() {
        let (tx, result) = mpsc::channel();
        tx.send(Ok(None)).unwrap();
        let mut capture = Capture::Waiting {
            result,
            _cancel: mpsc::channel().0,
        };
        let ctx = Context::default();
        let mut output = ctx.run_ui(Default::default(), |_| {
            assert!(capture.poll(&ctx).unwrap().is_none());
        });
        output.textures_delta.clear();
        assert!(
            output.viewport_output[&eframe::egui::ViewportId::ROOT]
                .commands
                .contains(&ViewportCommand::Visible(true))
        );
        assert!(matches!(capture, Capture::Idle));
    }
}
