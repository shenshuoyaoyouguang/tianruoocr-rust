use crate::{Desktop, TranslateState, panels, state};
use eframe::egui;
use std::{sync::Arc, sync::mpsc::TryRecvError, time::Duration};
#[cfg(not(test))]
use std::{sync::mpsc, thread};
#[cfg(not(test))]
use tianruo_translate::Lang;
use tianruo_translate::{
    BaiduConfig, BaiduTranslator, GoogleTranslator, TranslateError, TranslateJob,
    TranslateProvider, TranslateWorker, Translator,
};

impl Desktop {
    pub(crate) fn translate_control(&self) -> (&'static str, bool, bool, String) {
        if matches!(self.translate_state, TranslateState::Translating { .. }) {
            return ("取消翻译", true, true, "取消当前翻译".into());
        }
        let retry = matches!(
            self.translate_state,
            TranslateState::Ready { .. } | TranslateState::Failed { .. }
        );
        let label = if retry { "重新翻译" } else { "翻译" };
        let provider = self.settings.translate_provider.label();
        if let Some(reason) = self.translation_unavailable() {
            return (label, false, false, reason.to_owned());
        }
        if self.text.trim().is_empty() {
            return (label, false, false, "没有可翻译的文字".into());
        }
        let hint = if retry {
            format!("重新翻译当前文字（发送至{provider}）")
        } else {
            format!("翻译当前文字（发送至{provider}）")
        };
        (label, true, false, hint)
    }

