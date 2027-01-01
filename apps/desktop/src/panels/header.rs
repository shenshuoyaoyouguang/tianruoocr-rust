//! 主窗口头部，只接收视图数据，不读取识别引擎。
use super::action_bar::Breakpoint;
use crate::{
    state::{PillModel, PillStatus},
    theme::*,
    widgets::pill::{PillState, status_pill},
};
use eframe::egui::{self, Ui};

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
            ui.set_min_width(ui.available_width());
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
    let state = match model.status {
        PillStatus::Ready => PillState::Ready,
        PillStatus::Busy => PillState::Busy,
        PillStatus::Loading => PillState::Loading,
        PillStatus::Error => PillState::Error,
        PillStatus::Neutral => PillState::Neutral,
    };
    ui.scope(|ui| {
        // 长详情和显式换行均不能撑高固定头部；完整说明仍由胶囊暴露给提示和无障碍。
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
        status_pill(
            ui,
            state,
            &model.label,
            model.detail.as_deref(),
            breakpoint != Breakpoint::Wide,
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable};

    #[test]
    fn header_has_frozen_height_at_all_breakpoints() {
        for (width, breakpoint) in [
            (720.0, Breakpoint::Wide),
            (600.0, Breakpoint::Medium),
            (420.0, Breakpoint::Narrow),
        ] {
            for (status, label, detail) in [
                (PillStatus::Ready, "就绪", "PP-OCRv6 Small"),
                (
                    PillStatus::Busy,
                    "正在识别…",
                    "PP-OCRv6 均衡 small · 本地 CPU · 自动线程\n正在识别新图片，请稍候…\n已有文本已保留。",
                ),
                (
                    PillStatus::Error,
                    "模型未加载",
                    "PP-OCRv6 均衡 small · 本地 CPU · 2 线程\n已有文本已保留。",
                ),
            ] {
                let mut harness = Harness::builder()
                    .with_size(egui::vec2(width, 200.0))
                    .allow_missing_glyphs()
                    .with_theme(egui::Theme::Light)
                    .build_ui_state(
                        move |ui, geometry| {
                            crate::theme::apply(ui.ctx());
                            ui.set_style(ui.ctx().global_style());
                            let model = PillModel {
                                status,
                                label: label.into(),
                                detail: Some(detail.into()),
                            };
                            let available = ui.available_rect_before_wrap();
                            let rect = ui.scope(|ui| header(ui, &model, breakpoint)).response.rect;
                            *geometry = (rect, available);
                        },
                        (egui::Rect::NOTHING, egui::Rect::NOTHING),
                    );
                harness.run_steps(3);
                let (rect, available) = *harness.state();
                assert_eq!(rect.height(), HEADER_H);
                assert_eq!(rect.x_range(), available.x_range());
                assert!(harness.output().shapes.iter().any(|shape| {
                    matches!(&shape.shape, egui::Shape::Rect(background) if background.fill == SURFACE && background.rect == rect)
                }));
                assert!(harness.output().shapes.iter().any(|shape| {
                    matches!(&shape.shape, egui::Shape::LineSegment { points, stroke } if stroke.color == BORDER
                        && points[0] == egui::pos2(available.left(), rect.bottom() - 0.5)
                        && points[1] == egui::pos2(available.right(), rect.bottom() - 0.5))
                }));
                harness.get_by_label("天若 OCR");
                harness.get_by_label(&format!("{label} {detail}"));
            }
        }
    }
}
