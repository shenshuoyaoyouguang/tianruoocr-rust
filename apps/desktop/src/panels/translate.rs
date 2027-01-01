//! 编辑卡片内的译文区：翻译中显示进度与取消，完成后逐行对照原文与译文。
//!
//! 只在 `Translating` / `Ready` 状态出现；失败与取消由反馈横幅表达，不在此重复。

use crate::{Desktop, TranslateState, panels::action_bar::Action, theme::*, widgets};
use eframe::egui::{self, Align, Layout, Ui};

/// 将逐行译文合并为复制用文本：空行保留为换行，与原行号一一对应。
pub(crate) fn plain_text(lines: &[Option<String>]) -> String {
    lines
        .iter()
        .map(|line| line.as_deref().unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n")
}

/// 绘制译文区并回传按钮动作；没有可显示状态时返回 `None` 且不占用空间。
pub(crate) fn section(ui: &mut Ui, app: &Desktop) -> Option<Action> {
    if matches!(
        app.translate_state,
        TranslateState::Idle | TranslateState::Failed { .. }
    ) {
        return None;
    }
    let mut action = None;
    egui::Frame::new()
        .fill(N25)
        .corner_radius(R_SM)
        .inner_margin(egui::Margin::symmetric(SPACE_3 as i8, SPACE_2 as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            match &app.translate_state {
                TranslateState::Idle | TranslateState::Failed { .. } => {}
                TranslateState::Translating { .. } => {
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new("译文 · 正在翻译…")
                                .small()
                                .strong()
                                .color(TEXT_SECONDARY),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if widgets::button(
                                ui,
                                "取消翻译",
                                widgets::ButtonKind::Ghost,
                                widgets::ButtonSize::Sm,
                            )
                            .clicked()
                            {
                                action = Some(Action::CancelTranslate);
                            }
                        });
                    });
                }
                TranslateState::Ready {
                    snapshot,
                    lines,
                    to,
                } => {
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(format!(
                                "译文 · {} → {}",
                                app.settings.translate_provider.label(),
                                to.label()
                            ))
                            .small()
                            .strong()
                            .color(TEXT_SECONDARY),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if widgets::button(
                                ui,
                                "重新翻译",
                                widgets::ButtonKind::Ghost,
                                widgets::ButtonSize::Sm,
                            )
                            .clicked()
                            {
                                action = Some(Action::Retranslate);
                            }
                            if widgets::button(
                                ui,
                                "复制译文",
                                widgets::ButtonKind::Ghost,
                                widgets::ButtonSize::Sm,
                            )
                            .clicked()
                            {
                                action = Some(Action::CopyTranslation);
                            }
                        });
                    });
                    egui::ScrollArea::vertical()
                        .id_salt("translate_result")
                        .max_height(BTN_LG * 5.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            let sources = snapshot.split('\n').collect::<Vec<_>>();
                            for (index, translation) in lines.iter().enumerate() {
                                let source = sources.get(index).copied().unwrap_or("");
                                match translation {
                                    Some(target) => {
                                        ui.label(
                                            egui::RichText::new(source.trim())
                                                .small()
                                                .color(TEXT_TERTIARY),
                                        );
                                        ui.label(egui::RichText::new(target).color(TEXT_PRIMARY));
                                        ui.add_space(SPACE_1);
                                    }
                                    None => {
                                        // 空行保留间距，与原文行号对齐。
                                        ui.add_space(SPACE_2);
                                    }
                                }
                            }
                        });
                }
            }
        });
    action
}
