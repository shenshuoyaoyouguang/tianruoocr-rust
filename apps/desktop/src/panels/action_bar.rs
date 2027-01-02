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
/// 图片直接拖入窗口，不再有选择图片入口；翻译只有「翻译/取消翻译/重新翻译」一个动作。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Capture,
    CopyAll,
    CopyMerged,
    Merge,
    Find,
    History,
    Settings,
    Translate,
    CancelTranslate,
    CopyTranslation,
    /// 从对照视图返回原文编辑。
    EditOriginal,
    /// 从文件选择器启动表格识别。
    RecognizeTable,
    /// 切换拖入图片时使用的识别模式。
    ToggleTableMode,
    /// 导出最近一次成功的表格结果。
    ExportTable,
}

/// 操作栏翻译按钮的文案、可用性与悬停说明，由 Desktop 按译文状态计算后传入。
#[derive(Clone, Copy, Debug)]
pub struct TranslateControl<'a> {
    /// 按钮文案：空闲「翻译」、翻译中「取消翻译」、完成/失败后「重新翻译」。
    pub label: &'a str,
    /// 空闲/重试状态下是否可用；翻译中忽略此值，按钮始终可点以取消。
    pub enabled: bool,
    /// 是否正在翻译；为 true 时按钮可点并返回 `Action::CancelTranslate`。
    pub busy: bool,
    /// 悬停说明；禁用时作为不可用原因显示。
    pub tooltip: &'a str,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct TableControls {
    pub mode: bool,
    pub has_result: bool,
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

fn table_tools(ui: &mut Ui, table_mode: bool, action: &mut Option<Action>) {
    let tools = ghost_button(ui, "表格工具");
    egui::Popup::menu(&tools).show(|ui| {
        if ghost_button(ui, "选择图片识别表格…").clicked() {
            *action = Some(Action::RecognizeTable);
        }
        if ghost_button(
            ui,
            if table_mode {
                "关闭表格拖入模式"
            } else {
                "开启表格拖入模式"
            },
        )
        .clicked()
        {
            *action = Some(Action::ToggleTableMode);
        }
        if action.is_some() {
            ui.close();
        }
    });
}

/// 翻译入口：次要按钮样式与原「选择图片…」一致，固定排在截图识别之后。
/// 翻译中始终可点并返回取消动作；禁用时只通过悬停说明原因。
fn translate_button(ui: &mut Ui, translate: TranslateControl<'_>, action: &mut Option<Action>) {
    let clickable = translate.busy || translate.enabled;
    let response = ui
        .add_enabled_ui(clickable, |ui| secondary_button(ui, translate.label))
        .inner;
    let response = match (clickable, translate.tooltip.is_empty()) {
        (_, true) => response,
        (true, false) => response.on_hover_text(translate.tooltip),
        (false, false) => response.on_disabled_hover_text(translate.tooltip),
    };
    if response.clicked() {
        *action = Some(if translate.busy {
            Action::CancelTranslate
        } else {
            Action::Translate
        });
    }
}

/// 宽、中布局一排；窄布局两排。按钮尺寸不变，快捷键只在截图按钮悬停时显示。
/// 翻译入口排在第二位（截图识别之后），操作栏不再有其他翻译/取消/重试按钮。
pub fn action_bar(
    ui: &mut Ui,
    breakpoint: Breakpoint,
    can_capture: bool,
    has_text: bool,
    table: TableControls,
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
                translate_button(ui, translate, &mut action);
                if breakpoint != Breakpoint::Narrow {
                    table_tools(ui, table.mode, &mut action);
                    export_table_button(ui, table.has_result, &mut action);
                }
                if ui
                    .add_enabled_ui(has_text, |ui| ghost_button(ui, "复制全部"))
                    .inner
                    .clicked()
                {
                    action = Some(Action::CopyAll);
                }
                if breakpoint != Breakpoint::Narrow {
                    text_tools(ui, has_text, &mut action);
                    right_panel_actions(ui, &mut action);
                }
            });
            if breakpoint == Breakpoint::Narrow {
                ui.horizontal(|ui| {
                    table_tools(ui, table.mode, &mut action);
                    export_table_button(ui, table.has_result, &mut action);
                    text_tools(ui, has_text, &mut action);
                    right_panel_actions(ui, &mut action);
                });
            }
        });
    action
}

