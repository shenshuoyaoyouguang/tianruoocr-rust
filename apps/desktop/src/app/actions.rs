use crate::{
    Desktop, Engine, TranslateState, clipboard, editor,
    history::HistoryAction,
    panels, settings,
    state::{self, EngineFailure, EnginePhase, FeedbackInput, FeedbackModel},
    widgets,
};
use eframe::egui;
use std::sync::Arc;
use tianruo_paddle_ocr::ModelSize;

impl Desktop {
    pub(crate) fn feedback_model(&self) -> FeedbackModel {
        let mut warnings = Vec::new();
        #[cfg(windows)]
        {
            warnings.extend(self.shell.warnings.iter().cloned());
            if !self.capture_available {
                warnings.push(state::DPI_WARNING.into());
            }
        }
        warnings.retain(|warning| !self.dismissed_warnings.contains(warning));
        let size = self.engine.as_ref().map_or_else(
            || self.settings.model().ok().map(|value| value.0),
            |engine| Some(engine.size),
        );
        let tier = match size {
            Some(ModelSize::Tiny) => "轻量 tiny",
            Some(ModelSize::Small) => "均衡 small",
            Some(ModelSize::Medium) => "精准 medium",
            None => "未配置",
        };
        let mut model = FeedbackModel::derive(&FeedbackInput {
            phase: &self.phase,
            recognizing: self.pending.is_some() && self.recognizing,
            reading_image: self.pending.is_some() && self.decoding.is_some(),
            cancellation_supported: true,
            last_completion: self.last_completion.as_ref(),
            warnings: &warnings,
            model_name: "PP-OCRv6",
            model_tier: tier,
            threads: self
                .engine
                .as_ref()
                .map_or(self.settings.cpu_threads, |engine| engine.threads),
            capture_available: self.capture_available,
            has_text: !self.text.is_empty(),
            progress_percent: self.progress_percent,
        });
        if self.retry_image.is_none() && self.retry_path.is_none() {
            for alert in &mut model.alerts {
                alert
                    .actions
                    .retain(|action| *action != state::AlertAction::RetryRequest);
            }
        }
        model.alerts.extend(self.operation_alerts.iter().cloned());
        if let Some(path) = &self.queued_drop {
            model.alerts.push(state::AlertModel {
                severity: state::AlertSeverity::Info,
                title: None,
                body: format!("模型加载完成后自动识别：{}", path.display()),
                mono_paths: Vec::new(),
                actions: Vec::new(),
                dismissible: false,
            });
        }
        model
    }
    pub(crate) fn operation_failed(&mut self, message: String) {
        self.push_operation_alert(state::AlertSeverity::Danger, message);
    }
    pub(crate) fn operation_warning(&mut self, message: String) {
        self.push_operation_alert(state::AlertSeverity::Warning, message);
    }
    pub(crate) fn push_operation_alert(&mut self, severity: state::AlertSeverity, message: String) {
        self.operation_alerts.push(state::AlertModel {
            severity,
            title: None,
            body: message,
            mono_paths: Vec::new(),
            actions: Vec::new(),
            dismissible: true,
        });
    }
    pub(crate) fn handle_feedback_action(
        &mut self,
        action: Option<panels::feedback::FeedbackAction>,
        model: &FeedbackModel,
    ) {
        use panels::feedback::FeedbackAction;
        match action {
            Some(FeedbackAction::RetryLoad) => self.reload_engine(Engine::load),
            Some(FeedbackAction::CancelRecognition) => self.cancel_ocr(),
            Some(FeedbackAction::RetryRequest) => {
                if let Some(image) = self.retry_image.take() {
                    self.begin_request();
                    self.submit_image(image);
                } else if let Some(path) = self.retry_path.clone() {
                    self.drop_image(&path);
                }
            }
            Some(FeedbackAction::RevealModelDir) => {
                let root = match &self.phase {
                    EnginePhase::Failed(EngineFailure::ModelMissing { root, .. }) => {
                        Ok(root.clone())
                    }
                    _ => self.settings.model().map(|(_, root)| root),
                };
                match root {
                    Ok(root) => self
                        .accept_reveal_result(tianruo_windows_platform::reveal_in_explorer(&root)),
                    Err(error) => self.operation_failed(format!("无法检查模型目录：{error}")),
                }
            }
            Some(FeedbackAction::Dismiss(index)) => {
                let Some(alert) = model.alerts.get(index).filter(|alert| alert.dismissible) else {
                    return;
                };
                if let Some(index) = self
                    .operation_alerts
                    .iter()
                    .position(|candidate| candidate == alert)
                {
                    self.operation_alerts.remove(index);
                } else if self
                    .last_completion
                    .as_ref()
                    .and_then(|view| view.alert(!self.text.is_empty()))
                    .is_some_and(|mut candidate| {
                        if self.retry_image.is_none() && self.retry_path.is_none() {
                            candidate.actions.clear();
                        }
                        candidate == *alert
                    })
                {
                    self.last_completion = None;
                } else {
                    self.dismissed_warnings.push(alert.body.clone());
                }
            }
            None => {}
        }
    }
    pub(crate) fn accept_reveal_result(&mut self, result: Result<(), tianruo_core::OcrError>) {
        if let Err(error) = result {
            self.operation_failed(format!("无法打开模型目录：{error}"));
        }
    }

