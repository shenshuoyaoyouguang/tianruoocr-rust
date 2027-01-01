//! 编辑卡片、空状态和不拦截鼠标的拖拽悬停提示。
use super::action_bar::{Action, Breakpoint, capture_button};
use crate::{Desktop, TranslateState, theme::*, widgets::button::secondary_button};
use eframe::egui::{self, Ui};

/// 卡片包裹原生编辑器；文本统计遵循 OcrMetrics 的 chars/lines 定义。
pub fn editor_card(ui: &mut Ui, app: &mut Desktop, breakpoint: Breakpoint) -> Option<Action> {
    let mut action = None;
    egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(SPACE_4 as i8, SPACE_2 as i8))
        .show(ui, |ui| {
            egui::Frame::new()
                .fill(SURFACE)
                .stroke(egui::Stroke::new(1.0, BORDER))
                .corner_radius(R_MD)
                .shadow(SHADOW_CARD)
                .inner_margin(egui::Margin::same(SPACE_3 as i8))
                .show(ui, |ui| {
                    ui.set_min_size(ui.available_size());
                    if app.text.is_empty()
                        && app.pending.is_none()
                        && app.decoding.is_none()
                        && !app.search.open
                        && !app.editor_open
                    {
                        action =
                            empty_state(ui, breakpoint, app.can_capture(), &mut app.editor_open);
                    } else {
                        // 一旦进入原生编辑器，清空文本也保留控件、焦点和撤销记录。
                        app.editor_open = true;
                        if !app.text.is_empty() {
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new("识别结果")
                                        .small()
                                        .strong()
                                        .color(TEXT_SECONDARY),
                                );
                                // INTEGRATION(T06B): 历史载入后也按当前可编辑文本统计，避免沿用过期指标。
                                ui.label(
                                    egui::RichText::new(format!(
                                        "{} 字 · {} 行",
                                        app.text.chars().count(),
                                        app.text.lines().count()
                                    ))
                                    .small()
                                    .color(TEXT_TERTIARY),
                                );
                            });
                            ui.separator();
                        }
                        if matches!(app.translate_state, TranslateState::Idle) {
                            app.editor(ui);
                        } else {
                            // 译文区固定在卡片底部，编辑器占用其余高度；底部起排保证对照区不被挤出视口。
                            let translated = ui
                                .with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                                    let section = super::translate::section(ui, app);
                                    ui.allocate_ui_with_layout(
                                        ui.available_size(),
                                        egui::Layout::top_down(egui::Align::LEFT),
                                        |ui| app.editor(ui),
                                    );
                                    section
                                })
                                .inner;
                            if translated.is_some() {
                                action = translated;
                            }
                        }
                    }
                });
        });
    action
}

fn empty_state(
    ui: &mut Ui,
    breakpoint: Breakpoint,
    can_capture: bool,
    editor_open: &mut bool,
) -> Option<Action> {
    let available = ui.available_rect_before_wrap();
    // 只测量紧凑内容，不绘制、不接收输入；随后把整组放进卡片中央。
    let mut measuring = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("empty_state_measure")
            .max_rect(available)
            .layout(egui::Layout::top_down(egui::Align::Center))
            .invisible(),
    );
    empty_state_contents(&mut measuring, breakpoint, can_capture, &mut false);
    let height = measuring.min_rect().height();
    let rect = egui::Rect::from_min_size(
        egui::pos2(
            available.left(),
            (available.center().y - height / 2.0).max(available.top()),
        ),
        egui::vec2(available.width(), height),
    );
    ui.scope_builder(
        egui::UiBuilder::new()
            .id_salt("empty_state_contents")
            .max_rect(rect)
            .layout(egui::Layout::top_down(egui::Align::Center)),
        |ui| empty_state_contents(ui, breakpoint, can_capture, editor_open),
    )
    .inner
}

