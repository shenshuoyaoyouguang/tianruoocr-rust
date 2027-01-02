//! 托盘菜单由纯模型生成；热键、显隐或状态变化时重建，图标由托盘库持有并恢复。

#[derive(Debug, PartialEq)]
struct MenuEntry {
    id: &'static str,
    label: String,
    enabled: bool,
}

fn menu_model(status: &str, hotkey_label: Option<&str>, visible: bool) -> Vec<MenuEntry> {
    let capture = hotkey_label.map_or_else(
        || "截图识别（快捷键不可用）".into(),
        |key| format!("截图识别（{key}）"),
    );
    vec![
        MenuEntry {
            id: "status",
            label: format!("天若 OCR · {status}"),
            enabled: false,
        },
        MenuEntry {
            id: "capture",
            label: capture,
            enabled: true,
        },
        MenuEntry {
            id: if visible { "hide" } else { "show" },
            label: if visible {
                "隐藏到托盘"
            } else {
                "显示主窗口"
            }
            .into(),
            enabled: true,
        },
        MenuEntry {
            id: "exit",
            label: "退出".into(),
            enabled: true,
        },
    ]
}

fn icon_size(dpi: u32) -> u32 {
    [16u32, 20, 24, 32, 48]
        .into_iter()
        .min_by_key(|size| (size * 96).abs_diff(dpi.saturating_mul(16)))
        .unwrap_or(16)
}

fn icon_bytes(size: u32) -> &'static [u8] {
    match size {
        20 => include_bytes!("../assets/tray/tray-20.png"),
        24 => include_bytes!("../assets/tray/tray-24.png"),
        32 => include_bytes!("../assets/tray/tray-32.png"),
        48 => include_bytes!("../assets/tray/tray-48.png"),
        _ => include_bytes!("../assets/tray/tray-16.png"),
    }
}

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

/// 窗口关闭请求是否应被托盘拦截为“隐藏到托盘”：
/// 没有托盘、已经进入退出流程（例如更新安装交接）或并未请求关闭时都不拦截。
#[cfg(windows)]
fn should_hide_on_close(tray_present: bool, exiting: bool, close_requested: bool) -> bool {
    tray_present && !exiting && close_requested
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
            "capture" if action.is_none() => action = Some(Action::Capture),
            _ => {}
        }
    }
    if close { Some(Action::Hide) } else { action }
}

