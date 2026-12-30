use eframe::egui::{self, Color32, Context, Pos2, Rect, ViewportCommand};
use std::{
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::Duration,
};
use tianruo_core::{ImageInput, OcrError, Point};
use tianruo_windows_platform::{
    CapturedDesktop, capture_virtual_screen, crop_region, wait_hidden_frame,
};

#[derive(Default)]
pub enum Capture {
    #[default]
    Idle,
    Waiting(Receiver<Result<(CapturedDesktop, egui::ColorImage), OcrError>>),
    Selecting {
        desktop: CapturedDesktop,
        texture: egui::TextureHandle,
        start: Option<Pos2>,
        was_fullscreen: bool,
    },
}

impl Capture {
    pub fn start(ctx: &Context, frame: &eframe::Frame) -> Result<Self, OcrError> {
        let limit = ctx.input(|input| input.max_texture_side.min(4096));
        let hwnd = window_handle(frame)?;
        ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        let (tx, rx) = mpsc::channel();
        let spawned = thread::Builder::new().spawn(move || {
            let result = wait_hidden_frame(hwnd).and_then(|()| {
                capture_virtual_screen().map(|desktop| {
                    let preview = preview(&desktop.image, limit);
                    (desktop, preview)
                })
            });
            let _ = tx.send(result);
        });
        if let Err(error) = spawned {
            ctx.send_viewport_cmd(ViewportCommand::Visible(true));
            return Err(OcrError::Backend(format!(
                "Cannot start screen-capture thread: {error}"
            )));
        }
        Ok(Self::Waiting(rx))
    }

