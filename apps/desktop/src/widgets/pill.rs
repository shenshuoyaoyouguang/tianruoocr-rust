//! 五种引擎状态的纯展示胶囊。
use crate::theme::*;
use eframe::egui::{self, Response, Stroke, Ui};
/// 就绪、工作中、加载中、错误与不可用。
#[allow(dead_code)] // T04B 消费。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PillState {
    Ready,
    Busy,
    Loading,
    Error,
    Neutral,
}
/// 高 26 的状态胶囊；紧凑模式隐藏 detail，但完整信息保留在名称与说明中。
#[allow(dead_code)] // T04B 消费。
pub fn status_pill(
    ui: &mut Ui,
    state: PillState,
    label: &str,
    detail: Option<&str>,
    compact: bool,
) -> Response {
    let (fg, bg, bd) = match state {
        PillState::Ready => (SUCCESS_FG, SUCCESS_BG, SUCCESS_BD),
        PillState::Busy => (INFO_FG, INFO_BG, INFO_BD),
        PillState::Loading => (WARN_FG, WARN_BG, WARN_BD),
        PillState::Error => (DANGER_FG, DANGER_BG, DANGER_BD),
        PillState::Neutral => (TEXT_TERTIARY, N100, BORDER),
    };
    let response = egui::Frame::new()
        .fill(bg)
        .stroke(Stroke::new(1.0, bd))
        .corner_radius(13)
        .inner_margin(egui::Margin::symmetric(10, 3))
        .show(ui, |ui| {
            ui.spacing_mut().interact_size.y = 0.0;
            ui.set_min_height(SPACE_4 + 2.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = SPACE_1;
                if matches!(state, PillState::Busy | PillState::Loading) {
                    ui.add(egui::Spinner::new().size(11.0).color(fg));
                } else {
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(6.0, 6.0), egui::Sense::hover());
                    ui.painter().circle_filled(rect.center(), 3.0, fg);
                }
                ui.label(egui::RichText::new(label).small().color(fg));
                if !compact && let Some(detail) = detail {
                    ui.label(egui::RichText::new(detail).monospace().small().color(fg));
                }
            });
        })
        .response;
    let name = detail.map_or_else(|| label.to_owned(), |d| format!("{label} {d}"));
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, ui.is_enabled(), &name));
    super::tooltip::tooltip(response, &name)
}
