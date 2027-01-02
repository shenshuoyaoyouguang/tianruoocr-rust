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
use tianruo_translate::{TranslateProvider, TranslateTarget};

/// 由 Desktop 处理的设置操作；恢复默认只替换草稿。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsModalAction {
    Cancel,
    Save,
    Reset,
    Import,
    Browse,
    TestTranslate,
    ClearSecret,
    /// 关闭确认条：继续编辑当前草稿。
    KeepEditing,
    /// 用户明确放弃未保存的修改后再关闭设置。
    DiscardChanges,
    #[cfg(windows)]
    CheckUpdate,
    #[cfg(windows)]
    InstallUpdate,
}

/// 设置窗口的密钥草稿：输入值不进入 `Settings`，只写凭据管理器。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SecretDraft {
    /// 本次新输入的密钥；空串表示不修改已存值。
    pub input: String,
    /// 凭据管理器中是否已有密钥。
    pub saved: bool,
    /// 用户点击了「清除密钥」，保存后生效。
    pub clear: bool,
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
            // 紧凑窗底栏是两行（状态 + 按钮），比单行多约 27px，必须一并扣除，
            // 否则 420×360 下整个模态会高出视口约 11px、顶部圆角被裁掉。
            let chrome = if compact { 203.0 } else { 176.0 };
            let height = (screen.height() - chrome).max(SPACE_6);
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
        .show(ui, |ui| {
            // 底栏最多两行按钮高度；限制可用高度，防止内部右对齐布局把整条底栏撑高。
            ui.set_max_height(BTN_LG * 2.0);
            contents(ui)
        })
        .inner
}

/// 翻译相关状态就近显示在密钥行下方，避免滚动后看不到结果。
pub(crate) fn is_translate_status(status: &str) -> bool {
    status.starts_with("测试翻译")
        || status.starts_with("翻译连接")
        || status.starts_with("正在测试翻译")
        || status.starts_with("保存设置后将清除已存密钥")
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

/// 设置模态的只读视图状态；打包传入，避免 `show` 参数继续膨胀。
#[derive(Clone, Copy, Debug, Default)]
pub struct SettingsModalMeta<'a> {
    /// 保存校验产生的字段错误。
    pub errors: &'a [FieldError],
    /// 保存/测试翻译等短反馈；只把有界文案放到底栏。
    pub status: Option<&'a str>,
    /// 脏状态取消时是否显示“放弃未保存的修改？”确认条。
    pub confirm_discard: bool,
    /// 软件更新状态文案（仅 Windows 使用）。
    pub update_status: Option<&'a str>,
    /// 可安装的新版本号（仅 Windows 使用）。
    pub update_version: Option<&'a str>,
}

