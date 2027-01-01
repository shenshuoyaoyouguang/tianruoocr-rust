//! 与设置共用 480 点模态骨架；窄窗口自适应，标题与底栏固定。
//! 路径与只读对比由此呈现；异步读取和会话应用交给 Desktop。
//! INTEGRATION(T03B/T04B)：应用成功后关闭模态，由 Desktop 短提示反馈。

use super::settings_modal::{footer, modal, padded};
use crate::{legacy_config::Preview, theme::*, widgets};
use eframe::egui;
use tianruo_core::OcrOptions;

/// 绘制结束后由 Desktop 执行的导入操作。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LegacyModalAction {
    Cancel,
    Browse,
    Read,
    Apply,
    PathChanged,
}

/// 展示只读对比，不修改源文件或设置；无有效预览时禁用应用。
pub fn show(
    ctx: &egui::Context,
    path: &mut String,
    preview: &Preview,
    current: OcrOptions,
) -> Option<LegacyModalAction> {
    use LegacyModalAction::*;
    modal(
        ctx,
        "legacy_modal",
        "导入旧版 OCR2 参数",
        Cancel,
        |ui, _, height| {
            let mut action = None;
            egui::ScrollArea::vertical()
                .id_salt("legacy_body")
                .auto_shrink([false, false])
                .min_scrolled_height(SPACE_6)
                .max_height(height)
                .show(ui, |ui| {
                    padded(ui, |ui| {
                        ui.label("只读取 OCR2 检测参数，不修改源文件。应用只影响当前会话。");
                        let label = ui.label("旧版配置文件路径（my.Config）");
                        let input = ui
                            .add(
                                egui::TextEdit::singleline(path)
                                    .desired_width(ui.available_width())
                                    .hint_text("输入旧版 Data/my.Config 的路径"),
                            )
                            .labelled_by(label.id);
                        if input.changed() {
                            action = Some(PathChanged);
                        }
                        if input.lost_focus()
                            && ui.input(|i| i.key_pressed(egui::Key::Enter))
                            && preview.config.is_some()
                            && !input.changed()
                        {
                            action = Some(Apply);
                        }
                        ui.horizontal(|ui| {
                            if widgets::secondary_button(ui, "浏览…").clicked() {
                                action = Some(Browse);
                            }
                            if ui
                                .add_enabled_ui(!path.trim().is_empty(), |ui| {
                                    widgets::secondary_button(ui, "读取并预览")
                                })
                                .inner
                                .clicked()
                            {
                                action = Some(Read);
                            }
                        });
                        if let Some(status) = preview.status
                            && preview.error.as_deref() != Some(status)
                        {
                            ui.label(status);
                        }
                        if let Some(error) = &preview.error {
                            ui.colored_label(DANGER_FG, error);
                        }
                        if action != Some(PathChanged)
                            && let Some(comparison) = preview.comparison(current)
                        {
                            ui.colored_label(
                                SUCCESS_FG,
                                format!(
                                    "已解析 {} 项检测参数",
                                    comparison
                                        .parameters
                                        .iter()
                                        .filter(|row| row.old_value.is_some())
                                        .count()
                                ),
                            );
                            egui::Frame::new()
                                .fill(N25)
                                .stroke(egui::Stroke::new(1.0, BORDER))
                                .corner_radius(R_MD)
                                .inner_margin(SPACE_3)
                                .show(ui, |ui| {
                                    for row in comparison.parameters {
                                        ui.monospace(row.key);
                                        let text = format!(
                                            "旧值：{} → 应用后：{}{}",
                                            row.old_value.as_deref().unwrap_or("未提供"),
                                            row.applied_value,
                                            if row.adjusted_by_limit {
                                                "（已调整为上限）"
                                            } else {
                                                ""
                                            }
                                        );
                                        if row.adjusted_by_limit {
                                            ui.label(
                                                egui::RichText::new(text)
                                                    .color(WARN_FG)
                                                    .background_color(WARN_BG),
                                            );
                                        } else {
                                            ui.label(text);
                                        }
                                    }
                                    if let Some(config) = preview.config
                                        && let (Some(old), Some(limit)) =
                                            (config.det_limit_side_len, config.detection_limit())
                                    {
                                        let text = if old != limit {
                                            format!("检测边长：旧版 {old}，已调整为上限 {limit}")
                                        } else {
                                            format!("检测边长：{limit}")
                                        };
                                        ui.label(egui::RichText::new(text).color(
                                            if old != limit { WARN_FG } else { TEXT_PRIMARY },
                                        ));
                                    }
                                });
                        }
                    })
                });
            footer(ui, |ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_enabled_ui(
                        preview.config.is_some() && action != Some(PathChanged),
                        |ui| {
                            if widgets::primary_button(ui, "应用到当前会话").clicked() {
                                action = Some(Apply);
                            }
                        },
                    );
                    if widgets::secondary_button(ui, "取消").clicked() {
                        action = Some(Cancel);
                    }
                });
            });
            action
        },
    )
}
