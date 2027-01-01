//! 480 点设置模态；主窗口不足 560 点时留出两侧 12 点，表单上下排列。
//! 只编辑草稿并返回动作，Desktop 校验成功后才保存；标题、底栏固定，正文滚动。
//! INTEGRATION(T03B/T04B)：入口由 Desktop 接线；简短保存反馈固定在底栏，完整错误留在正文。

use crate::{
    settings::{FieldError, Settings},
    theme::*,
    widgets,
};
use eframe::egui;
use tianruo_paddle_ocr::ModelSize;

/// 由 Desktop 处理的设置操作；恢复默认只替换草稿。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsModalAction {
    Cancel,
    Save,
    Reset,
    Import,
    Browse,
}

/// 共用模态外壳；忽略遮罩点击，只接受关闭按钮或 Esc。
pub(super) fn modal<A: Copy>(
    ctx: &egui::Context,
    id: &'static str,
    title: &str,
    cancel: A,
    contents: impl FnOnce(&mut egui::Ui, bool, f32) -> Option<A>,
) -> Option<A> {
    let screen = ctx.content_rect();
    let compact = screen.width() < 560.0;
    let width = MODAL_WIDTH.min((screen.width() - SPACE_6).max(0.0));
    let response = egui::Modal::new(egui::Id::unique(id))
        .frame(
            egui::Frame::new()
                .inner_margin(egui::Margin::ZERO)
                .outer_margin(egui::Margin::ZERO)
                .fill(SURFACE)
                .corner_radius(R_LG)
                .shadow(SHADOW_DIALOG),
        )
        .backdrop_color(MODAL_DIM)
        .show(ctx, |ui| {
            ui.set_width(width);
            let mut action = None;
            padded(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(title)
                            .text_style(style_dialog_title())
                            .line_height(Some(DIALOG_TITLE_LINE_H)),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if widgets::icon_button(ui, "×", "关闭").clicked() {
                            action = Some(cancel);
                        }
                    });
                });
            });
            ui.separator();
            // 为标题、两行底栏及外侧留白预留高度。
            let height = (screen.height() - SPACE_6 - BTN_MD - SPACE_8 * 2.0 - BTN_MD - SPACE_6)
                .max(SPACE_6);
            action.or_else(|| contents(ui, compact, height))
        });
    if response.is_top_modal
        && !response.any_popup_open
        && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
    {
        Some(cancel)
    } else {
        response.inner
    }
}

pub(super) fn padded<R>(ui: &mut egui::Ui, contents: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(SPACE_5 as i8, SPACE_3 as i8))
        .show(ui, contents)
        .inner
}

pub(super) fn footer<R>(ui: &mut egui::Ui, contents: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.separator();
    egui::Frame::new()
        .fill(N25)
        .inner_margin(egui::Margin::symmetric(SPACE_5 as i8, SPACE_3 as i8))
        .show(ui, contents)
        .inner
}

fn field_error(ui: &mut egui::Ui, errors: &[FieldError], field: &str) {
    for error in errors.iter().filter(|error| error.field == field) {
        ui.colored_label(DANGER_FG, &error.message);
    }
}

fn row<R>(
    ui: &mut egui::Ui,
    compact: bool,
    label: &str,
    help: &str,
    restart: bool,
    contents: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    widgets::form_row_compact(ui, label, Some(help), restart, compact, contents)
}

