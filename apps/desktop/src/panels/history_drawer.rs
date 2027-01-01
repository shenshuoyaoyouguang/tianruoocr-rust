//! 历史抽屉的独立内容，输入切片最新在前，动作索引与输入完全一致。
//!
//! 调用方将宽度限制为 theme::DRAWER_WIDTH（288），并在窗口宽度不足 720 时
//! 改用覆盖层；本模块不改变编辑区几何或 show_history。关闭入口由主窗口提供。
//! 清空确认存于当前 Ui 的临时状态，三秒无操作自动收起，传入 now 可无等待测试。
//! INTEGRATION(T04B)：本模块只返回动作；主界面负责 copy_with_toast、载入后清
//! pending/search、清空回执与 AdjustLimit 打开设置，不在渲染函数操作识别生命周期。

#![allow(dead_code)] // T06B：W3 独立模块阶段尚未接线，接线时移除此临时允许。

use crate::{
    history::{HistoryAction, HistoryEntry, format_duration, format_relative, summarize},
    theme,
    widgets::{self, ButtonKind, ButtonSize},
};
use eframe::egui::{self, RichText};
use std::time::{Duration, Instant};
use tianruo_windows_platform::LocalDateTime;

const CLEAR_CONFIRM_TIMEOUT: Duration = Duration::from_secs(3);
const SUMMARY_CHAR_LIMIT: usize = 80;

/// 在调用方约束好的矩形中绘制抽屉；最多返回一个动作，不修改条目或剪贴板。
/// Load/Copy 的索引就是 entries 下标；调用方应提供最新在前的切片。
pub fn show(
    ui: &mut egui::Ui,
    entries: &[HistoryEntry],
    now: Instant,
    now_local: LocalDateTime,
) -> Option<HistoryAction> {
    let mut action = None;
    let confirm_id = ui.make_persistent_id("history_clear_confirmation");
    let mut confirmation = ui
        .ctx()
        .data_mut(|data| data.get_temp::<Instant>(confirm_id));
    if entries.is_empty()
        || confirmation.is_some_and(|at| now.saturating_duration_since(at) >= CLEAR_CONFIRM_TIMEOUT)
    {
        confirmation = None;
    }

    egui::Frame::new()
        .fill(theme::SURFACE)
        .inner_margin(egui::Margin::same(theme::SPACE_3 as i8))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                if confirmation.is_some() {
                    ui.label(format!("清空全部 {} 条记录？", entries.len()));
                    if small_button(ui, "取消", ButtonKind::Ghost).clicked() {
                        confirmation = None;
                    }
                    if small_button(ui, "清空", ButtonKind::Danger).clicked() {
                        action = Some(HistoryAction::Clear);
                        confirmation = None;
                    }
                } else {
                    ui.label(
                        RichText::new("识别历史")
                            .strong()
                            .color(theme::TEXT_PRIMARY),
                    );
                    ui.label(
                        RichText::new(entries.len().to_string())
                            .monospace()
                            .color(theme::TEXT_TERTIARY),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_enabled_ui(!entries.is_empty(), |ui| {
                            if small_button(ui, "清空历史", ButtonKind::Ghost).clicked() {
                                confirmation = Some(now);
                            }
                        });
                    });
                }
            });
            ui.separator();
            ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("仅本次会话保留")
                            .small()
                            .color(theme::TEXT_TERTIARY),
                    );
                    if small_button(ui, "调整条数", ButtonKind::Ghost).clicked() {
                        action = Some(HistoryAction::AdjustLimit);
                    }
                });
                ui.separator();
                egui::ScrollArea::vertical()
                    .id_salt("history_entries")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                            if entries.is_empty() {
                                ui.label(
                                    RichText::new("还没有识别记录").color(theme::TEXT_SECONDARY),
                                );
                                ui.label(
                                    RichText::new("完成一次截图或拖入图片后会出现在这里")
                                        .small()
                                        .color(theme::TEXT_TERTIARY),
                                );
                            }
                            for (index, entry) in entries.iter().enumerate() {
                                ui.push_id(index, |ui| {
                                    if let Some(next) = entry_card(ui, entry, index, now, now_local)
                                    {
                                        action = Some(next);
                                    }
                                });
                            }
                        });
                    });
            });
        });

    ui.ctx().data_mut(|data| {
        if let Some(at) = confirmation {
            data.insert_temp(confirm_id, at);
        } else {
            data.remove::<Instant>(confirm_id);
        }
    });
    if let Some(at) = confirmation {
        ui.ctx().request_repaint_after(
            CLEAR_CONFIRM_TIMEOUT.saturating_sub(now.saturating_duration_since(at)),
        );
    }
    action
}

