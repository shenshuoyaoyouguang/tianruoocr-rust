//! 编辑卡片内的只读译文面板与翻译完成后的双语对照视图。
//!
//! 空闲时不绘制任何译文占位或按钮，编辑卡片只显示原文编辑器；翻译中与失败时在
//! 原文旁（宽布局）或下方（窄布局）显示只读译文面板，面板只有状态文字、不带按钮，
//! 翻译、取消、重试统一由顶部操作栏提供。翻译完成后（`TranslateState::Ready`）由
//! [`compare`] 接管整张编辑卡片内容区：不再绘制原文编辑器，而是用同一字号的左右
//! 两列逐行对照原文与译文，整张表共用一个纵向滚动区，行号与左右列始终一一对齐。

use crate::{Desktop, TranslateState, panels::action_bar::Action, theme::*, widgets};
use eframe::egui::{self, Align, Layout, Rect, RichText, Stroke, Ui};

/// 只读译文面板可绘制的最小高度：小字标题行高加上下内边距。剩余高度低于该值时
/// 不绘制面板，由编辑卡片把全部空间留给原文编辑器，避免内容溢出边框或遮挡编辑器。
pub(crate) const PANEL_MIN_HEIGHT: f32 = 40.0;
/// 译文面板可用高度低于该值时收紧上下内边距并只保留单行标题（失败时附「翻译失败」），
/// 不显示正文与多行内容，保证面板在极低高度下不溢出边框。
const COMPACT_PANEL_MAX_HEIGHT: f32 = 72.0;

/// 对照视图顶部工具行在同一排容纳标题、副说明与两个按钮所需的最小内容宽度；
/// 更窄时按钮换到第二行右对齐。
const COMPARE_INLINE_TOOLBAR_MIN_WIDTH: f32 = 480.0;
/// 卡片内容宽度低于该值时对照表改为「原文在上、译文在下」的行对；默认 720 窗口
/// 内容宽约 664，达到该阈值，始终使用左右两列。
const COMPARE_COLUMN_MIN_WIDTH: f32 = 500.0;
/// 左右两列之间的间距，列分隔线位于其中央。
const COMPARE_COLUMN_GAP: f32 = 16.0;
/// 单元格左右内边距；同一行两侧文字起点对齐列边缘。
const COMPARE_CELL_PAD_X: f32 = 10.0;
/// 单元格上下内边距；相邻两行文字之间的留白由上下两格共同形成。
const COMPARE_CELL_PAD_Y: f32 = 10.0;
/// 对照表正文行高：左右两列使用同一字号（Body）与同一行高，避免一小一大。
const COMPARE_LINE_HEIGHT: f32 = 22.0;
/// 列头行高度。
const COMPARE_HEADER_HEIGHT: f32 = 30.0;
/// 空行占位高度：保持行号对应，同时不打断阅读节奏。
const COMPARE_BLANK_ROW: f32 = 10.0;