/// 绘制草稿，不访问用户配置；字段错误由保存校验提供。
pub fn show(
    ctx: &egui::Context,
    draft: &mut Settings,
    saved: &Settings,
    secret: &mut SecretDraft,
    meta: SettingsModalMeta<'_>,
) -> Option<SettingsModalAction> {
    let SettingsModalMeta {
        errors,
        status,
        confirm_discard,
        update_status,
        update_version,
    } = meta;
    #[cfg(not(windows))]
    let _ = (update_status, update_version);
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
                        if let Some(status) = status.filter(|status| {
                            !status.starts_with("已保存") && !is_translate_status(status)
                        }) {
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
                        ui.label(egui::RichText::new("翻译").strong());
                        row(
                            ui,
                            compact,
                            "翻译服务",
                            "启用后文字会发送到所选服务；谷歌为免密钥的非官方接口，可能限流或变更。",
                            false,
                            |ui| {
                                let mut selected = TranslateProvider::ALL
                                    .iter()
                                    .position(|provider| *provider == draft.translate_provider)
                                    .unwrap_or(1);
                                widgets::segmented(
                                    ui,
                                    "翻译服务",
                                    &mut selected,
                                    [
                                        widgets::Segment {
                                            title: "关闭",
                                            detail: "off",
                                        },
                                        widgets::Segment {
                                            title: "谷歌",
                                            detail: "google",
                                        },
                                        widgets::Segment {
                                            title: "百度",
                                            detail: "baidu",
                                        },
                                    ],
                                );
                                draft.translate_provider = TranslateProvider::ALL[selected];
                            },
                        );
                        row(
                            ui,
                            compact,
                            "目标语言",
                            "自动：中文翻成英文，其它语言翻成中文。",
                            false,
                            |ui| {
                                let label = ui.label("翻译目标语言");
                                egui::ComboBox::from_id_salt("translate_target")
                                    .selected_text(draft.translate_target.label())
                                    .width(ui.available_width())
                                    .show_ui(ui, |ui| {
                                        for target in TranslateTarget::ALL {
                                            ui.selectable_value(
                                                &mut draft.translate_target,
                                                target,
                                                format!(
                                                    "{}（{}）",
                                                    target.label(),
                                                    target.as_str()
                                                ),
                                            );
                                        }
                                    })
                                    .response
                                    .labelled_by(label.id);
                            },
                        );
                        row(
                            ui,
                            compact,
                            "AppID",
                            "百度翻译开放平台应用的 AppID；谷歌翻译不需要填写。",
                            false,
                            |ui| {
                                let label = ui.label("翻译 AppID");
                                let input = ui
                                    .add(
                                        egui::TextEdit::singleline(&mut draft.translate_app_id)
                                            .desired_width(ui.available_width())
                                            .hint_text("翻译 AppID"),
                                    )
                                    .labelled_by(label.id);
                                if input.lost_focus()
                                    && ui.input(|i| i.key_pressed(egui::Key::Enter))
                                {
                                    action = Some(Save);
                                }
                                field_error(ui, errors, "translate_app_id");
                            },
                        );
                        row(
                            ui,
                            compact,
                            "密钥",
                            "百度翻译密钥，只保存在 Windows 凭据管理器；谷歌翻译不需要填写。",
                            false,
                            |ui| {
                                let label = ui.label("翻译密钥");
                                let hint = if secret.clear {
                                    "保存后清除已存密钥"
                                } else if secret.saved && secret.input.is_empty() {
                                    "已保存，输入新密钥可覆盖"
                                } else {
                                    "翻译密钥"
                                };
                                ui.add(
                                    egui::TextEdit::singleline(&mut secret.input)
                                        .password(true)
                                        .desired_width(ui.available_width())
                                        .hint_text(hint),
                                )
                                .labelled_by(label.id);
                                ui.horizontal(|ui| {
                                    if widgets::secondary_button(ui, "测试翻译").clicked() {
                                        action = Some(TestTranslate);
                                    }
                                    let can_clear = secret.saved && !secret.clear;
                                    if ui
                                        .add_enabled_ui(can_clear, |ui| {
                                            widgets::ghost_button(ui, "清除密钥")
                                        })
                                        .inner
                                        .clicked()
                                    {
                                        action = Some(ClearSecret);
                                    }
                                });
                                if let Some(status) =
                                    status.filter(|status| is_translate_status(status))
                                {
                                    let color = if status.starts_with("测试翻译失败") {
                                        DANGER_FG
                                    } else if status.starts_with("翻译连接正常") {
                                        SUCCESS_FG
                                    } else {
                                        TEXT_SECONDARY
                                    };
                                    ui.colored_label(color, status);
                                }
                            },
                        );
                        row(
                            ui,
                            compact,
                            "隐私确认",
                            "默认开启；取消勾选后翻译入口禁用。文字会发送至所选翻译服务。",
                            false,
                            |ui| {
                                let target = match draft.translate_provider {
                                    TranslateProvider::Google => "谷歌翻译",
                                    TranslateProvider::Baidu => "百度翻译",
                                    TranslateProvider::Off => "翻译服务",
                                };
                                widgets::switch(
                                    ui,
                                    &format!("我已知晓文字将发送至{target}"),
                                    &mut draft.translate_consent,
                                );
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
                        #[cfg(windows)]
                        {
                            ui.separator();
                            ui.label(egui::RichText::new("软件更新").strong());
                            ui.label(format!("当前版本 v{}", env!("CARGO_PKG_VERSION")));
                            if let Some(status) = update_status {
                                ui.label(status);
                            }
                            if let Some(version) = update_version {
                                if widgets::primary_button(ui, &format!("下载并安装 v{version}")).clicked() {
                                    action = Some(InstallUpdate);
                                }
                            } else if widgets::secondary_button(ui, "检查更新").clicked() {
                                action = Some(CheckUpdate);
                            }
                        }
                    })
                });
            // 密钥草稿也属于未保存修改；只改密钥时底栏不能仍显示“已同步”。
            let dirty = draft.dirty(saved) || !secret.input.is_empty() || secret.clear;
            footer(ui, |ui| {
                let confirm_focus_id = ui.make_persistent_id("settings_confirm_autofocus");
                // 桌面宽度用单行（状态 + 右对齐按钮）；紧凑窗固定为两行（状态一行、按钮一行），
                // 每行显式固定高度，避免 with_layout 占用剩余高度把底栏撑高。
                let single_row = !compact;
                if confirm_discard {
                    // 脏状态下取消/Esc 先进入确认条，避免误触丢失多处设置。
                    if single_row {
                        ui.allocate_ui_with_layout(
                            egui::vec2(ui.available_width(), BTN_LG),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.colored_label(WARN_FG, "放弃未保存的修改？");
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| confirm_buttons(ui, &mut action, confirm_focus_id),
                                );
                            },
                        );
                    } else {
                        ui.colored_label(WARN_FG, "放弃未保存的修改？");
                        ui.add_space(SPACE_1);
                        ui.allocate_ui_with_layout(
                            egui::vec2(ui.available_width(), BTN_LG),
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| confirm_buttons(ui, &mut action, confirm_focus_id),
                        );
                    }
                    return;
                }
                // 离开确认条后的第一帧把焦点交还“取消”，键盘用户不会失去位置。
                let returned_from_confirm = ui.data_mut(|data| {
                    let was = data
                        .get_persisted::<bool>(confirm_focus_id)
                        .unwrap_or(false);
                    data.insert_persisted(confirm_focus_id, false);
                    was
                });
                // 仅将有界的短反馈放到底栏，长错误不能挤走下一行按钮。
                let (color, message) = match status {
                    Some(message) if message.starts_with("已保存") => (SUCCESS_FG, message),
                    Some(message) if message.starts_with("保存设置失败：") => {
                        (DANGER_FG, "保存失败，详情见正文")
                    }
                    _ if !errors.is_empty() => (DANGER_FG, "请检查标出的设置项"),
                    _ if dirty => (WARN_FG, "有未保存的修改"),
                    _ => (TEXT_TERTIARY, "设置已与保存值同步"),
                };
                if single_row {
                    ui.allocate_ui_with_layout(
                        egui::vec2(ui.available_width(), BTN_LG),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.colored_label(color, message);
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    normal_footer_buttons(
                                        ui,
                                        &mut action,
                                        dirty,
                                        returned_from_confirm,
                                    );
                                },
                            );
                        },
                    );
                } else {
                    // 极窄窗（低于支持的最小宽度）：状态单独一行、按钮右对齐下一行。
                    ui.colored_label(color, message);
                    ui.add_space(SPACE_1);
                    ui.allocate_ui_with_layout(
                        egui::vec2(ui.available_width(), BTN_LG),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            normal_footer_buttons(ui, &mut action, dirty, returned_from_confirm);
                        },
                    );
                }
            });
            action
        },
    )
}