/// 绘制草稿，不访问用户配置；字段错误由保存校验提供。
pub fn show(
    ctx: &egui::Context,
    draft: &mut Settings,
    saved: &Settings,
    errors: &[FieldError],
    status: Option<&str>,
) -> Option<SettingsModalAction> {
    use SettingsModalAction::*;
    modal(
        ctx,
        "settings_modal",
        "设置",
        Cancel,
        |ui, compact, height| {
            let mut action = None;
            egui::ScrollArea::vertical()
                .id_salt("settings_body")
                .auto_shrink([false, false])
                .min_scrolled_height(SPACE_6)
                .max_height(height)
                .show(ui, |ui| {
                    padded(ui, |ui| {
                        if let Some(status) = status.filter(|status| !status.starts_with("已保存"))
                        {
                            ui.label(status);
                        }
                        ui.label(egui::RichText::new("识别引擎").strong());
                        row(
                            ui,
                            compact,
                            "模型档位",
                            match draft.model {
                                ModelSize::Tiny => "体积更小，适合快速识别。",
                                ModelSize::Small => "速度与准确率均衡，推荐日常使用。",
                                ModelSize::Medium => "优先识别准确率，需要更多计算时间。",
                            },
                            true,
                            |ui| {
                                let mut selected = ModelSize::ALL
                                    .iter()
                                    .position(|size| *size == draft.model)
                                    .unwrap_or(1);
                                widgets::segmented(
                                    ui,
                                    "模型档位",
                                    &mut selected,
                                    [
                                        widgets::Segment {
                                            title: "轻量",
                                            detail: "tiny",
                                        },
                                        widgets::Segment {
                                            title: "均衡",
                                            detail: "small",
                                        },
                                        widgets::Segment {
                                            title: "精准",
                                            detail: "medium",
                                        },
                                    ],
                                );
                                draft.model = ModelSize::ALL[selected];
                            },
                        );
                        row(
                            ui,
                            compact,
                            "模型目录",
                            "留空使用程序旁的 models/；TIANRUO_PADDLE_MODELS 优先。",
                            true,
                            |ui| {
                                let label = ui.label("模型目录");
                                let input = ui
                                    .add(
                                        egui::TextEdit::singleline(&mut draft.directory)
                                            .desired_width(ui.available_width())
                                            .hint_text("模型目录"),
                                    )
                                    .labelled_by(label.id);
                                if input.lost_focus()
                                    && ui.input(|i| i.key_pressed(egui::Key::Enter))
                                {
                                    action = Some(Save);
                                }
                                if widgets::secondary_button(ui, "浏览…").clicked() {
                                    action = Some(Browse);
                                }
                                field_error(ui, errors, "directory");
                            },
                        );
                        row(
                            ui,
                            compact,
                            "CPU 线程数",
                            "0 为自动；可设置 0–256。",
                            true,
                            |ui| {
                                let mut value = draft.cpu_threads.min(i32::MAX as usize) as i32;
                                widgets::number_input(ui, "CPU 线程数", &mut value, 0..=256);
                                draft.cpu_threads = value as usize;
                                field_error(ui, errors, "cpu_threads");
                            },
                        );
                        ui.separator();
                        ui.label(egui::RichText::new("输出").strong());
                        row(
                            ui,
                            compact,
                            "自动复制",
                            "识别成功后复制文字。",
                            false,
                            |ui| {
                                widgets::switch(ui, "识别成功后自动复制", &mut draft.auto_copy);
                            },
                        );
                        row(
                            ui,
                            compact,
                            "追加换行",
                            "自动复制时在末尾添加换行。",
                            false,
                            |ui| {
                                ui.horizontal(|ui| {
                                    // 设计稿的从属项缩进 48 点，由间距令牌派生。
                                    ui.add_space(SPACE_6 * 2.0 - ui.spacing().item_spacing.x);
                                    ui.add_enabled_ui(draft.auto_copy, |ui| {
                                        widgets::switch(
                                            ui,
                                            "自动复制时在末尾添加换行",
                                            &mut draft.append_newline,
                                        );
                                    });
                                });
                            },
                        );
                        row(
                            ui,
                            compact,
                            "合并断行",
                            "识别完成后自动整理分行文字。",
                            false,
                            |ui| {
                                widgets::switch(ui, "识别后自动合并断行", &mut draft.merge_lines);
                            },
                        );
                        ui.separator();
                        ui.label(egui::RichText::new("数据").strong());
                        row(
                            ui,
                            compact,
                            "历史保留条数",
                            "1–1000 条，仅保留本次会话。",
                            false,
                            |ui| {
                                let mut value = draft.history_limit.min(i32::MAX as usize) as i32;
                                widgets::number_input(ui, "历史条数", &mut value, 1..=1000);
                                draft.history_limit = value as usize;
                                field_error(ui, errors, "history_limit");
                            },
                        );
                        ui.separator();
                        ui.label(egui::RichText::new("高级").strong());
                        if widgets::secondary_button(ui, "从旧版天若 OCR 导入检测参数…").clicked()
                        {
                            action = Some(Import);
                        }
                    })
                });
            footer(ui, |ui| {
                // 仅将有界的短反馈放到底栏，长错误不能挤走下一行按钮。
                let (color, message) = match status {
                    Some(message) if message.starts_with("已保存") => (SUCCESS_FG, message),
                    Some(message) if message.starts_with("保存设置失败：") => {
                        (DANGER_FG, "保存失败，请查看上方原因")
                    }
                    _ if !errors.is_empty() => (DANGER_FG, "请检查标出的设置项"),
                    _ if draft.dirty(saved) => (WARN_FG, "有未保存的修改"),
                    _ => (TEXT_TERTIARY, "设置已与保存值同步"),
                };
                ui.colored_label(color, message);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if widgets::primary_button(ui, "保存设置").clicked() {
                        action = Some(Save);
                    }
                    if widgets::secondary_button(ui, "取消").clicked() {
                        action = Some(Cancel);
                    }
                    if widgets::ghost_button(ui, "恢复默认").clicked() {
                        action = Some(Reset);
                    }
                });
            });
            action
        },
    )
}