fn export_table_button(ui: &mut Ui, has_table: bool, action: &mut Option<Action>) {
    if ui
        .add_enabled_ui(has_table, |ui| ghost_button(ui, "导出 Excel…"))
        .inner
        .clicked()
    {
        *action = Some(Action::ExportTable);
    }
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
    const CAPTURE_LABEL: &str = if cfg!(windows) {
        "截图识别"
    } else {
        "截图识别（仅 Windows）"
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
                                TableControls::default(),
                                "截图识别 (Ctrl+Shift+F4)",
                                TranslateControl {
                                    label: "翻译",
                                    enabled: true,
                                    busy: false,
                                    tooltip: "翻译当前文本",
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
        // 翻译替换原「选择图片…」，固定排在截图识别之后、复制全部之前。
        for label in [
            CAPTURE_LABEL,
            "翻译",
            "复制全部",
            "文字工具",
            "表格工具",
            "历史",
            "设置",
        ] {
            harness.get_by_label(label);
        }
        assert!(harness.query_by_label("选择图片…").is_none());
        let capture = harness.get_by_label(CAPTURE_LABEL).rect();
        let translate = harness.get_by_label("翻译").rect();
        let copy = harness.get_by_label("复制全部").rect();
        assert_eq!(translate.height(), BTN_MD);
        assert!(capture.max.x <= translate.min.x);
        assert!(translate.max.x <= copy.min.x);
    }

    struct ActionState {
        has_text: bool,
        table_mode: bool,
        has_table: bool,
        label: &'static str,
        enabled: bool,
        busy: bool,
        tooltip: &'static str,
        actions: Vec<Action>,
    }

    fn idle_state(has_text: bool) -> ActionState {
        ActionState {
            has_text,
            table_mode: false,
            has_table: false,
            label: "翻译",
            enabled: true,
            busy: false,
            tooltip: "翻译当前文本",
            actions: Vec::new(),
        }
    }

    fn action_harness(width: f32, initial: ActionState) -> Harness<'static, ActionState> {
        Harness::builder()
            .with_size(egui::vec2(width, 200.0))
            .allow_missing_glyphs()
            .with_theme(egui::Theme::Light)
            .build_ui_state(
                move |ui, state: &mut ActionState| {
                    crate::theme::apply(ui.ctx());
                    ui.set_style(ui.ctx().global_style());
                    let translate = TranslateControl {
                        label: state.label,
                        enabled: state.enabled,
                        busy: state.busy,
                        tooltip: state.tooltip,
                    };
                    if let Some(action) = action_bar(
                        ui,
                        breakpoint_for_width(width),
                        true,
                        state.has_text,
                        TableControls {
                            mode: state.table_mode,
                            has_result: state.has_table,
                        },
                        "截图快捷键：Ctrl+Shift+F4",
                        translate,
                    ) {
                        state.actions.push(action);
                    }
                },
                initial,
            )
    }

    #[test]
    fn common_actions_and_text_menu_return_original_actions_at_all_widths() {
        for width in [720.0, 600.0, 420.0] {
            let mut h = action_harness(width, idle_state(true));
            h.run();
            assert!(h.query_by_label("选择图片…").is_none());
            for (label, expected) in [
                (CAPTURE_LABEL, Action::Capture),
                ("翻译", Action::Translate),
                ("复制全部", Action::CopyAll),
                ("历史", Action::History),
                ("设置", Action::Settings),
            ] {
                h.get_by_label(label).click();
                h.run();
                assert_eq!(h.state().actions.last(), Some(&expected));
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
    fn table_menu_routes_import_mode_and_export_actions() {
        let mut h = action_harness(720.0, idle_state(false));
        h.run();
        h.get_by_label("表格工具").click();
        h.run();
        h.get_by_label("选择图片识别表格…").click();
        h.run();
        assert_eq!(h.state().actions.last(), Some(&Action::RecognizeTable));

        h.get_by_label("表格工具").click();
        h.run();
        h.get_by_label("开启表格拖入模式").click();
        h.run();
        assert_eq!(h.state().actions.last(), Some(&Action::ToggleTableMode));

        h.state_mut().table_mode = true;
        h.state_mut().has_table = true;
        h.get_by_label("表格工具").click();
        h.run();
        h.get_by_label("关闭表格拖入模式");
        h.get_by_label("导出 Excel…").click();
        h.run();
        assert_eq!(h.state().actions.last(), Some(&Action::ExportTable));
    }

    #[test]
    fn translate_button_follows_control_state_and_stays_second_at_all_widths() {
        for width in [720.0, 600.0, 420.0] {
            // 空闲：次要按钮样式，点击发起翻译；窄布局仍在第一排、紧挨截图识别。
            let mut h = action_harness(width, idle_state(true));
            h.run();
            let capture = h.get_by_label(CAPTURE_LABEL).rect();
            let translate = h.get_by_label("翻译").rect();
            let copy = h.get_by_label("复制全部").rect();
            assert_eq!(translate.height(), BTN_MD);
            assert!(capture.max.x <= translate.min.x);
            assert!(translate.max.x <= copy.min.x);
            // 与「复制全部」同处第一排：主按钮高 36、次按钮高 32，允许 4 点内的居中差异。
            assert!((translate.center().y - copy.center().y).abs() <= 4.0);
            if breakpoint_for_width(width) == Breakpoint::Narrow {
                assert!(translate.max.y <= h.get_by_label("文字工具").rect().min.y);
            }
            assert!(!h.get_by_label("翻译").accesskit_node().is_disabled());
            h.get_by_label("翻译").click();
            h.run();
            assert_eq!(h.state().actions, [Action::Translate]);

            // 翻译中：标签为取消翻译，忽略 enabled=false 始终可点并返回取消动作。
            let mut h = action_harness(
                width,
                ActionState {
                    label: "取消翻译",
                    enabled: false,
                    busy: true,
                    tooltip: "正在翻译，点击取消",
                    ..idle_state(true)
                },
            );
            h.run();
            let cancel = h.get_by_label("取消翻译");
            assert!(!cancel.accesskit_node().is_disabled());
            assert!(
                (cancel.rect().center().y - h.get_by_label("复制全部").rect().center().y).abs()
                    <= 4.0
            );
            h.get_by_label("取消翻译").click();
            h.run();
            assert_eq!(h.state().actions, [Action::CancelTranslate]);

            // 完成/失败后重试：标签为重新翻译，点击仍走翻译动作。
            let mut h = action_harness(
                width,
                ActionState {
                    label: "重新翻译",
                    ..idle_state(true)
                },
            );
            h.run();
            h.get_by_label("重新翻译").click();
            h.run();
            assert_eq!(h.state().actions, [Action::Translate]);

            // 禁用：不可点且不产生动作，悬停说明用于解释缺失项。
            let mut h = action_harness(
                width,
                ActionState {
                    enabled: false,
                    tooltip: "未配置翻译服务或没有可翻译的文字",
                    ..idle_state(true)
                },
            );
            h.run();
            assert!(h.get_by_label("翻译").accesskit_node().is_disabled());
            h.get_by_label("翻译").click();
            h.run();
            assert!(h.state().actions.is_empty());
        }
    }

    #[test]
    fn translate_button_is_reachable_by_keyboard() {
        let mut h = action_harness(
            600.0,
            ActionState {
                label: "取消翻译",
                enabled: false,
                busy: true,
                tooltip: "正在翻译，点击取消",
                ..idle_state(true)
            },
        );
        h.run();
        for _ in 0..4 {
            h.key_press(egui::Key::Tab);
            h.run();
            if h.get_by_label("取消翻译").is_focused() {
                break;
            }
        }
        assert!(h.get_by_label("取消翻译").is_focused());
        h.key_press(egui::Key::Enter);
        h.run();
        assert_eq!(h.state().actions, [Action::CancelTranslate]);
    }

    #[test]
    fn text_menu_disables_copy_and_merge_without_text_but_keeps_find_available() {
        for width in [720.0, 600.0, 420.0] {
            let mut h = action_harness(width, idle_state(false));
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
        let mut h = action_harness(600.0, idle_state(true));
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
