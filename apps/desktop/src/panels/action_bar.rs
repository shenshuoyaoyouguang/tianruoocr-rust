//! 主窗口操作栏：常用动作直接展示，文字处理集中到具名菜单，面板开关靠右。
use crate::{theme::*, widgets::button::*};
use eframe::egui::{self, Ui};

/// 根据主窗口可用逻辑宽度选择布局，不读取物理像素或屏幕尺寸。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Breakpoint {
    Wide,
    Medium,
    Narrow,
}

/// 720 点起为宽布局，560 到 720 点为中布局，其余为窄布局。
pub fn breakpoint_for_width(width: f32) -> Breakpoint {
    if width >= 720.0 {
        Breakpoint::Wide
    } else if width >= 560.0 {
        Breakpoint::Medium
    } else {
        Breakpoint::Narrow
    }
}

/// 只报告用户动作，由 Desktop 集中处理，组件不改变识别或复制语义。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Capture,
    PickImage,
    CopyAll,
    CopyMerged,
    Merge,
    Find,
    History,
    Settings,
    Translate,
    CancelTranslate,
    CopyTranslation,
    Retranslate,
}

/// 截图按钮保持固定名称，快捷键只在悬停说明中展示。
pub fn capture_button(ui: &mut Ui, enabled: bool) -> bool {
    let label = if cfg!(windows) {
        "截图识别"
    } else {
        "截图识别（仅 Windows）"
    };
    ui.add_enabled_ui(enabled, |ui| {
        primary_button(ui, label).on_hover_text("截图快捷键：Ctrl+Shift+F4")
    })
    .inner
    .clicked()
}

fn text_tools(ui: &mut Ui, has_text: bool, action: &mut Option<Action>) {
    let tools = ghost_button(ui, "文字工具");
    egui::Popup::menu(&tools).show(|ui| {
        for (label, value) in [
            ("合并复制", Action::CopyMerged),
            ("合并断行", Action::Merge),
        ] {
            if ui
                .add_enabled_ui(has_text, |ui| ghost_button(ui, label))
                .inner
                .clicked()
            {
                *action = Some(value);
            }
        }
        if ghost_button(ui, "查找替换").clicked() {
            *action = Some(Action::Find);
        }
        if action.is_some() {
            ui.close();
        }
    });
}

/// 翻译按钮的状态与悬停说明；由桌面端根据配置与任务阶段计算。
#[derive(Clone, Copy, Debug)]
pub struct TranslateControl<'a> {
    pub enabled: bool,
    pub busy: bool,
    pub tooltip: &'a str,
}

/// 宽、中布局一排；窄布局两排。按钮尺寸不变，快捷键只在截图按钮悬停时显示。
pub fn action_bar(
    ui: &mut Ui,
    breakpoint: Breakpoint,
    can_capture: bool,
    has_text: bool,
    capture_tooltip: &str,
    translate: TranslateControl<'_>,
) -> Option<Action> {
    let mut action = None;
    egui::Frame::new()
        // 冻结总高 56，主按钮高 36，垂直留白各 10。
        .inner_margin(egui::Margin::symmetric(
            SPACE_4 as i8,
            (SPACE_3 - SPACE_1 / 2.0) as i8,
        ))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = egui::Vec2::splat(SPACE_2);
            ui.horizontal(|ui| {
                let capture = ui
                    .add_enabled_ui(can_capture, |ui| {
                        let label = if cfg!(windows) {
                            "截图识别"
                        } else {
                            "截图识别（仅 Windows）"
                        };
                        primary_button(ui, label).on_hover_text(capture_tooltip)
                    })
                    .inner;
                if capture.clicked() {
                    action = Some(Action::Capture);
                }
                if ui
                    .add_enabled_ui(tianruo_windows_platform::FILE_DIALOG_SUPPORTED, |ui| {
                        secondary_button(ui, "选择图片…")
                    })
                    .inner
                    .clicked()
                {
                    action = Some(Action::PickImage);
                }
                if ui
                    .add_enabled_ui(has_text, |ui| ghost_button(ui, "复制全部"))
                    .inner
                    .clicked()
                {
                    action = Some(Action::CopyAll);
                }
                let translate_label = if translate.busy {
                    "取消翻译"
                } else {
                    "翻译"
                };
                let translate_button = ui
                    .add_enabled_ui(translate.busy || translate.enabled, |ui| {
                        ghost_button(ui, translate_label)
                    })
                    .inner
                    .on_hover_text(translate.tooltip);
                if translate_button.clicked() {
                    action = Some(if translate.busy {
                        Action::CancelTranslate
                    } else {
                        Action::Translate
                    });
                }
                if breakpoint != Breakpoint::Narrow {
                    text_tools(ui, has_text, &mut action);
                    right_panel_actions(ui, &mut action);
                }
            });
            if breakpoint == Breakpoint::Narrow {
                ui.horizontal(|ui| {
                    text_tools(ui, has_text, &mut action);
                    right_panel_actions(ui, &mut action);
                });
            }
        });
    action
}

