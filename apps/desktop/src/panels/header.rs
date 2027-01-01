//! 主窗口头部与过渡反馈区，只接收视图数据，不读取识别引擎。
use super::action_bar::{Action, Breakpoint};
use crate::{
    state::{PillModel, PillStatus},
    theme::*,
    widgets::{
        button::ghost_button,
        pill::{PillState, status_pill},
    },
};
use eframe::egui::{self, Ui};
use std::path::Path;

/// 品牌与状态的固定高度头部；中窄屏隐藏模型详情。
pub fn header(ui: &mut Ui, model: &PillModel, breakpoint: Breakpoint) {
    let content_height = BTN_SM - SPACE_1 / 2.0;
    let response = egui::Frame::new()
        .fill(SURFACE)
        .inner_margin(egui::Margin::symmetric(
            SPACE_4 as i8,
            ((HEADER_H - content_height) / 2.0) as i8,
        ))
        .show(ui, |ui| {
            ui.spacing_mut().interact_size.y = content_height;
            ui.set_min_height(content_height);
            ui.horizontal(|ui| {
                let brand_size = SPACE_6 - SPACE_1 / 2.0;
                let (rect, _) =
                    ui.allocate_exact_size(egui::Vec2::splat(brand_size), egui::Sense::hover());
                ui.painter().rect_filled(rect, R_SM, PRIMARY_600);
                let inset = rect.shrink(SPACE_1);
                ui.painter().rect_stroke(
                    inset,
                    R_XS,
                    egui::Stroke::new(1.0, SURFACE),
                    egui::StrokeKind::Inside,
                );
                ui.painter().hline(
                    inset.x_range(),
                    inset.center().y,
                    egui::Stroke::new(1.0, SURFACE),
                );
                ui.label(egui::RichText::new("天若 OCR").strong().color(TEXT_PRIMARY));
                // 胶囊内部有自己的水平行，使用纵向容器避免继承外层居中布局后撑高。
                ui.vertical(|ui| status_slot(ui, model, breakpoint));
            });
        })
        .response;
    ui.painter().hline(
        response.rect.x_range(),
        response.rect.bottom() - 0.5,
        egui::Stroke::new(1.0, BORDER),
    );
}

/// 唯一状态绘制入口；引擎阶段到视图数据的转换由调用方负责。
fn status_slot(ui: &mut Ui, model: &PillModel, breakpoint: Breakpoint) {
    // INTEGRATION(T04B): 直接传入统一 FeedbackModel.pill，不需要改动本槽位。
    let state = match model.status {
        PillStatus::Ready => PillState::Ready,
        PillStatus::Busy => PillState::Busy,
        PillStatus::Loading => PillState::Loading,
        PillStatus::Error => PillState::Error,
        PillStatus::Neutral => PillState::Neutral,
    };
    status_pill(
        ui,
        state,
        &model.label,
        model.detail.as_deref(),
        breakpoint != Breakpoint::Wide,
    );
}

/// 旧反馈所需的只读数据，避免面板依赖 Desktop 或旧引擎阶段。
pub struct Placeholder<'a> {
    pub queued_path: Option<&'a Path>,
    pub show_retry: bool,
    pub capture_available: bool,
    pub warnings: &'a [String],
    pub error: Option<&'a str>,
}

/// 兼容现有警告、错误和重试入口；反馈内部由 T04B 在下一波替换。
pub fn feedback_placeholder(ui: &mut Ui, model: Placeholder<'_>) -> Option<Action> {
    // INTEGRATION(T04B): 将整个占位调用替换为 panels::feedback::area。
    let mut action = None;
    egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(SPACE_4 as i8, 0))
        .show(ui, |ui| {
            if let Some(path) = model.queued_path {
                ui.label(format!("等待识别：{}", path.display()));
            }
            if model.show_retry && ghost_button(ui, "重试加载模型").clicked() {
                action = Some(Action::RetryLoad);
            }
            if cfg!(windows) && !model.capture_available {
                ui.colored_label(
                    WARN_FG,
                    "当前进程未处于 Per-Monitor V2 DPI 模式，截图已禁用",
                );
            }
            for warning in model.warnings {
                ui.colored_label(WARN_FG, warning);
            }
            if let Some(error) = model.error {
                ui.colored_label(DANGER_FG, error);
            }
        });
    action
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable};

    #[test]
    fn header_has_frozen_height_at_all_breakpoints() {
        for breakpoint in [Breakpoint::Wide, Breakpoint::Medium, Breakpoint::Narrow] {
            let mut harness = Harness::builder()
                .allow_missing_glyphs()
                .with_theme(egui::Theme::Light)
                .build_ui_state(
                    move |ui, height| {
                        crate::theme::apply(ui.ctx());
                        ui.set_style(ui.ctx().global_style());
                        let model = PillModel {
                            status: PillStatus::Ready,
                            label: "就绪".into(),
                            detail: Some("PP-OCRv6 Small".into()),
                        };
                        *height = ui
                            .scope(|ui| header(ui, &model, breakpoint))
                            .response
                            .rect
                            .height();
                    },
                    0.0,
                );
            harness.run();
            assert_eq!(*harness.state(), HEADER_H);
            harness.get_by_label("天若 OCR");
            harness.get_by_label("就绪 PP-OCRv6 Small");
        }
    }
}