fn empty_state_contents(
    ui: &mut Ui,
    breakpoint: Breakpoint,
    can_capture: bool,
    editor_open: &mut bool,
) -> Option<Action> {
    let mut action = None;
    ui.vertical_centered(|ui| {
        ui.spacing_mut().item_spacing.y = SPACE_1 / 2.0;
        ui.label(egui::RichText::new("▧").heading().color(PRIMARY_600));
        ui.label(
            egui::RichText::new("拖入图片，或框选屏幕文字")
                .strong()
                .color(TEXT_PRIMARY),
        );
        ui.label(
            egui::RichText::new("支持 PNG、JPEG 图片，也可以按快捷键截图")
                .small()
                .color(TEXT_TERTIARY),
        );
        if ui
            .link("在此粘贴或编辑文字")
            .on_hover_text("截图快捷键：Ctrl+Shift+F4")
            .clicked()
        {
            *editor_open = true;
            ui.ctx().request_repaint();
        }
        ui.add_space(SPACE_1 / 2.0);
        let mut buttons = |ui: &mut Ui| {
            if capture_button(ui, can_capture) {
                action = Some(Action::Capture);
            }
            if ui
                .add_enabled_ui(tianruo_windows_platform::FILE_DIALOG_SUPPORTED, |ui| {
                    secondary_button(ui, "选择图片…")
                })
                .inner
                .clicked()
            {
                action = Some(Action::PickImage);
            }
        };
        if breakpoint == Breakpoint::Wide {
            let font = egui::TextStyle::Button.resolve(ui.style());
            let capture = if cfg!(windows) {
                "截图识别"
            } else {
                "截图识别（仅 Windows）"
            };
            let width = [capture, "选择图片…"]
                .into_iter()
                .map(|label| {
                    (ui.painter()
                        .layout_no_wrap(label.into(), font.clone(), TEXT_PRIMARY)
                        .size()
                        .x
                        + SPACE_6)
                        .max(BTN_MD)
                })
                .sum::<f32>()
                + ui.spacing().item_spacing.x;
            ui.allocate_ui_with_layout(
                egui::vec2(width, BTN_LG),
                egui::Layout::left_to_right(egui::Align::Center),
                &mut buttons,
            );
        } else {
            ui.vertical_centered(&mut buttons);
        }
    });
    action
}