/// 将逐行译文合并为复制用文本：空行保留为换行，与原行号一一对应。
pub(crate) fn plain_text(lines: &[Option<String>]) -> String {
    lines
        .iter()
        .map(|line| line.as_deref().unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n")
}

/// 译文面板标题：「译文 · …」，小字加粗次色。
fn title(text: impl Into<String>) -> RichText {
    RichText::new(text.into())
        .small()
        .strong()
        .color(TEXT_SECONDARY)
}

/// 对照视图列头：「原文」「译文」，小字加粗次色。
fn column_title(text: &str) -> RichText {
    RichText::new(text.to_owned())
        .small()
        .strong()
        .color(TEXT_SECONDARY)
}

/// 对照表正文标签：左右两列共用同一字号、行高与换行规则；缺失译文以占位符呈现。
fn body_label(text: Option<&str>) -> egui::Label {
    let (text, color) = match text {
        Some(text) => (text.to_owned(), TEXT_PRIMARY),
        None => ("—".to_owned(), TEXT_TERTIARY),
    };
    egui::Label::new(
        RichText::new(text)
            .line_height(Some(COMPARE_LINE_HEIGHT))
            .color(color),
    )
    .wrap()
}

/// 仅翻译中与失败时绘制的只读译文面板：只有状态标题与说明文字，不带任何按钮。
///
/// 空闲时不占位、不绘制任何 Frame；翻译完成后由 [`compare`] 在编辑卡片层整宽接管。
/// 面板内动作（开始翻译、取消翻译、重新翻译）统一由顶部操作栏提供，避免重复入口。
/// 面板可用高度不足 [`PANEL_MIN_HEIGHT`] 时直接不画，把空间完整留给原文编辑器。
pub(crate) fn section(ui: &mut Ui, app: &Desktop) {
    if !matches!(
        app.translate_state,
        TranslateState::Translating { .. } | TranslateState::Failed { .. }
    ) {
        return;
    }
    let provider = app.settings.translate_provider.label();
    let available_height = ui.available_height();
    if available_height < PANEL_MIN_HEIGHT {
        return;
    }
    let compact = available_height < COMPACT_PANEL_MAX_HEIGHT;
    // 紧凑模式收紧上下内边距，单行标题（失败时附独立「翻译失败」标签）在最小高度内不溢出。
    let vertical_margin = if compact { SPACE_1 } else { SPACE_3 };
    egui::Frame::new()
        .fill(N25)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(R_SM)
        .inner_margin(egui::Margin {
            left: SPACE_3 as i8,
            right: SPACE_3 as i8,
            top: vertical_margin as i8,
            bottom: vertical_margin as i8,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            // 铺满编辑卡片分配的区域：并排时与原文等高，上下排列时占满限高区域。
            ui.take_available_height();
            match &app.translate_state {
                TranslateState::Translating { .. } => {
                    ui.label(title("译文 · 正在翻译…"));
                    if !compact {
                        egui::ScrollArea::vertical()
                            .id_salt("translate_progress")
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "正在请求{provider}翻译，请稍候…原文保留在编辑区。"
                                    ))
                                    .small()
                                    .color(TEXT_TERTIARY),
                                );
                            });
                    }
                }
                TranslateState::Failed { error, .. } => {
                    if compact {
                        // 极低高度：标题与「翻译失败」标签同排，只占一行，不越出边框。
                        ui.horizontal(|ui| {
                            ui.label(title(format!("译文 · {provider}")));
                            ui.label(RichText::new("翻译失败").small().strong().color(DANGER_FG));
                        });
                    } else {
                        ui.label(title(format!("译文 · {provider}")));
                        egui::ScrollArea::vertical()
                            .id_salt("translate_failure")
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                ui.label(RichText::new("翻译失败").strong().color(DANGER_FG));
                                ui.label(
                                    RichText::new(error.message()).small().color(TEXT_SECONDARY),
                                );
                                ui.add_space(SPACE_1);
                                // 鉴权、额度、内容拦截等不可重试错误不应误导用户反复重试。
                                let hint = if error.retryable() {
                                    "原文保持不变，可点击上方「重新翻译」重试或调整文字。"
                                } else {
                                    "原文保持不变，请按上方提示处理后，再点击「重新翻译」。"
                                };
                                ui.label(RichText::new(hint).small().color(TEXT_TERTIARY));
                            });
                    }
                }
                // 空闲不占位；对照视图由 [`compare`] 在编辑卡片层整宽接管。
                TranslateState::Idle | TranslateState::Ready { .. } => {}
            }
        });
}