    /// 所有复制入口的唯一出口：成功显示统一短提示，失败按来源给出横幅。
    /// 字符数按实际写入剪贴板的内容计算；提示只包含原因和下一步，不回显识别文本。
    pub(crate) fn copy_with_feedback(
        &mut self,
        ctx: &egui::Context,
        text: &str,
        auto: bool,
    ) -> bool {
        match self.write_clipboard(ctx, text) {
            Ok(()) => {
                self.toast.show_kind(
                    widgets::ToastKind::Success,
                    format!("已复制 {} 个字符", text.chars().count()),
                );
                true
            }
            Err(error) if auto => {
                self.operation_warning(format!(
                    "自动复制失败：{error}。识别结果已保留在编辑区，可点击「复制全部」手动复制。"
                ));
                false
            }
            Err(error) => {
                self.operation_failed(format!("复制失败：{error}。"));
                false
            }
        }
    }
    pub(crate) fn write_clipboard(
        &mut self,
        ctx: &egui::Context,
        text: &str,
    ) -> Result<(), clipboard::CopyError> {
        #[cfg(test)]
        if let Some(error) = self.clipboard_failure {
            // 测试注入写入失败，不产生成功的复制输出。
            return Err(error);
        }
        clipboard::write_text(ctx, text)
    }

    /// 所有主窗口动作集中接线，后续反馈、历史和模态只替换对应分支。
    pub(crate) fn handle_ui_action(
        &mut self,
        action: Option<panels::action_bar::Action>,
        ctx: &egui::Context,
        frame: &eframe::Frame,
    ) {
        use panels::action_bar::Action;
        match action {
            Some(Action::Capture) => self.start_capture(ctx, frame),
            Some(Action::CopyAll) => {
                self.copy_with_feedback(ctx, &self.text.clone(), false);
            }
            Some(Action::CopyMerged) => {
                self.copy_with_feedback(ctx, &tianruo_core::merge_lines(&self.text), false);
            }
            Some(Action::Merge) => self.merge_text(),
            Some(Action::Find) => {
                if matches!(self.translate_state, TranslateState::Ready { .. }) {
                    // 对照视图没有查找栏：先回到原文编辑再打开查找，避免点击无反应。
                    self.invalidate_translation();
                    self.search.open = true;
                    ctx.request_repaint();
                } else {
                    self.search.open = !self.search.open;
                }
            }
            Some(Action::History) => self.toggle_history(),
            Some(Action::Settings) => self.open_settings(),
            Some(Action::Translate) => self.begin_translation(ctx),
            Some(Action::CancelTranslate) => self.cancel_translate(),
            Some(Action::CopyTranslation) => self.copy_translation(ctx),
            Some(Action::EditOriginal) => {
                self.invalidate_translation();
                ctx.request_repaint();
            }
            Some(Action::RecognizeTable) => self.pick_table_image(),
            Some(Action::ToggleTableMode) => self.toggle_table_mode(),
            Some(Action::ExportTable) => self.export_table(),
            None => {}
        }
    }
    pub(crate) fn toggle_history(&mut self) {
        if self.show_history {
            self.show_history = false;
        } else {
            self.close_layer();
            self.show_history = true;
        }
    }

