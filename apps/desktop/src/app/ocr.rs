use crate::{
    Desktop, capture,
    history::HistoryEntry,
    image_load,
    state::{self, CompletionView, EnginePhase, FeedbackModel, OutcomeKind},
};
use eframe::{self, egui};
#[cfg(test)]
use std::path::PathBuf;
use std::{
    path::Path,
    sync::Arc,
    sync::mpsc::TryRecvError,
    time::{Duration, Instant},
};
use tianruo_core::{Generation, ImageInput, OcrCompletion, OcrEvent, OcrMetrics, OcrRequest};
use tianruo_paddle_ocr::read_image;

impl Desktop {
    pub(crate) fn can_capture(&self) -> bool {
        self.capture_available
            && matches!(self.phase, EnginePhase::Ready)
            && self.engine.is_some()
            && matches!(self.capture, capture::Capture::Idle)
    }
    pub(crate) fn start_capture(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        if self.layer != state::Layer::None {
            return;
        }
        if !self.can_capture() {
            return;
        }
        self.cancel_ocr();
        match capture::Capture::start(ctx, frame) {
            Ok(capture) => {
                self.capture = capture;
                self.last_completion = None;
            }
            Err(error) => self.operation_failed(format!("截图失败：{error}")),
        }
    }
    pub(crate) fn begin_request(&mut self) {
        self.cancel_ocr();
        self.invalidate_translation();
        self.generation += 1;
        self.pending = Some(Generation(self.generation));
        self.last_completion = None;
        self.detail_open = false;
    }

    /// 取消只清当前请求，已有文本与历史保持原样。
    pub(crate) fn cancel_ocr(&mut self) {
        if let Some(cancel) = &self.table_worker_cancel {
            cancel.store(true, std::sync::atomic::Ordering::Release);
        }
        if let (Some(engine), Some(generation)) = (&self.engine, self.pending) {
            engine.worker.cancel(generation);
        }
        self.pending = None;
        self.decoding = None;
        self.queued_drop = None;
        self.progress_percent = None;
        self.recognizing = false;
        self.retry_image = None;
        self.retry_path = None;
        self.table_request = None;
        self.table_pending_path = None;
        self.table_worker = None;
        self.table_worker_generation = None;
        self.table_worker_cancel = None;
        self.last_completion = Some(CompletionView::from_completion(Err(
            &tianruo_core::OcrError::Cancelled,
        )));
    }
    pub(crate) fn drop_image(&mut self, path: &Path) {
        if matches!(self.phase, EnginePhase::Failed(_)) {
            return;
        }
        self.begin_request();
        self.retry_path = Some(path.to_owned());
        if matches!(self.phase, EnginePhase::Loading | EnginePhase::Reloading) {
            self.queued_drop = Some(path.to_owned());
            return;
        }
        self.decode_image(path);
    }

    /// 取消选择不修改已有内容；选择失败使用现有错误反馈。
    /// 选择图片按钮已移除（可直接拖入图片），保留测试用加载入口核对失败与取消语义。
    #[cfg(test)]
    pub(crate) fn on_pick_image(
        &mut self,
        result: Result<Option<PathBuf>, tianruo_core::OcrError>,
    ) {
        match result {
            Ok(Some(path)) => self.drop_image(&path),
            Ok(None) => {}
            Err(error) => self.operation_failed(format!("无法选择图片：{error}")),
        }
    }

    /// 截图提示沿用托盘热键信息，按钮的可查询名称保持固定。
    pub(crate) fn capture_tooltip(&self) -> String {
        #[cfg(windows)]
        {
            self.shell.capture_label()
        }
        #[cfg(not(windows))]
        {
            "截图识别（仅 Windows）".into()
        }
    }