/// 翻译完成后占满编辑卡片内容区的双语对照视图；不再绘制原生编辑器。
///
/// 顶部是「翻译对照」工具行与「编辑原文」「复制译文」两个操作按钮（翻译/重试由
/// 顶部操作栏的唯一按钮负责），下面是「原文 / 译文」两列的逐行对照表：同一行号
/// 左右并列、等宽、顶对齐，使用同一字号与行高，各自在格内换行且不截断；整张表
/// 在一个纵向滚动区里共同滚动。
pub(crate) fn compare(ui: &mut Ui, app: &Desktop) -> Option<Action> {
    let TranslateState::Ready {
        snapshot,
        lines,
        to,
    } = &app.translate_state
    else {
        return None;
    };
    let mut action = None;
    let width = ui.available_width();
    compare_toolbar(
        ui,
        width,
        app.settings.translate_provider.label(),
        to.label(),
        &mut action,
    );
    ui.add_space(SPACE_2);
    let columns = width >= COMPARE_COLUMN_MIN_WIDTH;
    compare_header(ui, width, columns);

    let sources = snapshot.split('\n').collect::<Vec<_>>();
    let row_count = sources.len().max(lines.len());
    egui::ScrollArea::vertical()
        .id_salt("compare_table")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // 行距与分隔线由单元格内边距和画笔精确控制，不叠加默认项目间距。
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
            let table_width = ui.available_width();
            let table_left = ui.cursor().left();
            let table_right = table_left + table_width;
            let column_width = ((table_width - COMPARE_COLUMN_GAP) / 2.0).max(1.0);
            let divider_x = table_left + column_width + COMPARE_COLUMN_GAP / 2.0;
            for index in 0..row_count {
                let source = sources.get(index).copied().unwrap_or("").trim();
                let target = lines
                    .get(index)
                    .and_then(|line| line.as_deref())
                    .map(str::trim)
                    .filter(|text| !text.is_empty());
                let source = (!source.is_empty()).then_some(source);
                if source.is_none() && target.is_none() {
                    // 空行只保留行高对应的小间距，列分隔线保持连续。
                    let top = ui.cursor().top();
                    ui.add_space(COMPARE_BLANK_ROW);
                    if columns {
                        ui.painter().vline(
                            divider_x,
                            top..=top + COMPARE_BLANK_ROW,
                            Stroke::new(1.0, BORDER),
                        );
                    }
                    continue;
                }
                let rect = if columns {
                    compare_columns_row(ui, column_width, source, target)
                } else {
                    compare_stacked_row(ui, table_width, source, target)
                };
                // 行分隔线画在整行底部，左右贯通，形成清晰的表格行。
                ui.painter().hline(
                    table_left..=table_right,
                    rect.bottom(),
                    Stroke::new(1.0, BORDER),
                );
                if columns {
                    ui.painter()
                        .vline(divider_x, rect.y_range(), Stroke::new(1.0, BORDER));
                }
            }
        });
    action
}

/// 对照视图顶部工具行：标题「翻译对照」与「服务 → 语言」副说明，右侧只有
/// 「编辑原文」「复制译文」两个按钮；重新翻译由顶部操作栏提供，这里不重复放置。
fn compare_toolbar(
    ui: &mut Ui,
    width: f32,
    provider: &str,
    target: &str,
    action: &mut Option<Action>,
) {
    let heading = RichText::new("翻译对照")
        .text_style(style_editor())
        .strong()
        .color(TEXT_PRIMARY);
    let subtitle = RichText::new(format!("{provider} → {target}"))
        .small()
        .color(TEXT_TERTIARY);
    let buttons = |ui: &mut Ui, action: &mut Option<Action>| {
        // 右到左布局：先加的靠右，视觉顺序为「编辑原文」「复制译文」。
        for (label, value) in [
            ("复制译文", Action::CopyTranslation),
            ("编辑原文", Action::EditOriginal),
        ] {
            if widgets::button(
                ui,
                label,
                widgets::ButtonKind::Ghost,
                widgets::ButtonSize::Sm,
            )
            .clicked()
            {
                *action = Some(value);
            }
        }
    };
    if width >= COMPARE_INLINE_TOOLBAR_MIN_WIDTH {
        ui.horizontal(|ui| {
            ui.label(heading);
            ui.label(subtitle);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                buttons(ui, action);
            });
        });
    } else {
        ui.horizontal(|ui| {
            ui.label(heading);
            ui.label(subtitle);
        });
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                buttons(ui, action);
            });
        });
    }
}