    /// 显示顺序最新在前，取回动作时只在这里将下标反转一次。
    pub(crate) fn handle_history_action(
        &mut self,
        action: Option<HistoryAction>,
        ctx: &egui::Context,
    ) {
        match action {
            Some(HistoryAction::Copy(index)) => {
                if let Some(entry) = self.history.iter().rev().nth(index) {
                    let text = Arc::clone(&entry.text);
                    self.copy_with_feedback(ctx, &text, false);
                }
            }
            Some(HistoryAction::Load(index)) => {
                if let Some(entry) = self.history.iter().rev().nth(index) {
                    self.text = entry.text.to_string();
                    self.pending = None;
                    self.recognizing = false;
                    self.progress_percent = None;
                    self.last_completion = None;
                    self.retry_image = None;
                    self.retry_path = None;
                    self.search = editor::Search::default();
                    self.reset_editor = true;
                    self.focus_editor = true;
                    self.editor_open = true;
                    self.invalidate_translation();
                    self.toast.show("已载入编辑");
                }
            }
            Some(HistoryAction::Clear) => {
                self.history.clear();
                self.toast.show("已清空历史");
            }
            Some(HistoryAction::AdjustLimit) => {
                // T07B 没有分组定位 API，先打开设置，由“数据”分组调整历史条数。
                self.open_settings();
            }
            None => {}
        }
    }
    pub(crate) fn accept_settings_report(
        &mut self,
        report: std::io::Result<settings::SettingsLoad>,
    ) {
        match report {
            Ok(report) => {
                self.settings = report.settings;
                self.settings_status =
                    (!report.warnings.is_empty()).then(|| report.warnings.join("\n"));
            }
            Err(error) => self.settings_status = Some(format!("读取设置失败：{error}")),
        }
    }

    /// 草稿字段或密钥草稿任一变化都算未保存修改。
    pub(crate) fn settings_dirty(&self) -> bool {
        self.settings_draft.dirty(&self.settings)
            || !self.settings_secret.input.is_empty()
            || self.settings_secret.clear
    }

