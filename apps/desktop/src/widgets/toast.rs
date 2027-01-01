//! 最多一条、可确定性测试计时的短提示。
use crate::theme::*;
use eframe::egui;
use std::time::{Duration, Instant};
const LIFETIME: Duration = Duration::from_millis(1800);
/// 短提示语义，图标同时区分状态，避免只依赖颜色。
#[allow(dead_code)] // T04B/T06B/T07B 消费。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Error,
    Warning,
}
/// 独立于业务状态的单条短提示；默认没有消息。
#[allow(dead_code)] // T04B/T06B/T07B 消费。
#[derive(Default)]
pub struct ToastState {
    message: Option<(String, Instant, ToastKind)>,
}
impl ToastState {
    /// 覆盖旧消息，使用信息语义并从当前时间重新计时。
    #[allow(dead_code)] // T04B/T06B/T07B 消费此方法。
    pub fn show(&mut self, text: impl Into<String>) {
        self.show_kind(ToastKind::Info, text);
    }
    /// 覆盖旧消息并指定语义，从当前时间重新计时。
    #[allow(dead_code)] // T04B/T06B/T07B 消费此方法。
    pub fn show_kind(&mut self, kind: ToastKind, text: impl Into<String>) {
        self.show_at(kind, text, Instant::now());
    }
    /// 使用调用方时钟显示，便于无等待测试与统一时钟。
    #[allow(dead_code)] // T04B/T06B/T07B 消费此方法。
    pub fn show_at(&mut self, kind: ToastKind, text: impl Into<String>, now: Instant) {
        self.message = Some((text.into(), now, kind));
    }
    /// 纯查询：第 1800ms 起不可见；早于开始时刻按零耗时处理。
    #[allow(dead_code)] // T04B/T06B/T07B 消费此方法。
    pub fn visible_at(&self, now: Instant) -> Option<&str> {
        self.message
            .as_ref()
            .filter(|(_, start, _)| now.saturating_duration_since(*start) < LIFETIME)
            .map(|(text, _, _)| text.as_str())
    }
    /// 底部居中绘制，并预约剩余时间后的重绘。
    #[allow(dead_code)] // T04B/T06B/T07B 消费此方法。
    pub fn paint(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        if self.visible_at(now).is_none() {
            self.message = None;
            return;
        }
        if let Some((text, start, kind)) = &self.message {
            ctx.request_repaint_after(
                LIFETIME.saturating_sub(now.saturating_duration_since(*start)),
            );
            let (icon, color) = match kind {
                ToastKind::Info => (super::icons::INFO, PRIMARY_300),
                ToastKind::Success => (super::icons::SUCCESS, SUCCESS_BD),
                ToastKind::Error => (super::icons::ERROR, DANGER_BD),
                ToastKind::Warning => (super::icons::WARNING, WARN_BD),
            };
            egui::Area::new(egui::Id::unique("tianruo_toast"))
                .anchor(egui::Align2::CENTER_BOTTOM, [0.0, -EDITOR_LINE_H])
                .order(egui::Order::Foreground)
                .show(ctx, |ui| {
                    egui::Frame::new()
                        .fill(TEXT_PRIMARY)
                        .corner_radius(R_MD)
                        .shadow(SHADOW_TOAST)
                        .inner_margin(egui::Margin::symmetric(SPACE_3 as i8, SPACE_2 as i8))
                        .show(ui, |ui| {
                            ui.spacing_mut().interact_size.y = BTN_LG - SPACE_4;
                            ui.set_min_height(BTN_LG - SPACE_4);
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new(icon).color(color));
                                ui.label(egui::RichText::new(text).color(SURFACE));
                            });
                        });
                });
        }
    }
}