fn right_panel_actions(ui: &mut Ui, action: &mut Option<Action>) {
    ui.add_space((ui.available_width() - (BTN_MD * 2.0 + SPACE_2)).max(0.0));
    // INTEGRATION(T06B): Desktop 将历史动作改接抽屉，无需修改操作栏。
    if icon_button(ui, "◷", "历史").clicked() {
        *action = Some(Action::History);
    }
    if icon_button(ui, "⚙", "设置").clicked() {
        *action = Some(Action::Settings);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{
        Harness,
        kittest::{NodeT, Queryable},
    };
    #[test]
    fn breakpoints_use_exact_logical_boundaries() {
        assert_eq!(breakpoint_for_width(559.9), Breakpoint::Narrow);
        assert_eq!(breakpoint_for_width(560.0), Breakpoint::Medium);
        assert_eq!(breakpoint_for_width(719.9), Breakpoint::Medium);
        assert_eq!(breakpoint_for_width(720.0), Breakpoint::Wide);
    }

    #[test]
    fn wide_action_bar_has_frozen_height_and_named_icons() {
        let mut harness = Harness::builder()
            .with_size(egui::vec2(800.0, 200.0))
            .allow_missing_glyphs()
            .with_theme(egui::Theme::Light)
            .build_ui_state(
                |ui, height| {
                    crate::theme::apply(ui.ctx());
                    ui.set_style(ui.ctx().global_style());
                    let response = ui
                        .scope(|ui| {
                            action_bar(
                                ui,
                                Breakpoint::Wide,
                                true,
                                true,
                                "截图识别 (Ctrl+Shift+F4)",
                                TranslateControl {
                                    enabled: false,
                                    busy: false,
                                    tooltip: "翻译未配置",
                                },
                            );
                        })
                        .response;
                    *height = response.rect.height();
                },
                0.0,
            );
        harness.run();
        assert_eq!(*harness.state(), BTN_LG + SPACE_5);
        for label in ["历史", "设置"] {
            let rect = harness.get_by_label(label).rect();
            assert!(rect.width() >= BTN_MD && rect.height() == BTN_MD);
        }
        assert_eq!(harness.get_by_label("文字工具").rect().height(), BTN_MD);
        assert!(harness.query_by_label("更多操作").is_none());
        assert!(harness.query_by_label("Ctrl+Shift+F4").is_none());
    }

    #[derive(Default)]
    struct ActionState {
        has_text: bool,
        actions: Vec<Action>,
    }

    fn action_harness(width: f32, has_text: bool) -> Harness<'static, ActionState> {
        Harness::builder()
            .with_size(egui::vec2(width, 200.0))
            .allow_missing_glyphs()
            .with_theme(egui::Theme::Light)
            .build_ui_state(
                move |ui, state: &mut ActionState| {
                    crate::theme::apply(ui.ctx());
                    ui.set_style(ui.ctx().global_style());
                    if let Some(action) = action_bar(
                        ui,
                        breakpoint_for_width(width),
                        true,
                        state.has_text,
                        "截图快捷键：Ctrl+Shift+F4",
                        TranslateControl {
                            enabled: true,
                            busy: false,
                            tooltip: "翻译当前文字（发送至谷歌翻译）",
                        },
                    ) {
                        state.actions.push(action);
                    }
                },
                ActionState {
                    has_text,
                    ..Default::default()
                },
            )
    }

    #[test]
    fn common_actions_and_text_menu_return_original_actions_at_all_widths() {
        for width in [720.0, 600.0, 420.0] {
            let mut h = action_harness(width, true);
            h.run();
            for (label, expected) in [
                (
                    if cfg!(windows) {
                        "截图识别"
                    } else {
                        "截图识别（仅 Windows）"
                    },
                    Action::Capture,
                ),
                ("复制全部", Action::CopyAll),
                ("历史", Action::History),
                ("设置", Action::Settings),
            ] {
                h.get_by_label(label).click();
                h.run();
                assert_eq!(h.state().actions.last(), Some(&expected));
            }
            if tianruo_windows_platform::FILE_DIALOG_SUPPORTED {
                h.get_by_label("选择图片…").click();
                h.run();
                assert_eq!(h.state().actions.last(), Some(&Action::PickImage));
            }
            for (label, expected) in [
                ("合并复制", Action::CopyMerged),
                ("合并断行", Action::Merge),
                ("查找替换", Action::Find),
            ] {
                h.get_by_label("文字工具").click();
                h.run();
                h.get_by_label(label).click();
                h.run();
                assert_eq!(h.state().actions.last(), Some(&expected));
                assert!(h.query_by_label("合并复制").is_none());
            }
        }
    }

    #[test]
    fn text_menu_disables_copy_and_merge_without_text_but_keeps_find_available() {
        for width in [720.0, 600.0, 420.0] {
            let mut h = action_harness(width, false);
            h.run();
            assert!(h.get_by_label("复制全部").accesskit_node().is_disabled());
            h.get_by_label("复制全部").click();
            h.run();
            assert!(h.state().actions.is_empty());
            h.get_by_label("文字工具").click();
            h.run();
            for label in ["合并复制", "合并断行"] {
                if h.query_by_label(label).is_none() {
                    h.get_by_label("文字工具").click();
                    h.run();
                }
                assert!(h.get_by_label(label).accesskit_node().is_disabled());
                h.get_by_label(label).click();
                h.run();
                assert!(h.state().actions.is_empty());
            }
            if h.query_by_label("查找替换").is_none() {
                h.get_by_label("文字工具").click();
                h.run();
            }
            assert!(!h.get_by_label("查找替换").accesskit_node().is_disabled());
            h.get_by_label("查找替换").click();
            h.run();
            assert_eq!(h.state().actions, [Action::Find]);
        }
    }

    #[test]
    fn text_tools_are_reachable_by_keyboard_and_escape_closes_menu() {
        let mut h = action_harness(600.0, true);
        h.run();
        for _ in 0..6 {
            h.key_press(egui::Key::Tab);
            h.run();
            if h.get_by_label("文字工具").is_focused() {
                break;
            }
        }
        assert!(h.get_by_label("文字工具").is_focused());
        h.key_press(egui::Key::Enter);
        h.run();
        h.get_by_label("合并复制");
        h.key_press(egui::Key::Escape);
        h.run();
        assert!(h.query_by_label("合并复制").is_none());
        assert!(h.state().actions.is_empty());
        h.get_by_label("文字工具").click();
        h.run();
        for _ in 0..10 {
            h.key_press(egui::Key::Tab);
            h.run();
            if h.get_by_label("合并复制").is_focused() {
                break;
            }
        }
        assert!(h.get_by_label("合并复制").is_focused());
        h.key_press(egui::Key::Space);
        h.run();
        assert_eq!(h.state().actions, [Action::CopyMerged]);
    }
}
