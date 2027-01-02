//! 表单组件：窗口断点由调用方显式传递，避免固定模态宽度误触发窄屏。
use crate::theme::*;
use eframe::egui::{self, Response, Ui};
use std::ops::RangeInclusive;
/// 表单行；默认按自身可用宽度判断 560 点断点，返回控件闭包的值。
#[allow(dead_code)] // T07B 消费。
pub fn form_row<R>(
    ui: &mut Ui,
    label: &str,
    help: Option<&str>,
    restart: bool,
    contents: impl FnOnce(&mut Ui) -> R,
) -> R {
    form_row_compact(
        ui,
        label,
        help,
        restart,
        ui.available_width() < 560.0,
        contents,
    )
}
/// 显式指定窄屏；宽窗口的 480 点模态应传 false，以保留 108 点标签列。
#[allow(dead_code)] // T07B 消费。
pub fn form_row_compact<R>(
    ui: &mut Ui,
    label: &str,
    help: Option<&str>,
    restart: bool,
    compact: bool,
    contents: impl FnOnce(&mut Ui) -> R,
) -> R {
    let label_ui = |ui: &mut Ui| {
        if !compact {
            ui.set_min_width(108.0);
        }
        ui.label(label);
        if restart {
            super::kbd(ui, "需重启");
        }
    };
    let field_ui = |ui: &mut Ui| {
        let result = contents(ui);
        if let Some(help) = help {
            ui.add(egui::Label::new(egui::RichText::new(help).small().color(TEXT_TERTIARY)).wrap());
        }
        result
    };
    if compact {
        ui.vertical(|ui| {
            label_ui(ui);
            field_ui(ui)
        })
        .inner
    } else {
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(108.0, 0.0),
                egui::Layout::top_down(egui::Align::Min),
                label_ui,
            );
            ui.vertical(field_ui).inner
        })
        .inner
    }
}
/// 36×20 开关；名称 label，支持点击、空格与 Enter，返回值含 changed 标记。
#[allow(dead_code)] // T07B 消费。
pub fn switch(ui: &mut Ui, label: &str, value: &mut bool) -> Response {
    let (rect, mut response) = ui.allocate_exact_size(egui::vec2(36.0, 20.0), egui::Sense::click());
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), *value, label)
    });
    // 开启态用主色实心；关闭态轨道用 BORDER_CONTROL，保证与表面及白色滑块均有 3:1 边界；
    // 禁用态保持更弱的 BORDER，明确不可交互。
    let fill = if !ui.is_enabled() {
        BORDER
    } else if *value {
        PRIMARY_600
    } else {
        BORDER_CONTROL
    };
    ui.painter().rect_filled(rect, 10, fill);
    let x = if *value {
        rect.right() - 10.0
    } else {
        rect.left() + 10.0
    };
    ui.painter()
        .circle_filled(egui::pos2(x, rect.center().y), 8.0, SURFACE);
    super::button::focus_ring(ui, &response);
    response
}
/// 分段选项的标题与等宽辅助档位文字。
#[allow(dead_code)] // T07B 消费。
pub struct Segment<'a> {
    /// 可见中文标题。
    pub title: &'a str,
    /// 以主题等宽小字展示的档位。
    pub detail: &'a str,
}
/// 三选一分段；索引越界时钳制为最后一项，返回本帧是否变更。
#[allow(dead_code)] // T07B 消费。
pub fn segmented(
    ui: &mut Ui,
    label: &str,
    selected: &mut usize,
    options: [Segment<'_>; 3],
) -> bool {
    let before = *selected;
    *selected = (*selected).min(2);
    let mut ids = Vec::with_capacity(3);
    let mut next_focus = None;
    egui::Frame::new()
        .fill(N100)
        .corner_radius(R_SM)
        .inner_margin(2)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for (index, option) in options.iter().enumerate() {
                    let text = format!("{} {}", option.title, option.detail);
                    let fg = if *selected == index {
                        PRIMARY_700
                    } else {
                        TEXT_SECONDARY
                    };
                    let mut job = egui::text::LayoutJob::default();
                    job.append(
                        option.title,
                        0.0,
                        egui::TextFormat {
                            font_id: egui::TextStyle::Button.resolve(ui.style()),
                            color: fg,
                            ..Default::default()
                        },
                    );
                    job.append(
                        &format!(" {}", option.detail),
                        0.0,
                        egui::TextFormat {
                            font_id: egui::FontId::monospace(
                                egui::TextStyle::Small.resolve(ui.style()).size,
                            ),
                            color: fg,
                            ..Default::default()
                        },
                    );
                    let response = ui.add(
                        egui::Button::selectable(*selected == index, job)
                            .fill(if *selected == index { SURFACE } else { N100 })
                            .min_size(egui::vec2(0.0, BTN_SM)),
                    );
                    ids.push(response.id);
                    response.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::Role::RadioButton,
                            ui.is_enabled(),
                            *selected == index,
                            format!("{label} {text}"),
                        )
                    });
                    if response.clicked() {
                        *selected = index;
                        response.request_focus();
                    }
                    if ui.is_enabled() && response.has_focus() && next_focus.is_none() {
                        let next = ui.input_mut(|input| {
                            if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight) {
                                Some((index + 1) % 3)
                            } else if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft)
                            {
                                Some((index + 2) % 3)
                            } else {
                                None
                            }
                        });
                        if let Some(next) = next {
                            *selected = next;
                            next_focus = Some(next);
                        }
                    }
                    super::button::focus_ring(ui, &response);
                }
            });
        });
    if let Some(next) = next_focus {
        ui.memory_mut(|memory| {
            memory.request_focus(ids[next]);
            // egui 已在帧开始记录方向；消费事件后仍须取消这次默认焦点移动。
            memory.move_focus(egui::FocusDirection::None);
        });
    }
    before != *selected
}
/// 整数输入；输入与原值均钳制到包含两端的范围，反向范围自动正规化。
#[allow(dead_code)] // T07B 消费。
pub fn number_input(ui: &mut Ui, label: &str, value: &mut i32, range: RangeInclusive<i32>) -> bool {
    let (a, b) = (*range.start(), *range.end());
    let range = a.min(b)..=a.max(b);
    let before = *value;
    *value = (*value).clamp(*range.start(), *range.end());
    let response = ui.add(egui::DragValue::new(value).range(range));
    response.widget_info(|| {
        let mut info = egui::WidgetInfo::drag_value(ui.is_enabled(), f64::from(*value));
        info.label = Some(label.to_owned());
        info
    });
    before != *value
}
/// 滑杆与数字框可分别给出范围；数字框仍可输入超出滑杆的有效值。
#[allow(dead_code)] // T07B 消费。
pub fn number_slider(
    ui: &mut Ui,
    label: &str,
    value: &mut i32,
    slider_range: RangeInclusive<i32>,
    input_range: RangeInclusive<i32>,
) -> bool {
    let before = *value;
    ui.horizontal(|ui| {
        ui.add(
            egui::Slider::new(value, slider_range)
                .clamping(egui::SliderClamping::Edits)
                .show_value(false)
                .text(label),
        );
        number_input(ui, label, value, input_range);
    });
    before != *value
}
/// 单行文本框；错误时使用危险描边并显示原因，通过标签关联输入框。
#[allow(dead_code)] // T07B 消费。
pub fn text_input(ui: &mut Ui, label: &str, value: &mut String, error: Option<&str>) -> Response {
    let name = ui.label(label);
    let response = ui
        .scope(|ui| {
            if error.is_some() {
                ui.visuals_mut().widgets.inactive.bg_stroke.color = DANGER_SOLID;
                ui.visuals_mut().widgets.hovered.bg_stroke.color = DANGER_SOLID;
                ui.visuals_mut().widgets.active.bg_stroke.color = DANGER_SOLID;
            }
            ui.add(egui::TextEdit::singleline(value).desired_width(ui.available_width()))
                .labelled_by(name.id)
        })
        .inner;
    if let Some(error) = error {
        ui.colored_label(DANGER_FG, error);
    }
    response
}
