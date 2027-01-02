use crate::{
    Desktop, capture, panels, settings,
    state::{self, EnginePhase},
    theme, widgets,
};
use eframe::{self, egui};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
use tianruo_core::OcrOptions;

impl Desktop {
    pub(crate) fn windows(&mut self, ctx: &egui::Context) {
        use panels::{
            legacy_modal::{self, LegacyModalAction},
            settings_modal::{self, SettingsModalAction},
        };
        self.poll_translate_test(ctx);
        match self.layer {
            state::Layer::Settings => {
                let before = self.settings_draft.clone();
                let secret_before = (
                    self.settings_secret.input.clone(),
                    self.settings_secret.clear,
                );
                #[cfg(windows)]
                let (update_status, update_version) = (
                    self.update_status.as_deref(),
                    self.update_release
                        .as_ref()
                        .map(|release| release.version.as_str()),
                );
                #[cfg(not(windows))]
                let (update_status, update_version) = (None, None);
                let meta = settings_modal::SettingsModalMeta {
                    errors: &self.settings_errors,
                    status: self.settings_status.as_deref(),
                    confirm_discard: self.settings_discard_confirm,
                    focus_keep_editing: self.settings_confirm_focus,
                    focus_cancel: self.settings_refocus_cancel,
                    update_status,
                    update_version,
                };
                let action = settings_modal::show(
                    ctx,
                    &mut self.settings_draft,
                    &self.settings,
                    &mut self.settings_secret,
                    meta,
                );
                // 两个焦点信号都只对刚渲染的这一帧有效；离开确认条后不会残留到下次打开。
                self.settings_confirm_focus = false;
                self.settings_refocus_cancel = false;
                if before != self.settings_draft
                    || secret_before
                        != (
                            self.settings_secret.input.clone(),
                            self.settings_secret.clear,
                        )
                {
                    self.settings_status = None;
                    self.settings_errors.clear();
                    // 继续编辑会收起确认条，但不应把焦点从正在编辑的控件抢到“取消”。
                    self.settings_discard_confirm = false;
                }
                match action {
                    Some(SettingsModalAction::Cancel) => {
                        if self.settings_discard_confirm {
                            // Esc/取消在确认条上表示“继续编辑”，不会误丢弃草稿。
                            self.settings_discard_confirm = false;
                            self.settings_refocus_cancel = true;
                        } else if self.settings_dirty() {
                            self.settings_discard_confirm = true;
                            self.settings_confirm_focus = true;
                        } else {
                            self.close_layer();
                        }
                    }
                    Some(SettingsModalAction::KeepEditing) => {
                        self.settings_discard_confirm = false;
                        self.settings_refocus_cancel = true;
                    }
                    Some(SettingsModalAction::DiscardChanges) => {
                        self.settings_discard_confirm = false;
                        self.close_layer();
                    }
                    Some(SettingsModalAction::Save) => {
                        // 输入框回车也会发出 Save；干净状态与禁用的保存按钮保持一致，不写盘。
                        if self.settings_dirty() {
                            self.save_settings();
                        }
                    }
                    Some(SettingsModalAction::Reset) => {
                        self.settings_draft = settings::Settings::default();
                        self.settings_secret = panels::settings_modal::SecretDraft {
                            input: String::new(),
                            saved: self
                                .translate_secret
                                .as_deref()
                                .is_some_and(|secret| !secret.is_empty()),
                            clear: false,
                        };
                        self.settings_errors.clear();
                        self.settings_status = None;
                        self.settings_discard_confirm = false;
                    }
                    Some(SettingsModalAction::Import) => self.open_import_from_settings(),
                    Some(SettingsModalAction::TestTranslate) => self.handle_test_translate(),
                    Some(SettingsModalAction::ClearSecret) => {
                        if self.settings_secret.saved {
                            self.settings_secret.clear = true;
                            self.settings_secret.input.clear();
                            self.settings_status = Some("保存设置后将清除已存密钥".into());
                        }
                    }
                    #[cfg(windows)]
                    Some(
                        action @ (SettingsModalAction::CheckUpdate
                        | SettingsModalAction::InstallUpdate),
                    ) => {
                        self.handle_update_action(action);
                    }
                    Some(SettingsModalAction::Browse) => {
                        match tianruo_windows_platform::pick_directory(None) {
                            Ok(Some(path)) => {
                                self.settings_draft.directory = path.to_string_lossy().into_owned();
                                self.settings_status = None;
                                self.settings_errors.clear();
                            }
                            Ok(None) => {}
                            Err(error) => self.settings_status = Some(error.to_string()),
                        }
                    }
                    None => {}
                }
            }
            state::Layer::Import => {
                if self.legacy_preview.poll() {
                    ctx.request_repaint_after(Duration::from_millis(50));
                }
                let current = self
                    .engine
                    .as_ref()
                    .filter(|_| matches!(self.phase, EnginePhase::Ready))
                    .map_or_else(OcrOptions::default, |engine| engine.options);
                match legacy_modal::show(ctx, &mut self.legacy_path, &self.legacy_preview, current)
                {
                    Some(LegacyModalAction::Cancel) => self.leave_import_layer(),
                    Some(LegacyModalAction::PathChanged) => self.legacy_preview.clear(),
                    Some(LegacyModalAction::Read) => self
                        .legacy_preview
                        .request(PathBuf::from(&self.legacy_path)),
                    Some(LegacyModalAction::Browse) => {
                        match tianruo_windows_platform::pick_legacy_config_file(None) {
                            Ok(Some(path)) => {
                                self.legacy_path = path.to_string_lossy().into_owned();
                                self.legacy_preview.clear();
                            }
                            Ok(None) => {}
                            Err(error) => self.legacy_preview.error = Some(error.to_string()),
                        }
                    }
                    Some(LegacyModalAction::Apply) => {
                        let applied = if let (EnginePhase::Ready, Some(engine), Some(config)) =
                            (&self.phase, &mut self.engine, self.legacy_preview.config)
                        {
                            engine.options = config.apply_to(engine.options);
                            self.legacy_preview.clear();
                            true
                        } else {
                            self.legacy_preview.status = Some("OCR 引擎尚未就绪，无法应用参数");
                            false
                        };
                        if applied {
                            // 来自设置时只退回设置并保留草稿；独立导入则回主界面。
                            self.leave_import_layer();
                            self.toast.show("旧版参数已应用到当前会话");
                        }
                    }
                    None => {}
                }
            }
            state::Layer::None => {}
        }
        // 所有次级层和复制共用唯一短提示绘制位置。
        self.toast.paint(ctx);
    }

