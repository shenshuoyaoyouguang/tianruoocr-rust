fn hotkey_setting(value: Option<&str>) -> Result<Option<&str>, &'static str> {
    let key = value.unwrap_or("Ctrl+Shift+F4").trim();
    if key.eq_ignore_ascii_case("esc") || key.eq_ignore_ascii_case("escape") {
        return Err("Esc 用于取消截图，不能单独设为截图快捷键");
    }
    Ok((!key.eq_ignore_ascii_case("disabled")).then_some(key))
}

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
    use super::{Action, Shortcut, hotkey_setting, route};
    use crate::{Desktop, capture::Capture};
    use eframe::egui::{self, ViewportCommand};
    use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState, hotkey::HotKey};
    use tray_icon::{
        Icon, MouseButton, TrayIcon, TrayIconBuilder, TrayIconEvent,
        menu::{Menu, MenuEvent, MenuItem},
    };

    struct RegisteredHotkey {
        _manager: GlobalHotKeyManager,
        key: HotKey,
        name: String,
    }

    #[derive(Default)]
    pub struct Shell {
        tray: Option<TrayIcon>,
        hotkey: Option<RegisteredHotkey>,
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
            .with_menu_on_left_click(false)
            .build()?)
    }

    fn register_hotkey() -> Result<Option<RegisteredHotkey>, String> {
        let setting = std::env::var_os("TIANRUO_OCR_HOTKEY");
        let setting = setting.as_deref().map(|s| s.to_string_lossy());
        let Some(name) = hotkey_setting(setting.as_deref())? else {
            return Ok(None);
        };
        let key = name
            .parse::<HotKey>()
            .map_err(|error| format!("TIANRUO_OCR_HOTKEY 格式无效（{name}）：{error}"))?;
        let manager = GlobalHotKeyManager::new()
            .map_err(|error| format!("无法启动全局快捷键服务：{error}"))?;
        manager
            .register(key)
            .map_err(|error| format!("快捷键 {name} 注册失败，请检查是否已被占用：{error}"))?;
        Ok(Some(RegisteredHotkey {
            _manager: manager,
            key,
            name: name.to_owned(),
        }))
    }

    impl Shell {
        pub fn capture_label(&self) -> String {
            match &self.hotkey {
                Some(hotkey) => format!("截图识别 ({})", hotkey.name),
                None => "截图识别".into(),
            }
        }

        pub fn start() -> Self {
            let mut shell = Self::default();
            match tray() {
                Ok(icon) => shell.tray = Some(icon),
                Err(error) => shell.warnings.push(format!("系统托盘不可用：{error}")),
            }
            shell
        }

        pub fn enable_hotkey(&mut self) {
            if self.hotkey.is_none() {
                match register_hotkey() {
                    Ok(registration) => self.hotkey = registration,
                    Err(error) => self.warnings.push(error),
                }
            }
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
            if let Some(hotkey) = &shell.hotkey {
                for event in GlobalHotKeyEvent::receiver().try_iter() {
                    if event.id == hotkey.key.id() {
                        capture |= shell
                            .shortcut
                            .update(event.state == HotKeyState::Pressed, can_capture);
                    }
                }
            }
            for event in TrayIconEvent::receiver().try_iter() {
                if matches!(
                    event,
                    TrayIconEvent::DoubleClick {
                        button: MouseButton::Left,
                        ..
                    }
                ) {
                    capture |= can_capture;
                }
            }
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
                    self.capture.cancel();
                    ctx.send_viewport_cmd(ViewportCommand::Visible(false));
                }
                Some(Action::Show) if matches!(self.capture, Capture::Idle) => {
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
    fn hotkey_defaults_and_explicit_disable() {
        assert_eq!(hotkey_setting(None), Ok(Some("Ctrl+Shift+F4")));
        assert_eq!(hotkey_setting(Some(" Disabled ")), Ok(None));
        assert_eq!(hotkey_setting(Some(" Alt+F8 ")), Ok(Some("Alt+F8")));
        assert_eq!(hotkey_setting(Some("")), Ok(Some("")));
        assert!(hotkey_setting(Some(" Esc ")).is_err());
        assert!(hotkey_setting(Some("ESCAPE")).is_err());
        assert_eq!(hotkey_setting(Some("Alt+Esc")), Ok(Some("Alt+Esc")));
    }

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
        assert_eq!(route(["exit"], false, true), Some(Action::Exit));
        assert_eq!(route(["hide"], false, true), Some(Action::Hide));
        assert_eq!(route(["exit", "show"], true, true), Some(Action::Exit));
        assert_eq!(route(["show", "show"], false, true), Some(Action::Show));
        assert_eq!(route(["show"], true, false), Some(Action::Hide));
        assert_eq!(route(["hide", "hide"], false, false), Some(Action::Hide));
        assert_eq!(route(["unknown"], false, true), Some(Action::Capture));
        assert_eq!(route(["unknown"], false, false), None);
    }
}