#[cfg(windows)]
mod native {
    use super::should_hide_on_close;
    use super::{Action, Shortcut, hotkey_setting, icon_bytes, icon_size, menu_model, route};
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
        status: String,
        visible: bool,
        icon_size: u32,
        exiting: bool,
        pub warnings: Vec<String>,
    }

    fn icon(size: u32) -> Result<Icon, Box<dyn std::error::Error>> {
        let image = image::load_from_memory(icon_bytes(size))?.into_rgba8();
        let (width, height) = image.dimensions();
        Ok(Icon::from_rgba(image.into_raw(), width, height)?)
    }

    fn menu(
        status: &str,
        hotkey: Option<&str>,
        visible: bool,
    ) -> Result<Menu, tray_icon::menu::Error> {
        let menu = Menu::new();
        for entry in menu_model(status, hotkey, visible) {
            menu.append(&MenuItem::with_id(
                entry.id,
                entry.label,
                entry.enabled,
                None,
            ))?;
        }
        Ok(menu)
    }

    fn tray(size: u32) -> Result<TrayIcon, Box<dyn std::error::Error>> {
        // tray-icon 0.29 在 TaskbarCreated 后使用 set_icon 保存的当前图标重新注册。
        Ok(TrayIconBuilder::new()
            .with_icon(icon(size)?)
            .with_tooltip("天若 OCR · 就绪")
            .with_menu(Box::new(menu("就绪", None, true)?))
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
        /// 引擎状态变化时更新托盘标题与悬浮提示；由桌面状态编排层调用。
        #[allow(dead_code)] // T04B 接入状态变化调用。
        pub fn set_status(&mut self, status: &str) {
            if self.status != status {
                self.status = status.to_owned();
                self.refresh_menu();
            }
        }

        fn refresh_menu(&mut self) {
            if let Some(tray) = &self.tray {
                match menu(
                    &self.status,
                    self.hotkey.as_ref().map(|key| key.name.as_str()),
                    self.visible,
                ) {
                    Ok(menu) => tray.set_menu(Some(Box::new(menu))),
                    Err(error) => self.warnings.push(format!("托盘菜单更新失败：{error}")),
                }
                if let Err(error) = tray.set_tooltip(Some(format!("天若 OCR · {}", self.status)))
                {
                    self.warnings.push(format!("托盘提示更新失败：{error}"));
                }
            }
        }

        fn refresh_icon(&mut self, dpi: u32) {
            let size = icon_size(dpi);
            if self.icon_size == size {
                return;
            }
            let result = icon(size).and_then(|icon| {
                if let Some(tray) = &self.tray {
                    tray.set_icon(Some(icon))?;
                }
                Ok(())
            });
            match result {
                Ok(()) => self.icon_size = size,
                Err(error) => self.warnings.push(format!("托盘图标更新失败：{error}")),
            }
        }

        /// 更新安装等流程必须真正退出进程；提前置位，避免随后的关闭请求被托盘当作“隐藏到托盘”。
        pub fn begin_exit(&mut self) {
            self.exiting = true;
        }

        /// 当前关闭请求是否应按“隐藏到托盘”处理；供轮询与单测共用同一判定。
        pub(crate) fn close_is_hide(&self, close_requested: bool) -> bool {
            should_hide_on_close(self.tray.is_some(), self.exiting, close_requested)
        }

        #[cfg(test)]
        pub fn is_exiting(&self) -> bool {
            self.exiting
        }

        pub fn capture_label(&self) -> String {
            match &self.hotkey {
                Some(hotkey) => format!("截图识别 ({})", hotkey.name),
                None => "截图识别".into(),
            }
        }

        pub fn start() -> Self {
            let mut shell = Self {
                status: "就绪".into(),
                visible: true,
                icon_size: 16,
                ..Self::default()
            };
            match tray(16) {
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
            self.refresh_menu();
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
            let dpi = ctx.input(|input| {
                (input.viewport().native_pixels_per_point.unwrap_or(1.0) * 96.0).round() as u32
            });
            shell.refresh_icon(dpi);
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
            let close = shell.close_is_hide(ctx.input(|i| i.viewport().close_requested()));
            match route(menu, close, capture) {
                Some(Action::Exit) => {
                    shell.exiting = true;
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
                Some(Action::Hide) => {
                    shell.visible = false;
                    shell.refresh_menu();
                    if close {
                        ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                    }
                    self.capture.cancel();
                    ctx.send_viewport_cmd(ViewportCommand::Visible(false));
                }
                Some(Action::Show) if matches!(self.capture, Capture::Idle) => {
                    shell.visible = true;
                    shell.refresh_menu();
                    ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(ViewportCommand::Focus);
                }
                Some(Action::Capture) if can_capture => {
                    // 正常结束或取消截图后主窗口会恢复显示；托盘隐藏仍可覆盖此意图。
                    shell.visible = true;
                    shell.refresh_menu();
                    self.start_capture(ctx, frame);
                }
                _ => {}
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::shell::should_hide_on_close;

        #[test]
        fn begin_exit_prevents_tray_from_treating_close_as_hide() {
            let mut shell = Shell::default();
            // 普通关闭：有托盘时仍隐藏到托盘。
            assert!(should_hide_on_close(true, shell.exiting, true));
            assert_eq!(
                route(std::iter::empty::<&str>(), true, false),
                Some(Action::Hide)
            );
            // 轮询实际使用的入口：默认无托盘时不拦截关闭，也不会隐藏。
            assert!(!shell.close_is_hide(true));
            // 更新安装交接：置位退出后，同一关闭请求不再被拦截，route 也不会得到 Hide。
            shell.begin_exit();
            assert!(!should_hide_on_close(true, shell.exiting, true));
            assert!(!shell.close_is_hide(true));
            assert_eq!(route(std::iter::empty::<&str>(), false, false), None);
            // 没有托盘时不拦截；截图快捷键事件不受影响。
            assert!(!should_hide_on_close(false, false, true));
            assert_eq!(
                route(std::iter::empty::<&str>(), false, true),
                Some(Action::Capture)
            );
        }

        #[test]
        fn status_updates_reach_the_menu_model_without_a_tray() {
            let mut shell = Shell::default();
            shell.set_status("识别中…");
            assert_eq!(
                menu_model(&shell.status, None, true)[0].label,
                "天若 OCR · 识别中…"
            );
            shell.set_status("模型未加载");
            assert_eq!(
                menu_model(&shell.status, None, false)[0].label,
                "天若 OCR · 模型未加载"
            );
            shell.set_status("模型未加载");
            assert!(shell.warnings.is_empty());
        }
    }
}

#[cfg(windows)]
pub use native::Shell;

#[cfg(not(windows))]
#[derive(Default)]
#[allow(dead_code)] // 非 Windows 主程序没有托盘字段，保留契约入口供后续调用。
pub struct Shell;

#[cfg(not(windows))]
#[allow(dead_code)]
impl Shell {
    /// 非 Windows 没有托盘，保留相同的状态更新入口。
    pub fn set_status(&mut self, _status: &str) {}
    /// 与 Windows 壳层保持相同 API；非 Windows 无需拦截关闭请求。
    pub fn begin_exit(&mut self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_tracks_status_shortcut_and_visibility() {
        for (status, hotkey, visible, title, capture, visibility) in [
            (
                "就绪",
                Some("Ctrl+Shift+F4"),
                true,
                "天若 OCR · 就绪",
                "截图识别（Ctrl+Shift+F4）",
                "隐藏到托盘",
            ),
            (
                "识别中…",
                Some("Alt+F8"),
                false,
                "天若 OCR · 识别中…",
                "截图识别（Alt+F8）",
                "显示主窗口",
            ),
            (
                "模型未加载",
                None,
                true,
                "天若 OCR · 模型未加载",
                "截图识别（快捷键不可用）",
                "隐藏到托盘",
            ),
            (
                "就绪",
                None,
                false,
                "天若 OCR · 就绪",
                "截图识别（快捷键不可用）",
                "显示主窗口",
            ),
        ] {
            let entries = menu_model(status, hotkey, visible);
            assert_eq!(entries.len(), 4);
            assert_eq!(entries[0].label, title);
            assert!(!entries[0].enabled);
            assert_eq!(entries[1].label, capture);
            assert!(entries[1].enabled);
            assert_eq!(entries[2].label, visibility);
            assert_eq!(entries[3].id, "exit");
            assert_eq!(route([entries[1].id], false, false), Some(Action::Capture));
            assert_eq!(
                route([entries[2].id], false, false),
                Some(if visible { Action::Hide } else { Action::Show })
            );
        }
    }

    #[test]
    fn tray_icon_matches_system_scaling() {
        assert_eq!(icon_size(96), 16);
        assert_eq!(icon_size(120), 20);
        assert_eq!(icon_size(144), 24);
        assert_eq!(icon_size(192), 32);
        assert_eq!(icon_size(288), 48);
        assert_eq!(icon_size(1000), 48);
    }

    #[test]
    fn embedded_icons_have_matching_dimensions_and_transparent_corners() {
        for size in [16, 20, 24, 32, 48] {
            let image = image::load_from_memory(icon_bytes(size))
                .unwrap()
                .into_rgba8();
            assert_eq!(image.dimensions(), (size, size));
            assert_eq!(image.get_pixel(0, 0)[3], 0);
            assert!(image.pixels().any(|pixel| pixel.0 == [255, 255, 255, 255]));
        }
    }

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