    pub fn poll(&mut self, ctx: &Context) -> Result<(), OcrError> {
        let Self::Waiting(rx) = self else {
            return Ok(());
        };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(50));
                return Ok(());
            }
            Err(TryRecvError::Disconnected) => Err(OcrError::Backend("截图线程已停止".into())),
        };
        *self = Self::Idle;
        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(ViewportCommand::Focus);
        let (desktop, preview) = result?;
        *self = Self::Selecting {
            desktop,
            texture: ctx.load_texture("desktop", preview, egui::TextureOptions::LINEAR),
            start: None,
            was_fullscreen: ctx.input(|input| input.viewport().fullscreen.unwrap_or(false)),
        };
        ctx.send_viewport_cmd(ViewportCommand::Fullscreen(true));
        Ok(())
    }

    pub fn show(&mut self, ui: &mut egui::Ui) -> Result<Option<ImageInput>, OcrError> {
        let Self::Selecting {
            desktop,
            texture,
            start,
            was_fullscreen,
        } = self
        else {
            return Ok(None);
        };
        let cancel = ui
            .horizontal(|ui| {
                ui.label("拖动框选文字区域");
                ui.button("取消 (Esc)").clicked()
            })
            .inner
            || ui.input(|i| i.key_pressed(egui::Key::Escape) || i.pointer.secondary_pressed());
        let available = ui.available_rect_before_wrap();
        let size = egui::vec2(desktop.image.width() as f32, desktop.image.height() as f32);
        let scale = (available.width() / size.x).min(available.height() / size.y);
        let rect = Rect::from_center_size(available.center(), size * scale);
        ui.painter().image(
            texture.id(),
            rect,
            Rect::from_min_max(Pos2::ZERO, egui::pos2(1., 1.)),
            Color32::WHITE,
        );
        let mut selection = None;
        if !cancel {
            let Some(pointer) = ui.input(|i| i.pointer.interact_pos()) else {
                return Ok(None);
            };
            if rect.contains(pointer) {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
                if ui.input(|i| i.pointer.primary_pressed()) {
                    *start = Some(pointer);
                }
            }
            let Some(anchor) = *start else {
                return Ok(None);
            };
            let region = Rect::from_two_pos(anchor, rect.clamp(pointer));
            ui.painter().rect_stroke(
                region,
                0.,
                (2., Color32::LIGHT_BLUE),
                egui::StrokeKind::Inside,
            );
            if !ui.input(|i| i.pointer.primary_released()) {
                return Ok(None);
            }
            *start = None;
            if !region.is_positive() {
                return Ok(None);
            }
            selection = Some(crop(desktop, rect, region));
        }
        ui.ctx()
            .send_viewport_cmd(ViewportCommand::Fullscreen(*was_fullscreen));
        *self = Self::Idle;
        selection.transpose()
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

// Keep the original BGRA pixels for OCR, even when the GPU needs a smaller texture.
fn preview(image: &ImageInput, limit: usize) -> egui::ColorImage {
    let (width, height) = (image.width() as usize, image.height() as usize);
    let step = width.max(height).div_ceil(limit);
    let pixels = image
        .bytes()
        .chunks_exact(image.stride())
        .step_by(step)
        .flat_map(|row| row[..width * 4].as_chunks::<4>().0.iter().step_by(step))
        .map(|bgra| Color32::from_rgb(bgra[2], bgra[1], bgra[0]))
        .collect();
    egui::ColorImage::new([width.div_ceil(step), height.div_ceil(step)], pixels)
}

fn crop(desktop: &CapturedDesktop, rect: Rect, region: Rect) -> Result<ImageInput, OcrError> {
    let width = desktop.image.width() as f32;
    let height = desktop.image.height() as f32;
    let x = |p: f32| ((p - rect.left()) / rect.width()).clamp(0., 1.) * width;
    let y = |p: f32| ((p - rect.top()) / rect.height()).clamp(0., 1.) * height;
    let left = x(region.left()).floor() as u32;
    let top = y(region.top()).floor() as u32;
    let origin = Point {
        x: desktop.origin.x + left as i32,
        y: desktop.origin.y + top as i32,
    };
    crop_region(
        desktop,
        origin,
        x(region.right()).ceil() as u32 - left,
        y(region.bottom()).ceil() as u32 - top,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use tianruo_core::PixelFormat;

    #[test]
    fn scaled_reverse_drag_crops_original_pixels_across_negative_origin() {
        let desktop = CapturedDesktop {
            origin: Point { x: -2, y: -1 },
            image: ImageInput::new(4, 2, 16, PixelFormat::Bgra8, (0..32).collect()).unwrap(),
        };
        let rect = Rect::from_min_size(egui::pos2(20., 30.), egui::vec2(200., 100.));
        let region = Rect::from_two_pos(egui::pos2(169., 130.), egui::pos2(71., 81.));
        let cropped = crop(&desktop, rect, region).unwrap();
        assert_eq!(cropped.bytes(), &desktop.image.bytes()[20..28]);
        let preview = preview(&desktop.image, 2);
        assert_eq!(
            preview.pixels(),
            [Color32::from_rgb(2, 1, 0), Color32::from_rgb(10, 9, 8)]
        );
    }

    #[test]
    fn disconnected_capture_resets_capture_state() {
        let (tx, rx) = mpsc::channel();
        drop(tx);
        let mut capture = Capture::Waiting(rx);
        let ctx = Context::default();
        assert!(capture.poll(&ctx).is_err());
        assert!(matches!(capture, Capture::Idle));
    }

    #[test]
    fn escape_leaves_selection_without_submitting_an_image() {
        let desktop = CapturedDesktop {
            origin: Point::default(),
            image: ImageInput::new(1, 1, 4, PixelFormat::Bgra8, vec![0; 4]).unwrap(),
        };
        let (tx, rx) = mpsc::channel();
        tx.send(Ok((
            desktop,
            egui::ColorImage::filled([1, 1], Color32::BLACK),
        )))
        .unwrap();
        let mut capture = Capture::Waiting(rx);
        let ctx = Context::default();
        capture.poll(&ctx).unwrap();
        assert!(matches!(capture, Capture::Selecting { .. }));
        let mut input = egui::RawInput::default();
        input.events.push(egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        let mut output = ctx.run_ui(input, |ui| {
            assert!(capture.show(ui).unwrap().is_none());
        });
        output.textures_delta.clear();
        assert!(matches!(capture, Capture::Idle));
    }
}