    /// 工作区宽屏并排；中窄屏覆盖绘制，编辑区始终保留整块宽度。
    pub(crate) fn workspace(
        &mut self,
        ui: &mut egui::Ui,
        breakpoint: panels::action_bar::Breakpoint,
    ) -> Option<panels::action_bar::Action> {
        let workspace = ui.available_rect_before_wrap();
        let wide = breakpoint == panels::action_bar::Breakpoint::Wide;
        let mut editor_rect = workspace;
        let mut drawer_rect = workspace.shrink2(egui::vec2(theme::SPACE_4, theme::SPACE_2));
        drawer_rect.set_left((drawer_rect.right() - theme::DRAWER_WIDTH).max(drawer_rect.left()));
        if breakpoint == panels::action_bar::Breakpoint::Narrow {
            // 最窄档占整窗高度，左侧保留可点击关闭的区域；不改编辑器布局。
            let viewport = ui.ctx().content_rect();
            drawer_rect.set_top(viewport.top() + theme::SPACE_2);
            drawer_rect.set_bottom(viewport.bottom() - theme::SPACE_2);
        }
        if self.show_history && wide {
            // editor_card 自带左右 SPACE_4；让可见卡片与抽屉相隔 SPACE_3。
            editor_rect.set_right(drawer_rect.left() - theme::SPACE_3 + theme::SPACE_4);
        }
        let editor = ui.scope_builder(
            egui::UiBuilder::new()
                .scope_id(egui::Id::unique("main_editor"))
                .max_rect(editor_rect)
                .accessibility_label("编辑工作区")
                .accessibility_role(egui::accesskit::Role::Group),
            |ui| {
                ui.set_min_size(editor_rect.size());
                panels::editor_card::editor_card(ui, self, breakpoint)
            },
        );
        editor
            .response
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Group, true, "编辑工作区"));
        if self.show_history {
            let entries: Vec<_> = self.history.iter().rev().cloned().collect();
            let now = Instant::now();
            let local = tianruo_windows_platform::local_now();
            let draw = |ui: &mut egui::Ui| {
                let drawer = ui.scope_builder(
                    egui::UiBuilder::new()
                        .scope_id(egui::Id::unique("history_drawer"))
                        .max_rect(ui.max_rect())
                        .accessibility_label("历史抽屉")
                        .accessibility_role(egui::accesskit::Role::Group),
                    |ui| {
                        ui.set_min_size(ui.available_size());
                        panels::history_drawer::show(ui, &entries, now, local)
                    },
                );
                drawer
                    .response
                    .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Group, true, "历史抽屉"));
                drawer.inner
            };
            let mut accept_action = true;
            let action = if wide {
                ui.scope_builder(egui::UiBuilder::new().max_rect(drawer_rect), draw)
                    .inner
            } else {
                let overlay_id = egui::Id::unique("history_overlay");
                let was_visible = ui.ctx().memory(|memory| {
                    memory.areas().visible_last_frame(&egui::LayerId::new(
                        egui::Order::Foreground,
                        overlay_id,
                    ))
                });
                // 抽屉首次出现的这一帧不接收条目动作：避免打开抽屉的那次点击同时落到
                // 刚覆盖上来的条目上（窄窗操作栏按钮与抽屉区域重叠时尤其明显）。
                accept_action = was_visible;
                let action = egui::Area::new(overlay_id)
                    .order(egui::Order::Foreground)
                    .fixed_pos(drawer_rect.min)
                    .movable(false)
                    .show(ui.ctx(), |ui| {
                        ui.set_min_size(drawer_rect.size());
                        ui.set_max_size(drawer_rect.size());
                        draw(ui)
                    })
                    .inner;
                if breakpoint == panels::action_bar::Breakpoint::Narrow {
                    // 全高覆盖会挡住操作栏，在左侧保留区域提供具名关闭入口。
                    let close = egui::Area::new(egui::Id::unique("history_overlay_close"))
                        .order(egui::Order::Foreground)
                        .fixed_pos(
                            drawer_rect.min - egui::vec2(theme::BTN_MD + theme::SPACE_1, 0.0),
                        )
                        .movable(false)
                        .show(ui.ctx(), |ui| {
                            widgets::button::icon_button(ui, widgets::icons::CLOSE, "关闭历史")
                        });
                    if close.inner.clicked() {
                        self.show_history = false;
                    }
                }
                // 首次打开的点击来自操作栏；之后整窗外部点击都关闭覆盖层。
                if was_visible
                    && ui.input(|input| {
                        input.pointer.any_click()
                            && input
                                .pointer
                                .interact_pos()
                                .is_some_and(|pos| !drawer_rect.contains(pos))
                    })
                {
                    self.show_history = false;
                }
                action
            };
            let action = if accept_action { action } else { None };
            self.handle_history_action(action, ui.ctx());
            if breakpoint != panels::action_bar::Breakpoint::Wide
                && matches!(action, Some(crate::history::HistoryAction::Load(_)))
            {
                // 中窄屏抽屉覆盖编辑区，载入后必须自动关闭，否则看不到结果。
                self.show_history = false;
                ui.ctx().request_repaint();
            }
        }
        editor.inner
    }
}