/// 确认条按钮组；调用方负责把 `ui` 布局设为右到左。
fn confirm_buttons(
    ui: &mut egui::Ui,
    action: &mut Option<SettingsModalAction>,
    confirm_focus_id: egui::Id,
) {
    if widgets::button(
        ui,
        "放弃修改",
        widgets::ButtonKind::Danger,
        widgets::ButtonSize::Md,
    )
    .clicked()
    {
        *action = Some(SettingsModalAction::DiscardChanges);
    }
    let keep_editing = widgets::secondary_button(ui, "继续编辑");
    // 确认条首次出现时把焦点交给安全的“继续编辑”，避免焦点悬空或误触放弃。
    let first_frame = ui.data_mut(|data| {
        !data
            .get_persisted::<bool>(confirm_focus_id)
            .unwrap_or(false)
    });
    if first_frame {
        keep_editing.request_focus();
    }
    ui.data_mut(|data| {
        data.insert_persisted(confirm_focus_id, true);
    });
    if keep_editing.clicked() {
        *action = Some(SettingsModalAction::KeepEditing);
    }
}

/// 正常底栏按钮组；调用方负责把 `ui` 布局设为右到左。
fn normal_footer_buttons(
    ui: &mut egui::Ui,
    action: &mut Option<SettingsModalAction>,
    dirty: bool,
    returned_from_confirm: bool,
) {
    // 显式禁用态不叠加 disabled_alpha，保持禁用文字/边框清晰可辨。
    if widgets::primary_button_enabled(ui, "保存设置", dirty).clicked() {
        *action = Some(SettingsModalAction::Save);
    }
    let cancel = widgets::secondary_button(ui, "取消");
    if returned_from_confirm {
        cancel.request_focus();
    }
    if cancel.clicked() {
        *action = Some(SettingsModalAction::Cancel);
    }
    if widgets::ghost_button(ui, "恢复默认").clicked() {
        *action = Some(SettingsModalAction::Reset);
    }
}