    /// 顶部操作栏唯一翻译按钮的文案、可用状态、忙碌标记与悬停说明。
    pub(crate) fn decode_image(&mut self, path: &Path) {
        if self.loader.is_none() {
            match image_load::Loader::spawn(|path| read_image(path).map_err(|e| e.to_string())) {
                Ok(loader) => self.loader = Some(loader),
                Err(error) => {
                    self.pending = None;
                    if self.table_request.take().is_some() {
                        self.table_pending_path = None;
                        self.table_error = Some(format!("无法启动图片线程：{error}"));
                        return;
                    }
                    self.last_completion = Some(CompletionView::from_read_error(format!(
                        "无法启动图片线程：{error}"
                    )));
                    return;
                }
            }
        }
        if let Some(loader) = &self.loader {
            self.decoding = Some(loader.submit(path));
        }
    }
    pub(crate) fn poll_image(&mut self, ctx: &egui::Context) {
        let Some(decoding) = &self.decoding else {
            return;
        };
        if self.pending.is_none() {
            self.decoding = None;
            return;
        }
        let result = match decoding.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(50));
                return;
            }
            Err(TryRecvError::Disconnected) => {
                self.loader = None;
                Err("图片线程已停止".into())
            }
        };
        self.decoding = None;
        match result {
            Ok(image) => self.submit_image(image),
            Err(error) => {
                if self.table_request.is_some() {
                    self.pending = None;
                    self.table_request = None;
                    self.table_pending_path = None;
                    self.table_error = Some(format!("无法读取表格图片：{error}"));
                    return;
                }
                self.pending = None;
                self.last_completion = Some(CompletionView::from_read_error(error));
            }
        }
    }
    pub(crate) fn submit_image(&mut self, image: ImageInput) {
        if !matches!(self.phase, EnginePhase::Ready) {
            return;
        }
        let (Some(engine), Some(generation)) = (&self.engine, self.pending) else {
            return;
        };
        // 只保留最近一次有效输入供失败重试；成功、取消与重载均释放。
        self.retry_image = ImageInput::new(
            image.width(),
            image.height(),
            image.stride(),
            image.format(),
            image.bytes().to_vec(),
        )
        .ok();
        self.recognizing = true;
        let request = OcrRequest {
            generation,
            image,
            options: engine.options,
        };
        if engine.worker.submit(request).is_err() {
            self.worker_stopped("提交识别请求时发现识别线程已停止");
        }
    }
    pub(crate) fn receive(&mut self, completion: OcrCompletion) -> Option<String> {
        if self.pending? != completion.generation {
            return None;
        }
        if self.table_request == Some(completion.generation) {
            self.receive_table(completion);
            return None;
        }
        self.pending = None;
        self.recognizing = false;
        self.progress_percent = None;
        let view = CompletionView::from_completion(completion.result.as_ref());
        let kind = view.kind;
        self.last_completion = Some(view);
        if kind != OutcomeKind::Success {
            if kind == OutcomeKind::Cancelled {
                self.retry_image = None;
                self.retry_path = None;
            }
            return None;
        }
        let result = completion.result.ok()?;
        let mut text = result.text();
        let metrics = result.metrics;
        if self.settings.merge_lines {
            text = tianruo_core::merge_lines(&text);
        }
        self.retry_image = None;
        self.retry_path = None;
        self.search.reset();
        self.reset_editor = true;
        let text: Arc<str> = text.into();
        self.text = text.to_string();
        self.record_history(text, metrics);
        self.settings.auto_copy.then(|| {
            let mut copy = self.text.clone();
            if self.settings.append_newline {
                copy.push('\n');
            }
            copy
        })
    }

    /// 唯一历史写入口；队列从旧到新，时间只在接收有效结果时读取一次。
    /// 成功且非空、非取消、非过期的 receive 路径调用此签名。
    pub(crate) fn record_history(&mut self, text: Arc<str>, metrics: OcrMetrics) {
        self.history.push_back(HistoryEntry {
            text,
            metrics,
            at: Instant::now(),
            local: tianruo_windows_platform::local_now(),
        });
        self.trim_history();
    }

    /// 按当前设置及时丢弃最旧快照；logic 每帧与保存设置后均可幂等调用。
    pub(crate) fn trim_history(&mut self) {
        while self.history.len() > self.settings.history_limit {
            self.history.pop_front();
        }
    }
    pub(crate) fn receive_progress(&mut self, generation: Generation, event: OcrEvent) {
        if self.pending != Some(generation) || !self.recognizing {
            return;
        }
        self.progress_percent = match event {
            OcrEvent::Recognizing { index, total } if total > 0 => {
                Some(index as f32 / total as f32 * 100.0)
            }
            _ => None,
        };
    }
    pub(crate) fn poll_ocr(&mut self, ctx: &egui::Context) {
        // 编辑器会直接清 pending；释放其旧请求的显示与重试缓存，但保留迟到结果过滤。
        if self.pending.is_none() && self.recognizing {
            self.recognizing = false;
            self.progress_percent = None;
            self.retry_image = None;
            self.retry_path = None;
        }
        if !matches!(self.phase, EnginePhase::Ready) {
            return;
        }
        let Some(engine) = &self.engine else {
            return;
        };
        let mut events = Vec::new();
        while let Some(event) = engine.worker.try_recv_event() {
            events.push(event);
        }
        let completion = engine.worker.try_recv();
        for (generation, event) in events {
            self.receive_progress(generation, event);
        }
        match completion {
            Ok(result) => {
                if let Some(text) = self.receive(result) {
                    self.copy_with_feedback(ctx, &text, true);
                }
            }
            Err(TryRecvError::Disconnected) => {
                self.worker_stopped("读取识别结果时发现识别线程已停止")
            }
            Err(TryRecvError::Empty) if self.pending.is_some() => {
                ctx.request_repaint_after(Duration::from_millis(50))
            }
            Err(TryRecvError::Empty) => {}
        }
    }
    pub(crate) fn sync_shell_status(&mut self, _model: &FeedbackModel) {
        #[cfg(windows)]
        {
            self.shell.set_status(&_model.pill.label);
        }
    }
}