/// 列头行：左右两列等宽对应「原文」「译文」；很窄时改为同一行左右两端的图例。
fn compare_header(ui: &mut Ui, width: f32, columns: bool) {
    let response = egui::Frame::new()
        .fill(N25)
        .show(ui, |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                if columns {
                    let column_width = ((width - COMPARE_COLUMN_GAP) / 2.0).max(1.0);
                    ui.allocate_ui_with_layout(
                        egui::vec2(column_width, COMPARE_HEADER_HEIGHT),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.add_space(COMPARE_CELL_PAD_X);
                            ui.label(column_title("原文"));
                        },
                    );
                    ui.add_space(COMPARE_COLUMN_GAP);
                    ui.allocate_ui_with_layout(
                        egui::vec2(column_width, COMPARE_HEADER_HEIGHT),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.add_space(COMPARE_CELL_PAD_X);
                            ui.label(column_title("译文"));
                        },
                    );
                } else {
                    ui.allocate_ui_with_layout(
                        egui::vec2(width, COMPARE_HEADER_HEIGHT),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.add_space(COMPARE_CELL_PAD_X);
                            ui.label(column_title("原文"));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.add_space(COMPARE_CELL_PAD_X);
                                ui.label(column_title("译文"));
                            });
                        },
                    );
                }
            });
        })
        .response;
    ui.painter().hline(
        response.rect.x_range(),
        response.rect.bottom(),
        Stroke::new(1.0, BORDER),
    );
}

/// 左右两列的一行：两格等宽、顶部对齐，各自在格内换行。
fn compare_columns_row(
    ui: &mut Ui,
    column_width: f32,
    source: Option<&str>,
    target: Option<&str>,
) -> Rect {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        compare_cell(ui, column_width, source);
        ui.add_space(COMPARE_COLUMN_GAP);
        compare_cell(ui, column_width, target);
    })
    .response
    .rect
}

/// 一列单元格：固定宽度、上下内边距一致，文本不截断并在格内换行。
fn compare_cell(ui: &mut Ui, width: f32, text: Option<&str>) {
    ui.allocate_ui_with_layout(
        egui::vec2(width, 0.0),
        Layout::top_down(Align::LEFT),
        |ui| {
            ui.set_width(width);
            ui.add_space(COMPARE_CELL_PAD_Y);
            plain_cell(ui, width, text);
            ui.add_space(COMPARE_CELL_PAD_Y);
        },
    );
}

/// 固定宽度并带左右内边距的正文文本，左右两列与窄布局的原文块共用。
fn plain_cell(ui: &mut Ui, width: f32, text: Option<&str>) {
    let inner = (width - COMPARE_CELL_PAD_X * 2.0).max(1.0);
    ui.allocate_ui_with_layout(
        egui::vec2(width, 0.0),
        Layout::top_down(Align::LEFT),
        |ui| {
            ui.set_width(width);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space(COMPARE_CELL_PAD_X);
                ui.allocate_ui_with_layout(
                    egui::vec2(inner, 0.0),
                    Layout::top_down(Align::LEFT),
                    |ui| {
                        ui.set_width(inner);
                        ui.add(body_label(text));
                    },
                );
            });
        },
    );
}

/// 很窄时的一行：原文在上、译文在下，译文放在浅底块中与原文清晰分隔。
fn compare_stacked_row(
    ui: &mut Ui,
    table_width: f32,
    source: Option<&str>,
    target: Option<&str>,
) -> Rect {
    ui.allocate_ui_with_layout(
        egui::vec2(table_width, 0.0),
        Layout::top_down(Align::LEFT),
        |ui| {
            ui.set_width(table_width);
            ui.add_space(COMPARE_CELL_PAD_Y);
            plain_cell(ui, table_width, source);
            if let Some(target) = target {
                ui.add_space(COMPARE_CELL_PAD_Y);
                egui::Frame::new()
                    .fill(N25)
                    .corner_radius(R_SM)
                    .inner_margin(egui::Margin::symmetric(
                        COMPARE_CELL_PAD_X as i8,
                        COMPARE_CELL_PAD_Y as i8,
                    ))
                    .show(ui, |ui| {
                        ui.set_width((table_width - COMPARE_CELL_PAD_X * 2.0).max(1.0));
                        ui.add(body_label(Some(target)));
                    });
            }
            ui.add_space(COMPARE_CELL_PAD_Y);
        },
    )
    .response
    .rect
}