/// 前景浅蓝遮罩只绘制、不接收点击，文件仍由原有 logic 落点处理。
pub fn hover_overlay(parent: &mut Ui, hovering_files: bool) {
    if !hovering_files {
        return;
    }
    let ctx = parent.ctx();
    let rect = ctx.content_rect();
    egui::Area::new(egui::Id::unique("file_hover_overlay"))
        .accessibility_parent(parent.unique_id())
        .order(egui::Order::Foreground)
        .fixed_pos(rect.min)
        .default_size(rect.size())
        .constrain(false)
        .fade_in(false)
        .role(egui::accesskit::Role::Alert)
        .accessible_name("文件拖入提示")
        .interactable(false)
        .show(ctx, |ui| {
            ui.set_min_size(rect.size());
            let painter = ui.painter();
            painter.rect_filled(rect, R_MD, PRIMARY_50.gamma_multiply(0.72));
            let border = rect.shrink(SPACE_1);
            painter.extend(egui::Shape::dashed_line(
                &[
                    border.left_top(),
                    border.right_top(),
                    border.right_bottom(),
                    border.left_bottom(),
                    border.left_top(),
                ],
                egui::Stroke::new(FOCUS_RING_WIDTH, PRIMARY_600),
                SPACE_2,
                SPACE_1,
            ));
            ui.put(
                egui::Rect::from_center_size(
                    rect.center(),
                    egui::vec2(rect.width() - SPACE_8, BTN_LG),
                ),
                egui::Label::new(
                    egui::RichText::new("松开鼠标开始识别")
                        .strong()
                        .color(PRIMARY_700),
                ),
            );
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{fake_engine, harness_for};
    use egui_kittest::{Harness, kittest::Queryable};

    #[test]
    fn empty_state_keeps_actions_without_persistent_shortcut() {
        let mut wide_geometry = None;
        for (width, height, breakpoint) in [
            (720.0, 520.0, Breakpoint::Wide),
            (720.0, 700.0, Breakpoint::Wide),
            (600.0, 480.0, Breakpoint::Medium),
            (420.0, 360.0, Breakpoint::Narrow),
        ] {
            let mut harness = Harness::builder()
                .with_size(egui::vec2(width, height))
                .allow_missing_glyphs()
                .with_theme(egui::Theme::Light)
                .build_ui_state(
                    move |ui, (editor_open, available)| {
                        crate::theme::apply(ui.ctx());
                        *available = ui.available_rect_before_wrap();
                        empty_state(ui, breakpoint, true, editor_open);
                    },
                    (false, egui::Rect::NOTHING),
                );
            harness.run();
            harness.get_by_label("在此粘贴或编辑文字");
            harness.get_by_label("选择图片…");
            assert!(harness.query_by_label("Ctrl+Shift+F4").is_none());
            let icon = harness.get_by_label("▧").rect();
            let title = harness.get_by_label("拖入图片，或框选屏幕文字").rect();
            let description = harness
                .get_by_label("支持 PNG、JPEG 图片，也可以按快捷键截图")
                .rect();
            let link = harness.get_by_label("在此粘贴或编辑文字").rect();
            let capture = harness
                .get_by_label(if cfg!(windows) {
                    "截图识别"
                } else {
                    "截图识别（仅 Windows）"
                })
                .rect();
            let pick = harness.get_by_label("选择图片…").rect();
            let available = harness.state().1;
            let group = icon
                .union(title)
                .union(description)
                .union(link)
                .union(capture)
                .union(pick);
            assert!(
                (group.center().x - available.center().x).abs() <= 1.0,
                "{width}x{height}: {group:?} {available:?}"
            );
            assert!(
                (group.center().y - available.center().y).abs() <= 1.0,
                "{width}x{height}: {group:?} {available:?}"
            );
            for rect in [icon, title, description, link] {
                assert!((rect.center().x - available.center().x).abs() <= 1.0);
            }
            assert_eq!(capture.height(), BTN_LG);
            assert_eq!(pick.height(), BTN_MD);
            assert!(
                title.top() >= icon.bottom()
                    && description.top() >= title.bottom()
                    && link.top() >= description.bottom()
            );
            assert!(capture.top() >= link.bottom());
            assert!(capture.top() - link.bottom() <= SPACE_3);
            assert!(pick.bottom() <= height);
            if breakpoint == Breakpoint::Wide {
                assert_eq!(capture.center().y, pick.center().y);
                assert!((capture.union(pick).center().x - available.center().x).abs() <= 1.0);
                assert!(pick.left() > capture.right());
                let gaps = [
                    title.top() - icon.bottom(),
                    description.top() - title.bottom(),
                    link.top() - description.bottom(),
                    capture.top() - link.bottom(),
                ];
                if let Some((previous_height, previous_group, previous_gaps)) = wide_geometry {
                    let previous_group: egui::Rect = previous_group;
                    assert_eq!(group.height(), previous_group.height());
                    assert_eq!(gaps, previous_gaps);
                    assert_eq!(
                        group.center().y - previous_group.center().y,
                        (height - previous_height) / 2.0
                    );
                }
                wide_geometry = Some((height, group, gaps));
            } else {
                assert!(pick.top() >= capture.bottom());
                assert!((capture.center().x - available.center().x).abs() <= 1.0);
                assert!((pick.center().x - available.center().x).abs() <= 1.0);
            }
            harness.get_by_label("在此粘贴或编辑文字").click();
            harness.run();
            assert!(harness.state().0);

            let mut app = harness_for(Desktop::from_engine(true, Ok(fake_engine())));
            app.set_size(egui::vec2(width, height));
            app.run();
            let workspace = app.get_by_label("编辑工作区").rect();
            let icon = app.get_by_label("▧").rect();
            let link = app.get_by_label("在此粘贴或编辑文字").rect();
            let capture = app
                .get_all_by_label(if cfg!(windows) {
                    "截图识别"
                } else {
                    "截图识别（仅 Windows）"
                })
                .last()
                .unwrap()
                .rect();
            let pick = app.get_all_by_label("选择图片…").last().unwrap().rect();
            let group = icon.union(link).union(capture).union(pick);
            assert!((group.center().x - workspace.center().x).abs() <= 1.0);
            assert!(
                (group.center().y - workspace.center().y).abs() <= 1.0,
                "{width}x{height}: {group:?} {workspace:?}"
            );
            assert!(pick.bottom() <= height);
            app.get_by_label("在此粘贴或编辑文字").click();
            app.run();
            assert!(app.state().editor_open);
            app.get_by_role(egui::accesskit::Role::MultilineTextInput);
        }
    }

    #[test]
    fn hover_overlay_exposes_visible_prompt() {
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .with_theme(egui::Theme::Light)
            .build_ui(|ui| hover_overlay(ui, true));
        harness.run_steps(4);
        harness.get_by_label("松开鼠标开始识别");
    }
}
