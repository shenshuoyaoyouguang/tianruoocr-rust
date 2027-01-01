//! 主窗口操作栏：宽屏平铺结果操作，中窄屏将结果操作收进更多菜单。
use crate::{theme::*, widgets::button::*, widgets::kbd::kbd};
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
    Import,
    RetryLoad,
}

/// 截图按钮保持固定名称，快捷键由独立键帽展示。
pub fn capture_button(ui: &mut Ui, enabled: bool) -> bool {
    let label = if cfg!(windows) {
        "截图识别"
    } else {
        "截图识别（仅 Windows）"
    };
    ui.add_enabled_ui(enabled, |ui| primary_button(ui, label))
        .inner
        .clicked()
}

fn result_actions(ui: &mut Ui, has_text: bool, include_copy: bool, action: &mut Option<Action>) {
    for (label, value) in [
        ("复制全部", Action::CopyAll),
        ("合并复制", Action::CopyMerged),
        ("合并断行", Action::Merge),
    ] {
        if value == Action::CopyAll && !include_copy {
            continue;
        }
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
}

/// 渲染主操作、结果操作和面板开关；中窄屏都将结果操作收进更多菜单。
pub fn action_bar(
    ui: &mut Ui,
    breakpoint: Breakpoint,
    can_capture: bool,
    has_text: bool,
    capture_tooltip: &str,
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
                if breakpoint == Breakpoint::Wide {
                    kbd(ui, "Ctrl+Shift+F4");
                    result_actions(ui, has_text, true, &mut action);
                }
                let more = icon_button(ui, "⋯", "更多操作");
                egui::Popup::menu(&more).show(|ui| {
                    if breakpoint != Breakpoint::Wide {
                        result_actions(ui, has_text, breakpoint != Breakpoint::Narrow, &mut action);
                    }
                    // INTEGRATION(T07B): 合入设置模态后把此过渡入口移到设置高级区。
                    if ghost_button(ui, "导入旧版参数").clicked() {
                        action = Some(Action::Import);
                    }
                    if action.is_some() {
                        ui.close();
                    }
                });
                if breakpoint != Breakpoint::Narrow {
                    panel_actions(ui, &mut action);
                }
            });
            if breakpoint == Breakpoint::Narrow {
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled_ui(has_text, |ui| ghost_button(ui, "复制全部"))
                        .inner
                        .clicked()
                    {
                        action = Some(Action::CopyAll);
                    }
                    panel_actions(ui, &mut action);
                });
            }
        });
    action
}

fn panel_actions(ui: &mut Ui, action: &mut Option<Action>) {
    // INTEGRATION(T06B): Desktop 将历史动作改接抽屉，无需修改操作栏。
    if icon_button(ui, "◷", "历史").clicked() {
        *action = Some(Action::History);
    }
    // INTEGRATION(T07B): Desktop 将设置动作改接 open_settings。
    if icon_button(ui, "⚙", "设置").clicked() {
        *action = Some(Action::Settings);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable};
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
                            );
                        })
                        .response;
                    *height = response.rect.height();
                },
                0.0,
            );
        harness.run();
        assert_eq!(*harness.state(), BTN_LG + SPACE_5);
        for label in ["历史", "设置", "更多操作"] {
            let rect = harness.get_by_label(label).rect();
            assert!(rect.width() >= BTN_MD && rect.height() == BTN_MD);
        }
    }
}
