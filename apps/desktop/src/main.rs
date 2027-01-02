#![cfg_attr(
    all(target_os = "windows", not(debug_assertions), not(test)),
    windows_subsystem = "windows"
)]

mod app;
mod capture;
mod clipboard;
mod editor;
mod engine;
mod history;
mod image_load;
mod legacy_config;
mod panels;
mod settings;
#[cfg(any(windows, test))]
mod shell;
mod state;
mod theme;
#[cfg_attr(not(windows), allow(dead_code))]
mod update;
mod widgets;

#[cfg(test)]
use eframe::egui;
use engine::Engine;
#[cfg(test)]
use history::HistoryAction;
use history::HistoryEntry;
#[cfg(test)]
use state::OutcomeKind;
use state::{CompletionView, EngineFailure, EnginePhase};
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{Arc, Mutex, atomic::AtomicBool, mpsc::Receiver},
};
#[cfg(test)]
use std::{env, path::Path, sync::mpsc, thread, time::Instant};
use tianruo_core::{Generation, ImageInput};
#[cfg(test)]
use tianruo_core::{OcrCompletion, OcrEvent, OcrMetrics, OcrOptions};
#[cfg(test)]
use tianruo_paddle_ocr::ModelSize;
use tianruo_table_recognition::TableDocument;
use tianruo_translate::{Lang, TranslateCache, TranslateError, TranslateWorker};
#[cfg(test)]
use tianruo_translate::{TranslateProvider, Translator};

fn main() -> eframe::Result {
    app::run()
}

/// 翻译阶段与结果；与 OCR 的 `pending`/`generation` 完全独立。
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) enum TranslateState {
    #[default]
    Idle,
    Translating {
        generation: u64,
        snapshot: String,
    },
    Ready {
        snapshot: String,
        lines: Vec<Option<String>>,
        to: Lang,
    },
    Failed {
        snapshot: String,
        error: TranslateError,
    },
}

struct Desktop {
    #[cfg(windows)]
    shell: shell::Shell,
    phase: EnginePhase,
    engine: Option<Engine>,
    engine_load: Option<Receiver<Result<Engine, EngineFailure>>>,
    queued_drop: Option<PathBuf>,
    loader: Option<image_load::Loader>,
    decoding: Option<Receiver<Result<ImageInput, String>>>,
    capture: capture::Capture,
    capture_available: bool,
    generation: u64,
    pending: Option<Generation>,
    text: String,
    reset_editor: bool,
    /// 历史载入等操作后，下一帧把键盘焦点交还给编辑器。
    focus_editor: bool,
    history: VecDeque<HistoryEntry>,
    show_history: bool,
    hovering_files: bool,
    editor_open: bool,
    search: editor::Search,
    settings: settings::Settings,
    layer: state::Layer,
    settings_draft: settings::Settings,
    settings_errors: Vec<settings::FieldError>,
    #[cfg(test)]
    settings_save_path: Option<PathBuf>,
    #[cfg(test)]
    clipboard_failure: Option<clipboard::CopyError>,
    toast: widgets::ToastState,
    settings_status: Option<String>,
    legacy_path: String,
    legacy_preview: legacy_config::Preview,
    last_completion: Option<CompletionView>,
    progress_percent: Option<f32>,
    recognizing: bool,
    retry_image: Option<ImageInput>,
    retry_path: Option<PathBuf>,
    table_mode: bool,
    table_request: Option<Generation>,
    table_pending_path: Option<PathBuf>,
    table_retry_path: Option<PathBuf>,
    table_worker: Option<Receiver<TableWorkerResult>>,
    table_worker_generation: Option<Generation>,
    table_worker_cancel: Option<Arc<AtomicBool>>,
    table_result: Option<TableResultView>,
    table_error: Option<String>,
    table_export_error: Option<String>,
    table_export: Option<Receiver<Result<PathBuf, String>>>,
    detail_open: bool,
    operation_alerts: Vec<state::AlertModel>,
    dismissed_warnings: Vec<String>,
    translate_worker: Option<TranslateWorker>,
    translate_cache: Arc<Mutex<TranslateCache>>,
    translate_state: TranslateState,
    translate_generation: u64,
    translate_secret: Option<String>,
    /// 当前翻译失败横幅的正文，用于在重试或成功后移除旧提示。
    translate_alert_body: Option<String>,
    settings_secret: panels::settings_modal::SecretDraft,
    /// 设置中已有未保存修改时，底栏切换为“放弃修改？”确认条。
    settings_discard_confirm: bool,
    /// 确认条首次出现时把焦点交给“继续编辑”（单帧信号）。
    settings_confirm_focus: bool,
    /// 退出确认条且未丢弃草稿后，把焦点交还“取消”（单帧信号）。
    settings_refocus_cancel: bool,
    /// 从设置进入旧版导入时，关闭导入后返回设置并保留草稿；独立导入仍直接回主界面。
    import_returns_to_settings: bool,
    translate_test: Option<Receiver<String>>,
    #[cfg(windows)]
    update_check: Option<Receiver<Result<Option<update::Release>, update::UpdateError>>>,
    #[cfg(windows)]
    update_download: Option<Receiver<Result<PathBuf, update::UpdateError>>>,
    #[cfg(windows)]
    update_release: Option<update::Release>,
    #[cfg(windows)]
    update_status: Option<String>,
    #[cfg(test)]
    translate_test_outcome: Option<Result<String, TranslateError>>,
    #[cfg(test)]
    test_translator: Option<Box<dyn Translator>>,
}