    // INTEGRATION(T03B)：新操作栏沿用这两个入口，避免另建模态开关。
    pub(crate) fn open_settings(&mut self) {
        self.show_history = false;
        self.settings_draft = self.settings.clone();
        self.settings_errors.clear();
        self.settings_discard_confirm = false;
        self.settings_confirm_focus = false;
        self.settings_refocus_cancel = false;
        self.import_returns_to_settings = false;
        // 只清掉上次「测试翻译」留下的状态，保留启动时的设置回退警告。
        if self
            .settings_status
            .as_deref()
            .is_some_and(panels::settings_modal::is_translate_status)
        {
            self.settings_status = None;
        }
        self.settings_secret = panels::settings_modal::SecretDraft {
            input: String::new(),
            saved: self
                .translate_secret
                .as_deref()
                .is_some_and(|secret| !secret.is_empty()),
            clear: false,
        };
        self.layer.open(state::Layer::Settings);
    }
    /// 独立打开旧版导入：不携带设置草稿，关闭后直接返回主界面。
    /// 生产入口目前都从设置进入；保留独立入口供测试和后续主界面直接入口使用。
    #[cfg(test)]
    pub(crate) fn open_import(&mut self) {
        self.show_history = false;
        self.settings_draft = self.settings.clone();
        self.settings_errors.clear();
        self.settings_discard_confirm = false;
        self.settings_confirm_focus = false;
        self.settings_refocus_cancel = false;
        self.import_returns_to_settings = false;
        self.layer.open(state::Layer::Import);
    }
    /// 从设置进入旧版导入：保留草稿与错误，关闭/应用后回到设置原位置。
    pub(crate) fn open_import_from_settings(&mut self) {
        self.show_history = false;
        self.settings_discard_confirm = false;
        self.settings_confirm_focus = false;
        self.settings_refocus_cancel = false;
        self.import_returns_to_settings = true;
        self.layer.open(state::Layer::Import);
    }
    /// 关闭旧版导入：来自设置时只退回设置层，不重置草稿；独立导入走完整关闭。
    pub(crate) fn leave_import_layer(&mut self) {
        if self.import_returns_to_settings {
            self.import_returns_to_settings = false;
            self.layer.open(state::Layer::Settings);
        } else {
            self.close_layer();
        }
    }
    pub(crate) fn close_layer(&mut self) {
        self.settings_draft = self.settings.clone();
        self.settings_errors.clear();
        self.settings_secret.input.clear();
        self.settings_secret.clear = false;
        self.settings_discard_confirm = false;
        self.settings_confirm_focus = false;
        self.settings_refocus_cancel = false;
        self.import_returns_to_settings = false;
        // 关闭导入直接返回主界面，不恢复已丢弃的设置草稿。
        self.layer.close();
    }
    pub(crate) fn save_settings(&mut self) {
        let restart_required = settings_restart_required(&self.settings, &self.settings_draft);
        self.settings_errors = self.settings_draft.validate().err().unwrap_or_default();
        if !self.settings_errors.is_empty() {
            // 字段错误已就地展示，底栏据 errors 显示统一文案；不再往正文顶部塞重复提示。
            self.settings_status = None;
            return;
        }
        if let Err(error) = self.apply_secret_change() {
            self.settings_status = Some(format!("保存设置失败：{error}"));
            return;
        }
        #[cfg(test)]
        let result = self
            .settings_save_path
            .as_deref()
            .ok_or_else(|| std::io::Error::other("测试必须指定临时设置位置"))
            .and_then(|path| self.settings_draft.save(path));
        #[cfg(not(test))]
        let result = self.settings_draft.save_default();
        match result {
            Ok(()) => {
                self.settings = self.settings_draft.clone();
                self.settings_secret = panels::settings_modal::SecretDraft {
                    input: String::new(),
                    saved: self
                        .translate_secret
                        .as_deref()
                        .is_some_and(|secret| !secret.is_empty()),
                    clear: false,
                };
                // 设置变更立即生效：取消在途翻译并丢弃旧后端，下次翻译用新配置重建线程。
                self.invalidate_translation();
                self.translate_worker = None;
                self.trim_history();
                self.settings_discard_confirm = false;
                self.settings_confirm_focus = false;
                self.settings_refocus_cancel = false;
                // 只有模型档位、模型目录与线程数需要重启；其余设置保存后立即生效。
                self.settings_status = Some(if restart_required {
                    "已保存，重启后生效".into()
                } else {
                    "已保存，立即生效".into()
                });
            }
            Err(error) => self.settings_status = Some(format!("保存设置失败：{error}")),
        }
    }
}

/// 与保存提示和字段“需重启”标记保持一致：仅这三项在重启后生效。
fn settings_restart_required(before: &settings::Settings, after: &settings::Settings) -> bool {
    before.model != after.model
        || before.directory != after.directory
        || before.cpu_threads != after.cpu_threads
}
