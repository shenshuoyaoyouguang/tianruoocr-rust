//! 编辑卡片、空状态和不拦截鼠标的拖拽悬停提示。
use super::action_bar::{Action, Breakpoint, capture_button};
use crate::{Desktop, TranslateState, theme::*};
use eframe::egui::{self, Align, Layout, Rect, Ui, pos2};

/// 卡片内容宽度达到该值时原文与只读译文面板左右并排，否则上下堆叠。
/// 取 600：默认 720 窗口的卡片内容宽约 664，达到阈值即左右并排；更窄的窗口才上下堆叠，
/// 编辑器与查找栏保留完整宽度。
const WIDE_PANE_MIN_WIDTH: f32 = 600.0;
/// 两栏或上下两区之间的间距。
const PANE_GAP: f32 = SPACE_3;
/// 上下排列时译文面板的期望高度范围。
const STACK_PANE_MIN: f32 = 88.0;
const STACK_PANE_MAX: f32 = 180.0;
/// 上下排列时至少留给原文编辑器的正文高度（约 2–3 行）；只有在此保底之外仍剩
/// [`super::translate::PANEL_MIN_HEIGHT`] 可用高度时才显示译文面板，否则编辑区独占。
const STACK_EDITOR_FLOOR: f32 = 64.0;

/// 卡片包裹原生编辑器；文本统计遵循 OcrMetrics 的 chars/lines 定义。
///
/// `breakpoint` 保留在签名中供调用方统一传参；空状态只剩居中的截图按钮，
/// 宽窄布局行为一致，不再需要按断点分支。
pub fn editor_card(ui: &mut Ui, app: &mut Desktop, _breakpoint: Breakpoint) -> Option<Action> {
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
                    if app.table_mode {
                        ui.label(egui::RichText::new("表格识别 · 只读预览").strong());
                        ui.label(
                            egui::RichText::new(
                                "当前支持可见网格线的单个表格；Excel 单元格可编辑。",
                            )
                            .small()
                            .weak(),
                        );
                        ui.separator();
                        if let Some(error) = app.table_error.clone() {
                            ui.label(
                                egui::RichText::new(&error)
                                    .color(egui::Color32::from_rgb(180, 45, 45)),
                            );
                        }
                        if let Some(error) = &app.table_export_error {
                            ui.label(
                                egui::RichText::new(error)
                                    .color(egui::Color32::from_rgb(180, 45, 45)),
                            );
                        }
                        let busy =
                            app.table_request.is_some() || app.table_worker_generation.is_some();
                        if busy {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label("正在分析新图片，上一份成功结果仍保留。");
                            });
                        }
                        if busy && ui.button("取消表格识别").clicked() {
                            app.cancel_ocr();
                            app.table_error = Some("已取消表格识别，上一份结果已保留".into());
                        } else if !busy
                            && app.table_error.is_some()
                            && app.table_retry_path.is_some()
                            && ui.button("重试表格识别").clicked()
                        {
                            app.retry_table_image();
                        }
                        if let Some(result) = &app.table_result {
                            super::table_preview::table_preview(
                                ui,
                                &result.document,
                                &result.source.to_string_lossy(),
                                Some(&result.texture),
                            );
                        } else if !busy && app.table_error.is_none() {
                            ui.label("拖入 PNG/JPEG 图片，或从「表格工具」选择图片开始识别。");
                        }
                        if app.table_export.is_some() {
                            ui.label("正在生成 Excel 工作簿…");
                        }
                    } else if app.text.is_empty()
                        && app.pending.is_none()
                        && app.decoding.is_none()
                        && !app.search.open
                        && !app.editor_open
                    {
                        action = empty_state(ui, app.can_capture(), &mut app.editor_open);
                    } else {
                        // 一旦进入原生编辑器，清空文本也保留控件、焦点和撤销记录。
                        app.editor_open = true;
                        if matches!(app.translate_state, TranslateState::Ready { .. }) {
                            // 翻译完成后整张卡片交给整宽双语对照表，不再绘制原文编辑器。
                            action = compare_view(ui, app);
                        } else {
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
                                // 空闲：没有译文面板与占位文字，原文编辑器占满整宽；
                                // 沿用与 panes 相同的 source_pane 作用域，切换状态时保留编辑器状态。
                                let area = ui.available_rect_before_wrap();
                                let _ = ui.scope_builder(pane("source_pane", area), |ui| {
                                    ui.set_min_size(area.size());
                                    app.editor(ui);
                                });
                            } else {
                                // 翻译中、失败：原文编辑器 + 只读译文面板。
                                panes(ui, app);
                            }
                        }
                    }
                });
        });
    action
}

