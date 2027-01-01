//! 统一悬停说明。
use eframe::egui::{Response, RichText};
/// 为响应附加 400ms 延迟的说明，返回原响应以便继续检查点击。
#[allow(dead_code)] // T03B/T07B 消费。
pub fn tooltip(response: Response, text: &str) -> Response {
    response.ctx.global_style_mut(|style| {
        style.interaction.tooltip_delay = 0.4;
        style.interaction.tooltip_grace_time = 0.0;
    });
    response.on_hover_ui(|ui| {
        ui.label(RichText::new(text).color(crate::theme::TEXT_PRIMARY));
    })
}