    /// 每帧供头部和反馈区共用的快照，所有阶段和完成分类仍来自 state。
    /// 翻译入口当前不可用的原因；返回 `None` 表示可以发起翻译。
    pub(crate) fn translation_unavailable(&self) -> Option<&'static str> {
        if !tianruo_windows_platform::TRANSLATE_SUPPORTED {
            return Some("翻译功能仅支持 Windows");
        }
        let is_google = match self.settings.translate_provider {
            TranslateProvider::Off => {
                return Some("翻译未开启：到 设置 → 翻译 选择翻译服务");
            }
            TranslateProvider::Google => true,
            TranslateProvider::Baidu => false,
        };
        if !is_google
            && (self.settings.translate_app_id.trim().is_empty()
                || self.translate_secret.as_deref().is_none_or(str::is_empty))
        {
            return Some("翻译未配置：到 设置 → 翻译 填写 AppID 与密钥");
        }
        if !self.settings.translate_consent {
            return Some(if is_google {
                "翻译未启用：到 设置 → 翻译 确认文字将发送至谷歌翻译"
            } else {
                "翻译未启用：到 设置 → 翻译 确认文字将发送至百度翻译"
            });
        }
        None
    }

    /// 构造真实翻译后端；测试优先使用注入的替身。
    pub(crate) fn translate_translator(&mut self) -> Option<Box<dyn Translator>> {
        #[cfg(test)]
        if let Some(translator) = self.test_translator.take() {
            return Some(translator);
        }
        match self.settings.translate_provider {
            TranslateProvider::Google => Some(Box::new(GoogleTranslator::new(Box::new(
                tianruo_windows_platform::WinHttpTransport,
            )))),
            TranslateProvider::Baidu => {
                let secret = self.translate_secret.clone()?;
                let appid = self.settings.translate_app_id.trim();
                if appid.is_empty() || secret.is_empty() {
                    return None;
                }
                Some(Box::new(BaiduTranslator::new(
                    BaiduConfig {
                        appid: appid.to_owned(),
                        secret,
                    },
                    Box::new(tianruo_windows_platform::WinHttpTransport),
                )))
            }
            TranslateProvider::Off => None,
        }
    }
    pub(crate) fn ensure_translate_worker(&mut self) -> bool {
        if self.translate_worker.is_some() {
            return true;
        }
        let Some(translator) = self.translate_translator() else {
            self.operation_warning("翻译未配置：到 设置 → 翻译 检查翻译服务与所需密钥".into());
            return false;
        };
        match TranslateWorker::spawn(translator, Arc::clone(&self.translate_cache)) {
            Ok(worker) => {
                self.translate_worker = Some(worker);
                true
            }
            Err(error) => {
                self.operation_failed(format!("无法启动翻译线程：{error}"));
                false
            }
        }
    }

    /// 取消在途翻译并清空译文；编辑、新识别、历史与设置变更都走这里。
    pub(crate) fn invalidate_translation(&mut self) {
        if let TranslateState::Translating { generation, .. } = self.translate_state
            && let Some(worker) = &self.translate_worker
        {
            let _ = worker.cancel(generation);
        }
        self.translate_state = TranslateState::Idle;
    }
    pub(crate) fn cancel_translate(&mut self) {
        self.invalidate_translation();
    }
    pub(crate) fn begin_translation(&mut self, ctx: &egui::Context) {
        if matches!(self.translate_state, TranslateState::Translating { .. }) {
            return;
        }
        if let Some(reason) = self.translation_unavailable() {
            self.operation_warning(reason.to_owned());
            return;
        }
        let plan = match tianruo_translate::plan(&self.text, self.settings.translate_target) {
            Ok(plan) => plan,
            Err(error @ (TranslateError::Empty | TranslateError::NothingToTranslate)) => {
                self.toast.show(error.message());
                return;
            }
            Err(error) => {
                self.operation_warning(error.message().to_owned());
                return;
            }
        };
        if !self.ensure_translate_worker() {
            return;
        }
        self.translate_generation += 1;
        let generation = self.translate_generation;
        let snapshot = self.text.clone();
        let job = TranslateJob {
            generation,
            provider: self.settings.translate_provider.as_str().into(),
            from: plan.from,
            to: plan.to,
            lines: plan.lines,
            batches: plan.batches,
        };
        let Some(worker) = &self.translate_worker else {
            return;
        };
        if worker.submit(job).is_err() {
            self.operation_warning("翻译线程已停止，识别不受影响。".into());
            return;
        }
        if let Some(body) = self.translate_alert_body.take() {
            self.operation_alerts.retain(|alert| {
                !(alert.severity == state::AlertSeverity::Warning
                    && alert.actions.is_empty()
                    && alert.body == body)
            });
        }
        self.translate_state = TranslateState::Translating {
            generation,
            snapshot,
        };
        ctx.request_repaint();
    }
    pub(crate) fn copy_translation(&mut self, ctx: &egui::Context) {
        if let TranslateState::Ready { lines, .. } = &self.translate_state {
            let text = panels::translate::plain_text(lines);
            self.copy_with_feedback(ctx, &text, false);
        }
    }
    pub(crate) fn poll_translate(&mut self, ctx: &egui::Context) {
        let completion = match &self.translate_worker {
            Some(worker) => worker.try_recv(),
            None => return,
        };
        match completion {
            Ok(completion) => {
                let (generation, snapshot) = match &self.translate_state {
                    TranslateState::Translating {
                        generation,
                        snapshot,
                    } => (*generation, snapshot.clone()),
                    _ => return,
                };
                if completion.generation != generation || self.text != snapshot {
                    // 过期结果直接丢弃并回到空闲，避免停在翻译中无法退出。
                    self.translate_state = TranslateState::Idle;
                    return;
                }
                match completion.result {
                    Ok(translated) => {
                        self.translate_state = TranslateState::Ready {
                            snapshot,
                            lines: translated.lines,
                            to: translated.to,
                        };
                    }
                    Err(TranslateError::Cancelled) => {
                        self.translate_state = TranslateState::Idle;
                    }
                    Err(error) => {
                        self.translate_state = TranslateState::Failed {
                            snapshot,
                            error: error.clone(),
                        };
                        self.push_translate_warning(error);
                    }
                }
            }
            Err(TryRecvError::Disconnected) => {
                if matches!(self.translate_state, TranslateState::Translating { .. }) {
                    self.translate_worker = None;
                    self.translate_state = TranslateState::Idle;
                    self.operation_warning("翻译线程已停止，识别不受影响。".into());
                }
            }
            Err(TryRecvError::Empty) => {
                if matches!(self.translate_state, TranslateState::Translating { .. }) {
                    ctx.request_repaint_after(Duration::from_millis(50));
                }
            }
        }
    }

    /// 失败横幅只提示原因且可关闭；重试入口唯一在顶部「重新翻译」按钮，避免重复按钮。
    pub(crate) fn push_translate_warning(&mut self, error: TranslateError) {
        let body = error.message().to_owned();
        if let Some(previous) = self.translate_alert_body.replace(body.clone()) {
            self.operation_alerts.retain(|alert| {
                !(alert.severity == state::AlertSeverity::Warning
                    && alert.actions.is_empty()
                    && alert.body == previous)
            });
        }
        self.operation_alerts.push(state::AlertModel {
            severity: state::AlertSeverity::Warning,
            title: None,
            body,
            mono_paths: Vec::new(),
            actions: Vec::new(),
            dismissible: true,
        });
    }

    /// 把设置窗口里的密钥草稿写入内存缓存与凭据管理器。
    pub(crate) fn apply_secret_change(&mut self) -> Result<(), String> {
        if self.settings_secret.clear {
            #[cfg(not(test))]
            tianruo_windows_platform::credentials::delete_secret(
                tianruo_windows_platform::credentials::TRANSLATE_TARGET,
            )?;
            self.translate_secret = None;
        }
        let input = self.settings_secret.input.trim().to_owned();
        if !input.is_empty() {
            #[cfg(not(test))]
            tianruo_windows_platform::credentials::save_secret(
                tianruo_windows_platform::credentials::TRANSLATE_TARGET,
                &input,
            )?;
            self.translate_secret = Some(input);
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn handle_test_translate(&mut self) {
        match self.translate_test_outcome.take() {
            Some(Ok(text)) => {
                self.settings_status = Some(format!("翻译连接正常：hello → {text}"));
            }
            Some(Err(error)) => {
                self.settings_status = Some(format!("测试翻译失败：{}", error.message()));
            }
            None => {
                self.settings_status = Some("测试翻译失败：测试未注入结果。".into());
            }
        }
    }

    #[cfg(not(test))]
    pub(crate) fn handle_test_translate(&mut self) {
        if !tianruo_windows_platform::TRANSLATE_SUPPORTED {
            self.settings_status = Some("测试翻译失败：翻译功能仅支持 Windows。".into());
            return;
        }
        let translator: Option<Box<dyn Translator>> = match self.settings_draft.translate_provider {
            TranslateProvider::Google => Some(Box::new(GoogleTranslator::new(Box::new(
                tianruo_windows_platform::WinHttpTransport,
            ))) as Box<dyn Translator>),
            TranslateProvider::Baidu => {
                let appid = self.settings_draft.translate_app_id.trim().to_owned();
                let secret = if self.settings_secret.clear {
                    // 已点「清除密钥」但尚未保存时，不能拿旧密钥去做连接测试。
                    String::new()
                } else if self.settings_secret.input.trim().is_empty() {
                    self.translate_secret.clone().unwrap_or_default()
                } else {
                    self.settings_secret.input.trim().to_owned()
                };
                if appid.is_empty() || secret.is_empty() {
                    self.settings_status = Some("测试翻译失败：请先填写 AppID 与密钥。".into());
                    return;
                }
                Some(Box::new(BaiduTranslator::new(
                    BaiduConfig { appid, secret },
                    Box::new(tianruo_windows_platform::WinHttpTransport),
                )) as Box<dyn Translator>)
            }
            TranslateProvider::Off => None,
        };
        let Some(translator) = translator else {
            self.settings_status = Some("测试翻译失败：请先选择翻译服务。".into());
            return;
        };
        if self.translate_test.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let spawned = thread::Builder::new()
            .name("tianruo-translate-test".into())
            .spawn(move || {
                let mut translator = translator;
                let request = tianruo_translate::TranslateRequest {
                    from: Lang::En,
                    to: Lang::Zh,
                    texts: vec!["hello".into()],
                };
                let message = match translator
                    .translate(&request, &tianruo_translate::CancelFlag::default())
                {
                    Ok(translated) => {
                        format!("翻译连接正常：hello → {}", translated.texts.join(" "))
                    }
                    Err(error) => format!("测试翻译失败：{}", error.message()),
                };
                let _ = tx.send(message);
            });
        match spawned {
            Ok(_) => {
                self.translate_test = Some(rx);
                self.settings_status = Some("正在测试翻译连接…".into());
            }
            Err(error) => {
                self.settings_status = Some(format!("测试翻译失败：无法启动测试线程（{error}）"))
            }
        }
    }
    pub(crate) fn poll_translate_test(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.translate_test else {
            return;
        };
        match rx.try_recv() {
            Ok(message) => {
                self.translate_test = None;
                self.settings_status = Some(message);
            }
            Err(TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(50)),
            Err(TryRecvError::Disconnected) => {
                self.translate_test = None;
                self.settings_status = Some("测试翻译失败：测试线程已停止。".into());
            }
        }
    }
}
