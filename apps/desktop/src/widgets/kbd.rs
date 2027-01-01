//! 快捷键键帽。
use crate::theme::*;
use eframe::egui::{self, Response, Stroke, Ui};
/// 绘制等宽键帽并暴露按键文本；尺寸随主题等宽字体度量。
#[allow(dead_code)] // T03B 消费。
pub fn kbd(ui: &mut Ui, keys: &str) -> Response {
    let font = egui::FontId::monospace(egui::TextStyle::Small.resolve(ui.style()).size - 1.0);
    egui::Frame::new()
        .fill(N100)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(R_XS)
        .inner_margin(egui::Margin::symmetric(SPACE_1 as i8, 0))
        .show(ui, |ui| {
            ui.label(
                egui::RichText::new(keys)
                    .font(font)
                    .line_height(Some(SPACE_4))
                    .color(TEXT_SECONDARY),
            )
        })
        .inner
}
