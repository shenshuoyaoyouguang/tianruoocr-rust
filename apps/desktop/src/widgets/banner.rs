//! 有界宽度的语义提示条。
use crate::theme::*;
use eframe::egui::{self, Stroke, Ui};
/// 提示条的成功、警告、危险与信息语义。
#[allow(dead_code)] // T04B/T07B 消费。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BannerKind {
    Success,
    Warning,
    Danger,
    Info,
}
/// 操作文案及是否为主要操作。
#[allow(dead_code)] // T04B/T07B 消费。
pub struct BannerAction<'a> {
    /// 按钮可见文案和无障碍名称。
    pub label: &'a str,
    /// 为 true 时使用主按钮样式，否则为次要按钮。
    pub primary: bool,
}
/// 提示条内容；路径在独立滚动区内展示，父级宽度不会被长路径撑大。
#[allow(dead_code)] // T04B/T07B 消费。
pub struct AlertBanner<'a> {
    /// 控制图标和语义配色。
    pub kind: BannerKind,
    /// 可选的加粗标题。
    pub title: Option<&'a str>,
    /// 自动换行的正文。
    pub body: &'a str,
    /// 等宽路径列表，最多展示约四行后滚动。
    pub mono_paths: &'a [String],
    /// 按顺序绘制的操作；返回值中的索引与此切片一致。
    pub actions: &'a [BannerAction<'a>],
    /// 是否显示名称为“关闭提示”的图标按钮。
    pub dismissible: bool,
}
/// 本帧的操作结果；索引对应传入 actions 的顺序。
#[allow(dead_code)] // T04B/T07B 消费。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BannerOutcome {
    None,
    Action(usize),
    Dismissed,
}
/// 绘制提示条并返回按钮动作；正文自动换行，路径支持双向滚动。
#[allow(dead_code)] // T04B/T07B 消费。
pub fn alert_banner(ui: &mut Ui, banner: AlertBanner<'_>) -> BannerOutcome {
    let (fg, bg, bd, icon) = match banner.kind {
        BannerKind::Success => (SUCCESS_FG, SUCCESS_BG, SUCCESS_BD, super::icons::SUCCESS),
        BannerKind::Warning => (WARN_FG, WARN_BG, WARN_BD, super::icons::WARNING),
        BannerKind::Danger => (DANGER_FG, DANGER_BG, DANGER_BD, super::icons::ERROR),
        BannerKind::Info => (INFO_FG, INFO_BG, INFO_BD, super::icons::INFO),
    };
    let mut outcome = BannerOutcome::None;
    let width = ui.available_width();
    egui::Frame::new()
        .fill(bg)
        .stroke(Stroke::new(1.0, bd))
        .corner_radius(R_MD)
        .inner_margin(SPACE_3 as i8)
        .show(ui, |ui| {
            ui.set_max_width((width - SPACE_6 - 2.0).max(0.0));
            ui.horizontal_top(|ui| {
                ui.label(egui::RichText::new(icon).color(fg));
                let reserve = if banner.dismissible {
                    BTN_MD + SPACE_2
                } else {
                    0.0
                };
                ui.allocate_ui_with_layout(
                    egui::vec2((ui.available_width() - reserve).max(0.0), 0.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        if let Some(title) = banner.title {
                            ui.add(
                                egui::Label::new(egui::RichText::new(title).strong().color(fg))
                                    .wrap(),
                            );
                        }
                        ui.add(egui::Label::new(egui::RichText::new(banner.body).color(fg)).wrap());
                        if !banner.mono_paths.is_empty() {
                            egui::Frame::new()
                                .fill(SURFACE)
                                .corner_radius(R_XS)
                                .inner_margin(SPACE_1 as i8)
                                .show(ui, |ui| {
                                    egui::ScrollArea::both()
                                        .id_salt("banner_paths")
                                        .max_height(88.0)
                                        .auto_shrink([false, true])
                                        .show(ui, |ui| {
                                            for path in banner.mono_paths {
                                                ui.add(
                                                    egui::Label::new(
                                                        egui::RichText::new(path)
                                                            .monospace()
                                                            .small()
                                                            .color(fg),
                                                    )
                                                    .extend(),
                                                );
                                            }
                                        });
                                });
                        }
                        ui.horizontal_wrapped(|ui| {
                            for (index, action) in banner.actions.iter().enumerate() {
                                let kind = if action.primary {
                                    super::ButtonKind::Primary
                                } else {
                                    super::ButtonKind::Secondary
                                };
                                if super::button(ui, action.label, kind, super::ButtonSize::Sm)
                                    .clicked()
                                {
                                    outcome = BannerOutcome::Action(index);
                                }
                            }
                        });
                    },
                );
                if banner.dismissible
                    && super::icon_button(ui, super::icons::CLOSE, "关闭提示").clicked()
                {
                    outcome = BannerOutcome::Dismissed;
                }
            });
        });
    outcome
}