impl eframe::App for Desktop {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.trim_history();
        if self.layer != state::Layer::None
            || (self.show_history
                && ctx
                    .input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)))
        {
            self.show_history = false;
        }
        self.poll_engine(ctx);
        #[cfg(windows)]
        self.poll_shell(ctx, _frame);
        match self.capture.poll(ctx) {
            Ok(Some(image)) => {
                self.begin_request();
                self.submit_image(image);
            }
            Ok(None) => {}
            Err(error) => self.operation_failed(format!("截图失败：{error}")),
        }
        if !matches!(self.capture, capture::Capture::Idle) {
            let model = self.feedback_model();
            self.sync_shell_status(&model);
            return;
        }
        self.hovering_files = ctx.input(|input| !input.raw.hovered_files.is_empty());
        let files = ctx.input_mut(|input| std::mem::take(&mut input.raw.dropped_files));
        if let Some(file) = files.last() {
            if self.table_mode {
                self.drop_table_image(file.path());
            } else {
                self.drop_image(file.path());
            }
        }
        self.poll_image(ctx);
        self.poll_ocr(ctx);
        self.poll_table(ctx);
        self.poll_translate(ctx);
        #[cfg(windows)]
        self.poll_update(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        if matches!(self.capture, capture::Capture::Idle) {
            panels::editor_card::hover_overlay(ui, self.hovering_files);
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::CANVAS))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                if !matches!(self.capture, capture::Capture::Idle) {
                    return;
                }
                let breakpoint = panels::action_bar::breakpoint_for_width(ui.available_width());
                let model = self.feedback_model();
                panels::header::header(ui, &model.pill, breakpoint);
                let (label, enabled, busy, tooltip) = self.translate_control();
                let action = panels::action_bar::action_bar(
                    ui,
                    breakpoint,
                    self.can_capture(),
                    !self.text.is_empty(),
                    panels::action_bar::TableControls {
                        mode: self.table_mode,
                        has_result: self.table_result.is_some(),
                    },
                    &self.capture_tooltip(),
                    panels::action_bar::TranslateControl {
                        label,
                        enabled,
                        busy,
                        tooltip: &tooltip,
                    },
                );
                self.handle_ui_action(action, ui.ctx(), frame);
                // 反馈区可滚动，最多占剩余高度三分之一；最小窗口仍能进入原生编辑。
                let action = egui::ScrollArea::vertical()
                    .id_salt("feedback_scroll")
                    .max_height(ui.available_height() / 3.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        panels::feedback::area(ui, &model, &self.toast, &mut self.detail_open)
                    })
                    .inner;
                self.handle_feedback_action(action, &model);
                // INTEGRATION(T06B)：沿用主窗口四段布局，只在工作区接入抽屉。
                let action = self.workspace(ui, breakpoint);
                self.handle_ui_action(action, ui.ctx(), frame);
                self.windows(ui.ctx());
                self.sync_shell_status(&model);
            });
    }
}