/// 翻译完成后的整宽对照视图：占满编辑卡片内容区，内部自行滚动。
fn compare_view(ui: &mut Ui, app: &Desktop) -> Option<Action> {
    let area = ui.available_rect_before_wrap();
    ui.scope_builder(
        egui::UiBuilder::new()
            .id_salt("compare_view")
            .max_rect(area)
            .layout(Layout::top_down(Align::LEFT)),
        |ui| {
            ui.set_min_size(area.size());
            super::translate::compare(ui, app)
        },
    )
    .inner
}

/// 翻译中、失败时的原文编辑器 + 只读译文面板布局。
///
/// 译文面板不带按钮，因此编辑器优先：剩余高度不足 [`super::translate::PANEL_MIN_HEIGHT`]
/// 时只画编辑器；编辑器子界面固定 ID，跨宽度切换时仍保留状态与焦点。
fn panes(ui: &mut Ui, app: &mut Desktop) {
    let area = ui.available_rect_before_wrap();
    let layout = if area.height() < super::translate::PANEL_MIN_HEIGHT {
        None
    } else if area.width() >= WIDE_PANE_MIN_WIDTH {
        Some(side_by_side_rects(area))
    } else {
        stacked_rects(area)
    };
    ui.scope_builder(
        egui::UiBuilder::new()
            .id_salt("dual_pane")
            .max_rect(area)
            .layout(Layout::top_down(Align::LEFT)),
        |ui| {
            ui.set_min_size(area.size());
            let Some((source, translation)) = layout else {
                // 面板放不下：编辑器独占整块区域，原文始终可读可编辑。
                let _ = ui.scope_builder(pane("source_pane", area), |ui| {
                    ui.set_min_size(area.size());
                    app.editor(ui);
                });
                return;
            };
            let _ = ui.scope_builder(pane("source_pane", source), |ui| {
                ui.set_min_size(source.size());
                app.editor(ui);
            });
            let _ = ui.scope_builder(pane("translation_pane", translation), |ui| {
                ui.set_min_size(translation.size());
                super::translate::section(ui, app);
            });
        },
    );
}

fn pane(id_salt: &str, rect: Rect) -> egui::UiBuilder {
    egui::UiBuilder::new()
        .id_salt(id_salt)
        .max_rect(rect)
        .layout(Layout::top_down(Align::LEFT))
}

/// 左右并排：两栏各占一半宽度，中间留 `PANE_GAP`。
fn side_by_side_rects(area: Rect) -> (Rect, Rect) {
    let width = ((area.width() - PANE_GAP) / 2.0).max(0.0);
    let source = Rect::from_min_max(area.min, pos2(area.min.x + width, area.max.y));
    let translation = Rect::from_min_max(pos2(source.max.x + PANE_GAP, area.min.y), area.max);
    (source, translation)
}

/// 上下堆叠：只读面板限高在底部，编辑器占上方剩余高度。
///
/// 编辑器始终保留 `STACK_EDITOR_FLOOR`；若扣除保底与间距后面板不足
/// `super::translate::PANEL_MIN_HEIGHT`，返回 `None` 让编辑器独占整块区域，绝不让面板溢出卡片。
fn stacked_rects(area: Rect) -> Option<(Rect, Rect)> {
    let height = area.height();
    let preferred = (height * 0.42).clamp(STACK_PANE_MIN, STACK_PANE_MAX);
    let with_editor_floor = height - PANE_GAP - STACK_EDITOR_FLOOR;
    let panel = preferred.min(with_editor_floor);
    if panel < super::translate::PANEL_MIN_HEIGHT {
        return None;
    }
    let split = area.max.y - panel - PANE_GAP;
    let source = Rect::from_min_max(area.min, pos2(area.max.x, split));
    let translation = Rect::from_min_max(pos2(area.min.x, split + PANE_GAP), area.max);
    Some((source, translation))
}