fn small_button(ui: &mut egui::Ui, label: &str, kind: ButtonKind) -> egui::Response {
    widgets::button(ui, label, kind, ButtonSize::Sm)
}

fn entry_card(
    ui: &mut egui::Ui,
    entry: &HistoryEntry,
    index: usize,
    now: Instant,
    now_local: LocalDateTime,
) -> Option<HistoryAction> {
    let mut action = None;
    let mut pointer_on_button = false;
    let card = egui::Frame::new()
        .fill(theme::N25)
        .corner_radius(theme::R_SM)
        .inner_margin(egui::Margin::same(theme::SPACE_2 as i8))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            let mut preview = egui::text::LayoutJob::simple(
                summarize(&entry.text, SUMMARY_CHAR_LIMIT),
                egui::TextStyle::Body.resolve(ui.style()),
                theme::TEXT_PRIMARY,
                ui.available_width(),
            );
            preview.wrap.max_rows = 2;
            preview.wrap.break_anywhere = true;
            ui.add(egui::Label::new(preview));
            ui.label(
                RichText::new(format!(
                    "{} · {} 字 · {}",
                    format_relative(now, now_local, entry),
                    entry.metrics.chars,
                    format_duration(entry.metrics.total_ms),
                ))
                .small()
                .color(theme::TEXT_TERTIARY),
            );
            ui.horizontal(|ui| {
                let copy = small_button(ui, "复制", ButtonKind::Ghost);
                let load = small_button(ui, "载入编辑", ButtonKind::Ghost);
                pointer_on_button = ui
                    .ctx()
                    .pointer_hover_pos()
                    .is_some_and(|pos| copy.rect.contains(pos) || load.rect.contains(pos));
                if copy.clicked() {
                    action = Some(HistoryAction::Copy(index));
                }
                if load.clicked() {
                    action = Some(HistoryAction::Load(index));
                }
            });
        });
    // 整卡仅观察鼠标释放，不叠加热区抢走内部按钮；键盘使用有名称的“载入编辑”。
    if action.is_none()
        && !pointer_on_button
        && ui.is_enabled()
        && ui.rect_contains_pointer(card.response.rect)
        && ui.ctx().input(|input| {
            input.pointer.button_clicked(egui::PointerButton::Primary)
                && input
                    .pointer
                    .interact_pos()
                    .is_some_and(|pos| card.response.rect.contains(pos))
        })
    {
        action = Some(HistoryAction::Load(index));
    }
    action
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{
        Harness,
        kittest::{NodeT, Queryable},
    };
    use std::sync::Arc;
    use tianruo_core::OcrMetrics;

    struct DrawerState {
        entries: Vec<HistoryEntry>,
        now: Instant,
        local: LocalDateTime,
        actions: Vec<HistoryAction>,
    }

    fn state(count: usize) -> DrawerState {
        let now = Instant::now();
        let local = LocalDateTime {
            year: 2027,
            month: 1,
            day: 1,
            hour: 9,
            minute: 5,
        };
        DrawerState {
            entries: (0..count)
                .map(|i| HistoryEntry {
                    text: Arc::from(format!("历史条目{i}")),
                    metrics: OcrMetrics {
                        chars: 5 + i,
                        total_ms: 720 + 1000 * i as u64,
                        ..OcrMetrics::default()
                    },
                    at: now,
                    local,
                })
                .collect(),
            now,
            local,
            actions: Vec::new(),
        }
    }

    fn harness(count: usize) -> Harness<'static, DrawerState> {
        Harness::builder()
            .with_size(egui::vec2(theme::DRAWER_WIDTH, 520.0))
            .allow_missing_glyphs()
            .build_ui_state(
                |ui, state: &mut DrawerState| {
                    theme::apply(ui.ctx());
                    if let Some(action) = show(ui, &state.entries, state.now, state.local) {
                        if action == HistoryAction::Clear {
                            state.entries.clear();
                        }
                        state.actions.push(action);
                    }
                },
                state(count),
            )
    }

    #[test]
    fn drawer_shows_metrics_and_returns_matching_display_indices() {
        let mut h = harness(2);
        h.get_by_label("识别历史");
        h.get_by_label("历史条目0");
        h.get_by_label("历史条目1");
        h.get_by_label("刚刚 · 5 字 · 0.72 s");
        h.get_by_label("刚刚 · 6 字 · 1.72 s");
        h.get_all_by_label("复制").nth(1).unwrap().click();
        h.run();
        assert_eq!(h.state().actions, [HistoryAction::Copy(1)]);
        h.get_all_by_label("载入编辑").next().unwrap().click();
        h.run();
        assert_eq!(
            h.state().actions,
            [HistoryAction::Copy(1), HistoryAction::Load(0)]
        );
        h.get_by_label("历史条目1").click();
        h.run();
        assert_eq!(h.state().actions.last(), Some(&HistoryAction::Load(1)));
    }

    #[test]
    fn drawer_clear_requires_confirmation_and_updates_empty_state() {
        let mut h = harness(1);
        h.get_by_label("清空历史").click();
        h.run();
        assert!(h.state().actions.is_empty());
        h.get_by_label("清空全部 1 条记录？");
        h.get_by_label("取消").click();
        h.run();
        assert_eq!(h.state().entries.len(), 1);
        h.get_by_label("清空历史").click();
        h.run();
        h.get_by_label("清空").click();
        h.run();
        assert_eq!(h.state().actions, [HistoryAction::Clear]);
        h.get_by_label("还没有识别记录");
        assert!(h.get_by_label("清空历史").accesskit_node().is_disabled());
        assert!(h.query_by_label("复制").is_none());
    }

    #[test]
    fn drawer_clear_confirmation_expires_at_three_seconds_without_sleep() {
        let mut h = harness(1);
        h.get_by_label("清空历史").click();
        h.run();
        h.state_mut().now += Duration::from_millis(2999);
        h.run();
        h.get_by_label("取消");
        h.state_mut().now += Duration::from_millis(1);
        h.run();
        assert!(h.query_by_label("取消").is_none());
        assert!(h.state().actions.is_empty());
        assert_eq!(h.state().entries.len(), 1);
        h.get_by_label("清空历史");
    }

    #[test]
    fn empty_drawer_exposes_adjust_limit_and_session_notice() {
        let mut h = harness(0);
        h.get_by_label("仅本次会话保留");
        h.get_by_label("还没有识别记录");
        h.get_by_label("调整条数").click();
        h.run();
        assert_eq!(h.state().actions, [HistoryAction::AdjustLimit]);
        assert!(h.get_by_label("清空历史").accesskit_node().is_disabled());
    }

    #[test]
    fn disabled_drawer_ignores_buttons_and_card_clicks() {
        let mut h = Harness::builder()
            .with_size(egui::vec2(theme::DRAWER_WIDTH, 520.0))
            .allow_missing_glyphs()
            .build_ui_state(
                |ui, state: &mut DrawerState| {
                    theme::apply(ui.ctx());
                    ui.add_enabled_ui(false, |ui| {
                        if let Some(action) = show(ui, &state.entries, state.now, state.local) {
                            state.actions.push(action);
                        }
                    });
                },
                state(1),
            );
        for label in ["复制", "载入编辑", "历史条目0", "调整条数", "清空历史"] {
            h.get_by_label(label).click();
            h.run();
            assert!(h.state().actions.is_empty(), "禁用时仍触发了{label}");
        }
    }

    #[test]
    fn long_preview_stays_within_two_lines_and_drawer_width() {
        let mut h = harness(1);
        h.state_mut().entries[0].text = Arc::from("中文识别测试".repeat(100));
        h.run();
        let label = summarize(&h.state().entries[0].text, SUMMARY_CHAR_LIMIT);
        let preview = h.get_by_label(&label);
        assert!(preview.rect().width() <= theme::DRAWER_WIDTH);
        assert!(preview.rect().height() <= theme::EDITOR_LINE_H * 2.0);
        for label in ["复制", "载入编辑", "调整条数"] {
            let rect = h.get_by_label(label).rect();
            assert!(rect.left() >= 0.0 && rect.right() <= theme::DRAWER_WIDTH);
        }
    }
}