pub(crate) struct TableResultView {
    pub(crate) source: PathBuf,
    pub(crate) document: TableDocument,
    pub(crate) texture: eframe::egui::TextureHandle,
}

pub(crate) struct TableThumbnail {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) rgba: Vec<u8>,
}

type TableWorkerResult = Result<(PathBuf, TableDocument, TableThumbnail), String>;

impl Default for Desktop {
    fn default() -> Self {
        Self {
            #[cfg(windows)]
            shell: shell::Shell::default(),
            phase: EnginePhase::Failed(EngineFailure::LoadFailed {
                detail: String::new(),
            }),
            engine: None,
            engine_load: None,
            queued_drop: None,
            loader: None,
            decoding: None,
            capture: capture::Capture::default(),
            capture_available: false,
            generation: 0,
            pending: None,
            text: String::new(),
            reset_editor: false,
            focus_editor: false,
            history: VecDeque::new(),
            show_history: false,
            hovering_files: false,
            editor_open: false,
            search: editor::Search::default(),
            settings: settings::Settings::default(),
            layer: state::Layer::None,
            settings_draft: settings::Settings::default(),
            settings_errors: Vec::new(),
            #[cfg(test)]
            settings_save_path: None,
            #[cfg(test)]
            clipboard_failure: None,
            toast: widgets::ToastState::default(),
            settings_status: None,
            legacy_path: String::new(),
            legacy_preview: legacy_config::Preview::default(),
            last_completion: None,
            progress_percent: None,
            recognizing: false,
            retry_image: None,
            retry_path: None,
            table_mode: false,
            table_request: None,
            table_pending_path: None,
            table_retry_path: None,
            table_worker: None,
            table_worker_generation: None,
            table_worker_cancel: None,
            table_result: None,
            table_error: None,
            table_export_error: None,
            table_export: None,
            detail_open: false,
            operation_alerts: Vec::new(),
            dismissed_warnings: Vec::new(),
            translate_worker: None,
            translate_cache: Arc::new(Mutex::new(TranslateCache::default())),
            translate_state: TranslateState::Idle,
            translate_generation: 0,
            translate_secret: None,
            translate_alert_body: None,
            settings_secret: panels::settings_modal::SecretDraft::default(),
            settings_discard_confirm: false,
            settings_confirm_focus: false,
            settings_refocus_cancel: false,
            import_returns_to_settings: false,
            translate_test: None,
            #[cfg(windows)]
            update_check: None,
            #[cfg(windows)]
            update_download: None,
            #[cfg(windows)]
            update_release: None,
            #[cfg(windows)]
            update_status: None,
            #[cfg(test)]
            translate_test_outcome: None,
            #[cfg(test)]
            test_translator: None,
        }
    }
}

#[cfg(test)]
mod test_support;

#[cfg(test)]
mod ui_tests;

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