fn empty_state(ui: &mut Ui, can_capture: bool, editor_open: &mut bool) -> Option<Action> {
    let available = ui.available_rect_before_wrap();
    // 只测量紧凑内容，不绘制、不接收输入；随后把整组放进卡片中央。
    let mut measuring = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("empty_state_measure")
            .max_rect(available)
            .layout(egui::Layout::top_down(egui::Align::Center))
            .invisible(),
    );
    empty_state_contents(&mut measuring, can_capture, &mut false);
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
        |ui| empty_state_contents(ui, can_capture, editor_open),
    )
    .inner
}

fn empty_state_contents(ui: &mut Ui, can_capture: bool, editor_open: &mut bool) -> Option<Action> {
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
        if ui.link("在此粘贴或编辑文字").clicked() {
            *editor_open = true;
            ui.ctx().request_repaint();
        }
        ui.add_space(SPACE_1 / 2.0);
        // 图片可直接拖入窗口，不再放「选择图片…」按钮；仅保留居中的截图入口。
        if capture_button(ui, can_capture) {
            action = Some(Action::Capture);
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
    fn empty_state_keeps_capture_action_without_pick_button_or_shortcut() {
        // 宽几何一致性只比较两条宽布局样本（720 宽、不同高度）。
        let mut wide_geometry: Option<(f32, egui::Rect, [f32; 4])> = None;
        for (width, height) in [
            (720.0, 520.0),
            (720.0, 700.0),
            (600.0, 480.0),
            (420.0, 360.0),
        ] {
            let mut harness = Harness::builder()
                .with_size(egui::vec2(width, height))
                .allow_missing_glyphs()
                .with_theme(egui::Theme::Light)
                .build_ui_state(
                    move |ui, (editor_open, available)| {
                        crate::theme::apply(ui.ctx());
                        *available = ui.available_rect_before_wrap();
                        empty_state(ui, true, editor_open);
                    },
                    (false, egui::Rect::NOTHING),
                );
            harness.run();
            harness.get_by_label("在此粘贴或编辑文字");
            // 图片可直接拖入，空状态不再提供「选择图片…」按钮。
            assert!(harness.query_by_label("选择图片…").is_none());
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
            let available = harness.state().1;
            let group = icon
                .union(title)
                .union(description)
                .union(link)
                .union(capture);
            assert!(
                (group.center().x - available.center().x).abs() <= 1.0,
                "{width}x{height}: {group:?} {available:?}"
            );
            assert!(
                (group.center().y - available.center().y).abs() <= 1.0,
                "{width}x{height}: {group:?} {available:?}"
            );
            // 宽窄布局一致：每一行与唯一按钮都水平居中。
            for rect in [icon, title, description, link, capture] {
                assert!(
                    (rect.center().x - available.center().x).abs() <= 1.0,
                    "{width}x{height}: {rect:?} {available:?}"
                );
            }
            assert_eq!(capture.height(), BTN_LG);
            assert!(
                title.top() >= icon.bottom()
                    && description.top() >= title.bottom()
                    && link.top() >= description.bottom()
            );
            assert!(capture.top() >= link.bottom());
            assert!(capture.top() - link.bottom() <= SPACE_3);
            assert!(capture.bottom() <= height);
            if width == 720.0 {
                let gaps = [
                    title.top() - icon.bottom(),
                    description.top() - title.bottom(),
                    link.top() - description.bottom(),
                    capture.top() - link.bottom(),
                ];
                if let Some((previous_height, previous_group, previous_gaps)) = wide_geometry {
                    assert_eq!(group.height(), previous_group.height());
                    assert_eq!(gaps, previous_gaps);
                    assert_eq!(
                        group.center().y - previous_group.center().y,
                        (height - previous_height) / 2.0
                    );
                }
                wide_geometry = Some((height, group, gaps));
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
            let group = icon.union(link).union(capture);
            assert!(
                (group.center().x - workspace.center().x).abs() <= 1.0,
                "{width}x{height}: {group:?} {workspace:?}"
            );
            assert!(
                (group.center().y - workspace.center().y).abs() <= 1.0,
                "{width}x{height}: {group:?} {workspace:?}"
            );
            assert!(capture.bottom() <= height);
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
