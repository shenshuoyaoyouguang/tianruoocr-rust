#[derive(Default)]
struct Shortcut {
    pressed: bool,
}

impl Shortcut {
    fn update(&mut self, pressed: bool, can_capture: bool) -> bool {
        let was_pressed = std::mem::replace(&mut self.pressed, pressed);
        pressed && !was_pressed && can_capture
    }
}

#[derive(Debug, PartialEq)]
enum Action {
    Show,
    Hide,
    Exit,
    Capture,
}

fn route(
    menu: impl IntoIterator<Item = impl AsRef<str>>,
    close: bool,
    capture: bool,
) -> Option<Action> {
    let mut action = capture.then_some(Action::Capture);
    for id in menu {
        match id.as_ref() {
            "exit" => return Some(Action::Exit),
            "show" => action = Some(Action::Show),
            "hide" => action = Some(Action::Hide),
            _ => {}
        }
    }
    if close { Some(Action::Hide) } else { action }
}

#[cfg(windows)]
mod native {
    use super::{Action, Shortcut, route};
    use crate::{Desktop, capture::Capture};
    use eframe::egui::{self, ViewportCommand};
    use global_hotkey::{
        GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
        hotkey::{Code, HotKey, Modifiers},
    };
    use tray_icon::{
        Icon, TrayIcon, TrayIconBuilder, TrayIconEvent,
        menu::{Menu, MenuEvent, MenuItem},
    };

    #[derive(Default)]
    pub struct Shell {
        tray: Option<TrayIcon>,
        hotkey: Option<(GlobalHotKeyManager, HotKey)>,
        shortcut: Shortcut,
        exiting: bool,
        pub warnings: Vec<String>,
    }

    fn tray() -> Result<TrayIcon, Box<dyn std::error::Error>> {
        let image = image::load_from_memory(include_bytes!("../tray.png"))?.into_rgba8();
        let (width, height) = image.dimensions();
        let icon = Icon::from_rgba(image.into_raw(), width, height)?;
        let menu = Menu::with_items(&[
            &MenuItem::with_id("show", "显示", true, None),
            &MenuItem::with_id("hide", "隐藏", true, None),
            &MenuItem::with_id("exit", "退出", true, None),
        ])?;
        Ok(TrayIconBuilder::new()
            .with_icon(icon)
            .with_tooltip("天若 OCR")
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(true)
            .build()?)
    }

    impl Shell {
        pub fn start(can_capture: bool) -> Self {
            let mut shell = Self::default();
            match tray() {
                Ok(icon) => shell.tray = Some(icon),
                Err(error) => shell.warnings.push(format!("系统托盘不可用：{error}")),
            }
            if can_capture {
                let key = HotKey::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), Code::F4);
                match GlobalHotKeyManager::new().and_then(|manager| {
                    manager.register(key)?;
                    Ok(manager)
                }) {
                    Ok(manager) => shell.hotkey = Some((manager, key)),
                    Err(error) => shell
                        .warnings
                        .push(format!("Ctrl+Shift+F4 注册失败：{error}")),
                }
            }
            shell
        }
    }

    impl Desktop {
        pub fn poll_shell(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
            let can_capture = self.can_capture();
            let shell = &mut self.shell;
            if shell.exiting || (shell.tray.is_none() && shell.hotkey.is_none()) {
                return;
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
            let mut capture = false;
            if let Some((_, key)) = &shell.hotkey {
                for event in GlobalHotKeyEvent::receiver().try_iter() {
                    if event.id == key.id() {
                        capture |= shell
                            .shortcut
                            .update(event.state == HotKeyState::Pressed, can_capture);
                    }
                }
            }
            // Only menu selections matter. Drain the icon's separate mouse event queue.
            TrayIconEvent::receiver().try_iter().for_each(drop);
            let menu = MenuEvent::receiver().try_iter().map(|event| event.id.0);
            let close = shell.tray.is_some() && ctx.input(|i| i.viewport().close_requested());
            match route(menu, close, capture) {
                Some(Action::Exit) => {
                    shell.exiting = true;
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
                Some(Action::Hide) => {
                    if close {
                        ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                    }
                    if let Capture::Selecting { was_fullscreen, .. } = &self.capture {
                        ctx.send_viewport_cmd(ViewportCommand::Fullscreen(*was_fullscreen));
                    }
                    self.capture = Capture::Idle;
                    ctx.send_viewport_cmd(ViewportCommand::Visible(false));
                }
                Some(Action::Show) if !matches!(self.capture, Capture::Waiting(_)) => {
                    ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(ViewportCommand::Focus);
                }
                Some(Action::Capture) => self.start_capture(ctx, frame),
                _ => {}
            }
        }
    }
}

#[cfg(windows)]
pub use native::Shell;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_requires_a_new_press_while_ready() {
        let mut key = Shortcut::default();
        assert!(!key.update(true, false));
        assert!(!key.update(true, true));
        assert!(!key.update(false, true));
        assert!(key.update(true, true));
        assert!(!key.update(true, true));
        assert!(!key.update(false, true));
        assert!(key.update(true, true));
    }

    #[test]
    fn exit_wins_over_close_and_duplicate_menu_events_are_idempotent() {
        assert_eq!(route(["exit", "show"], true, true), Some(Action::Exit));
        assert_eq!(route(["show", "show"], false, true), Some(Action::Show));
        assert_eq!(route(["show"], true, false), Some(Action::Hide));
        assert_eq!(route(["hide", "hide"], false, false), Some(Action::Hide));
        assert_eq!(route(["unknown"], false, true), Some(Action::Capture));
        assert_eq!(route(["unknown"], false, false), None);
    }
}
