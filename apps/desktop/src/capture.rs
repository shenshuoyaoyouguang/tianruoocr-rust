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
        // None means the tray cancelled the popup and we are waiting for teardown.
        cancel: Option<Sender<()>>,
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
            cancel: Some(cancel),
        })
    }

    #[cfg(any(windows, test))]
    pub fn cancel(&mut self) {
        if let Self::Waiting { cancel, .. } = self {
            *cancel = None;
        }
    }

    pub fn poll(&mut self, ctx: &Context) -> Result<Option<ImageInput>, OcrError> {
        let Self::Waiting { result, cancel } = self else {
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
        let cancelled = cancel.is_none();
        *self = Self::Idle;
        if cancelled {
            return Ok(None);
        }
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
            cancel: Some(mpsc::channel().0),
        };
        assert!(capture.poll(&Context::default()).is_err());
        assert!(matches!(capture, Capture::Idle));
    }

    #[test]
    fn tray_hide_waits_for_teardown_and_discards_late_images_without_showing() {
        let (tx, result) = mpsc::channel();
        let (cancel, cancelled) = mpsc::channel();
        let mut capture = Capture::Waiting {
            result,
            cancel: Some(cancel),
        };
        let ctx = Context::default();
        capture.cancel();
        capture.cancel();
        assert_eq!(cancelled.try_recv(), Err(TryRecvError::Disconnected));
        assert!(capture.poll(&ctx).unwrap().is_none());
        assert!(matches!(capture, Capture::Waiting { .. }));

        tx.send(Ok(Some(sample_image()))).unwrap();
        let mut output = ctx.run_ui(Default::default(), |_| {
            assert!(capture.poll(&ctx).unwrap().is_none());
        });
        output.textures_delta.clear();
        assert!(matches!(capture, Capture::Idle));
        assert!(
            !output.viewport_output[&eframe::egui::ViewportId::ROOT]
                .commands
                .iter()
                .any(|cmd| matches!(cmd, ViewportCommand::Visible(true) | ViewportCommand::Focus))
        );
    }

    #[test]
    fn cancellation_restores_window_without_submitting_an_image() {
        let (tx, result) = mpsc::channel();
        tx.send(Ok(None)).unwrap();
        let mut capture = Capture::Waiting {
            result,
            cancel: Some(mpsc::channel().0),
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

    fn sample_image() -> ImageInput {
        ImageInput::from_rgb8(2, 1, vec![1, 2, 3, 4, 5, 6]).unwrap()
    }

    #[test]
    fn selection_result_is_returned_and_capture_returns_to_idle() {
        let (tx, result) = mpsc::channel();
        tx.send(Ok(Some(sample_image()))).unwrap();
        let mut capture = Capture::Waiting {
            result,
            cancel: Some(mpsc::channel().0),
        };
        let ctx = Context::default();
        let mut selected = None;
        let mut output = ctx.run_ui(Default::default(), |_| {
            selected = capture.poll(&ctx).unwrap();
        });
        output.textures_delta.clear();
        let image = selected.expect("crop should be handed back to the UI");
        assert_eq!(image.bytes(), &[1, 2, 3, 4, 5, 6]);
        assert!(matches!(capture, Capture::Idle));
        let commands = &output.viewport_output[&eframe::egui::ViewportId::ROOT].commands;
        assert!(commands.contains(&ViewportCommand::Visible(true)));
        assert!(commands.contains(&ViewportCommand::Focus));
    }

    #[test]
    fn capture_error_is_returned_and_capture_returns_to_idle() {
        let (tx, result) = mpsc::channel();
        tx.send(Err(OcrError::Backend("popup failed".into())))
            .unwrap();
        let mut capture = Capture::Waiting {
            result,
            cancel: Some(mpsc::channel().0),
        };
        let ctx = Context::default();
        let mut polled = Ok(None);
        let mut output = ctx.run_ui(Default::default(), |_| {
            polled = capture.poll(&ctx);
        });
        output.textures_delta.clear();
        assert!(matches!(polled, Err(OcrError::Backend(message)) if message == "popup failed"));
        assert!(matches!(capture, Capture::Idle));
        let commands = &output.viewport_output[&eframe::egui::ViewportId::ROOT].commands;
        assert!(commands.contains(&ViewportCommand::Visible(true)));
        assert!(commands.contains(&ViewportCommand::Minimized(false)));
        assert!(commands.contains(&ViewportCommand::Focus));
    }

    #[test]
    fn waiting_capture_stays_waiting_until_the_popup_finishes() {
        let (_tx, result) = mpsc::channel::<Result<Option<ImageInput>, OcrError>>();
        let mut capture = Capture::Waiting {
            result,
            cancel: Some(mpsc::channel().0),
        };
        let ctx = Context::default();
        let mut polled = Err(OcrError::Backend(String::new()));
        let mut output = ctx.run_ui(Default::default(), |_| {
            polled = capture.poll(&ctx);
        });
        output.textures_delta.clear();
        assert!(matches!(polled, Ok(None)));
        assert!(matches!(capture, Capture::Waiting { .. }));
    }
}
