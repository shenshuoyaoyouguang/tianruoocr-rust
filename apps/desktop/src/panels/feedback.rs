//! 将 `state::FeedbackModel` 映射为现有组件，不推导生命周期或修改业务数据。
//!
//! 头部面板负责唯一状态胶囊；此处仅 busy && can_cancel 显示取消入口。
//! 就绪时保留手动重载入口；错误提示已有重载动作时不重复绘制。
//! 有确定百分比时绘制 2px 进度条，否则忙碌状态由头部胶囊表达。
//! 提示默认按模型顺序显示两条，其余通过“还有 N 条”展开，关闭动作保留原索引。
//! 余下提示的开合由独立 egui 状态保存；识别错误正文第一行之后
//! 是 state 提供的原始详情，通过调用方持有的 detail_open 折叠。
//! 所有动作只回传；Toast 由主窗口末尾唯一绘制，此处不修改或重复绘制。

use crate::{
    state::{AlertAction, AlertSeverity, DETAILS_LABEL, FAILURE_TITLE, FeedbackModel},
    theme,
    widgets::{self, AlertBanner, BannerAction, BannerKind, BannerOutcome, ToastState},
};
use eframe::egui;

/// 反馈区请求调用方执行的动作；关闭索引对应原始 FeedbackModel.alerts。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeedbackAction {
    /// 重新加载模型。
    RetryLoad,
    /// 打开模型所在目录。
    RevealModelDir,
    /// 使用调用方缓存的图片重试识别。
    RetryRequest,
    /// 以当前编辑区文本重新发起翻译。
    RetryTranslate,
    /// 取消当前有效识别。
    CancelRecognition,
    /// 关闭指定提示，索引由调用方用于更新提示来源。
    Dismiss(usize),
}

/// 绘制确定进度、默认两条提示与余量展开入口、取消入口，并回传本帧操作。
///
/// `toast` 保留冻结接口；仅由主窗口调用其 paint，避免同一帧出现重复短提示。
/// `detail_open` 只控制识别错误原始详情，不改变模型或动作。
pub fn area(
    ui: &mut egui::Ui,
    model: &FeedbackModel,
    _toast: &ToastState,
    detail_open: &mut bool,
) -> Option<FeedbackAction> {
    let mut action = None;
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = theme::SPACE_2;
        if !model.busy
            && matches!(
                model.pill.status,
                crate::state::PillStatus::Ready | crate::state::PillStatus::Neutral
            )
            && !model
                .alerts
                .iter()
                .any(|alert| alert.actions.contains(&AlertAction::RetryLoad))
            && widgets::button(
                ui,
                "重试加载模型",
                widgets::ButtonKind::Ghost,
                widgets::ButtonSize::Sm,
            )
            .clicked()
        {
            action = Some(FeedbackAction::RetryLoad);
        }
        if model.busy
            && model.can_cancel
            && widgets::button(
                ui,
                "取消识别",
                widgets::ButtonKind::Ghost,
                widgets::ButtonSize::Sm,
            )
            .clicked()
        {
            action = Some(FeedbackAction::CancelRecognition);
        }
        if let Some(percent) = model.progress_percent {
            // 进度高度复用已有 2px 令牌，百分数来自 state 的规范化结果。
            ui.add(
                egui::ProgressBar::new(percent / 100.0)
                    .desired_width(ui.available_width())
                    .desired_height(theme::FOCUS_RING_WIDTH)
                    .fill(theme::PRIMARY_600)
                    .corner_radius(0),
            )
            .on_hover_text(format!("识别进度：{percent:.0}%"));
        }
        let more_id = ui.make_persistent_id("feedback_more_alerts");
        let mut more_open =
            ui.data_mut(|data| data.get_persisted::<bool>(more_id).unwrap_or(false));
        for (index, alert) in model.alerts.iter().enumerate() {
            if index == 2 {
                let label = if more_open {
                    "收起其余提示".to_owned()
                } else {
                    format!("还有 {} 条", model.alerts.len() - 2)
                };
                if widgets::button(
                    ui,
                    &label,
                    widgets::ButtonKind::Ghost,
                    widgets::ButtonSize::Sm,
                )
                .clicked()
                {
                    more_open = !more_open;
                    ui.data_mut(|data| data.insert_persisted(more_id, more_open));
                    ui.ctx().request_repaint();
                }
            }
            if index >= 2 && !more_open {
                break;
            }
            ui.push_id(("feedback_alert", index), |ui| {
                let kind = match alert.severity {
                    AlertSeverity::Success => BannerKind::Success,
                    AlertSeverity::Warning => BannerKind::Warning,
                    AlertSeverity::Danger => BannerKind::Danger,
                    AlertSeverity::Info => BannerKind::Info,
                };
                let (body, detail) = if alert.title.as_deref() == Some(FAILURE_TITLE) {
                    alert
                        .body
                        .split_once('\n')
                        .map_or((alert.body.as_str(), None), |(body, detail)| {
                            (body, Some(detail))
                        })
                } else {
                    (alert.body.as_str(), None)
                };
                let mut buttons = alert
                    .actions
                    .iter()
                    .map(|action| BannerAction {
                        label: action.label(),
                        primary: false,
                    })
                    .collect::<Vec<_>>();
                if detail.is_some() {
                    buttons.push(BannerAction {
                        label: DETAILS_LABEL,
                        primary: false,
                    });
                }
                match widgets::alert_banner(
                    ui,
                    AlertBanner {
                        kind,
                        title: alert.title.as_deref(),
                        body,
                        mono_paths: &alert.mono_paths,
                        actions: &buttons,
                        dismissible: alert.dismissible,
                    },
                ) {
                    BannerOutcome::Action(button) if button == alert.actions.len() => {
                        *detail_open = !*detail_open;
                    }
                    BannerOutcome::Action(button) => {
                        action = alert.actions.get(button).map(|button| match button {
                            AlertAction::RetryLoad => FeedbackAction::RetryLoad,
                            AlertAction::RevealModelDir => FeedbackAction::RevealModelDir,
                            AlertAction::RetryRequest => FeedbackAction::RetryRequest,
                            AlertAction::RetryTranslate => FeedbackAction::RetryTranslate,
                            AlertAction::Dismiss => FeedbackAction::Dismiss(index),
                        });
                    }
                    BannerOutcome::Dismissed => action = Some(FeedbackAction::Dismiss(index)),
                    BannerOutcome::None => {}
                }
                if *detail_open && let Some(detail) = detail {
                    egui::ScrollArea::vertical()
                        .id_salt("feedback_detail")
                        .max_height(theme::BTN_LG * 2.0)
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(detail)
                                        .monospace()
                                        .small()
                                        .color(theme::DANGER_DETAIL_FG),
                                )
                                .wrap(),
                            );
                        });
                }
            });
        }
    });
    action
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{
        AlertModel, CompletionView, EngineFailure, EnginePhase, FeedbackInput, OutcomeKind,
        PillModel, PillStatus,
    };
    use egui_kittest::{
        Harness,
        kittest::{NodeT, Queryable},
    };
    use std::{path::PathBuf, time::Instant};
    use tianruo_core::OcrError;

    struct PanelState {
        model: FeedbackModel,
        toast: ToastState,
        detail_open: bool,
        action: Option<FeedbackAction>,
    }

    fn model() -> FeedbackModel {
        FeedbackModel {
            pill: PillModel {
                status: PillStatus::Ready,
                label: "就绪".into(),
                detail: Some("PP-OCRv6 small".into()),
            },
            alerts: Vec::new(),
            busy: false,
            can_cancel: false,
            progress_percent: None,
        }
    }

    fn harness(model: FeedbackModel) -> Harness<'static, PanelState> {
        Harness::builder()
            .allow_missing_glyphs()
            .with_size(egui::vec2(420.0, 600.0))
            .build_ui_state(
                |ui, state: &mut PanelState| {
                    theme::apply(ui.ctx());
                    state.action = area(ui, &state.model, &state.toast, &mut state.detail_open);
                    assert!(
                        ui.min_rect().max.x <= ui.max_rect().max.x,
                        "反馈区撑宽父容器"
                    );
                },
                PanelState {
                    model,
                    toast: ToastState::default(),
                    detail_open: false,
                    action: None,
                },
            )
    }

    #[test]
    fn feedback_does_not_duplicate_header_status_pills() {
        for (status, label) in [
            (PillStatus::Ready, "就绪"),
            (PillStatus::Busy, "正在识别…"),
            (PillStatus::Loading, "模型加载中…"),
            (PillStatus::Error, "模型未加载"),
            (PillStatus::Neutral, "截图不可用"),
        ] {
            let mut model = model();
            model.pill.status = status;
            model.pill.label = label.into();
            let h = harness(model);
            assert!(
                h.query_by_label(&format!("{label} PP-OCRv6 small"))
                    .is_none()
            );
            assert!(h.query_by_label(label).is_none());
            assert!(h.query_by_label("PP-OCRv6 small").is_none());
        }
    }

    #[test]
    fn feedback_manual_reload_is_available_when_ready_and_hidden_while_busy() {
        let mut ready = harness(model());
        ready.run();
        ready.get_by_label("重试加载模型").click();
        ready.run_steps(1);
        assert_eq!(ready.state().action, Some(FeedbackAction::RetryLoad));
        let mut busy_model = model();
        busy_model.busy = true;
        let mut busy = harness(busy_model);
        busy.run();
        assert!(busy.query_by_label("重试加载模型").is_none());
    }

    #[test]
    fn feedback_cancel_requires_busy_and_capability_and_returns_action() {
        for (busy, can_cancel) in [(false, false), (false, true), (true, false), (true, true)] {
            let mut model = model();
            model.busy = busy;
            model.can_cancel = can_cancel;
            let mut h = harness(model);
            assert_eq!(h.query_by_label("取消识别").is_some(), busy && can_cancel);
            if busy && can_cancel {
                h.get_by_label("取消识别").click();
                h.run_steps(1);
                assert_eq!(h.state().action, Some(FeedbackAction::CancelRecognition));
                assert!(h.state().model.busy, "面板不得自行改变业务状态");
            }
        }
    }

    #[test]
    fn feedback_progress_is_two_pixels_and_uses_percent_value() {
        for percent in [0.0, 50.0, 100.0] {
            let mut model = model();
            model.busy = true;
            model.progress_percent = Some(percent);
            let h = harness(model);
            let progress = h.get_by_role(egui::Role::ProgressIndicator);
            assert_eq!(progress.rect().height(), theme::FOCUS_RING_WIDTH);
            assert_eq!(
                progress.accesskit_node().numeric_value(),
                Some(percent as f64)
            );
            assert!(progress.rect().max.x <= 420.0);
        }
        let mut model = model();
        model.busy = true;
        let h = harness(model);
        assert!(h.query_by_role(egui::Role::ProgressIndicator).is_none());
    }

    #[test]
    fn feedback_model_missing_keeps_paths_and_returns_load_and_reveal() {
        let missing = format!(
            "PP-OCRv6_small_{}/inference.onnx",
            "long-directory/".repeat(18)
        );
        let mut model = model();
        model.alerts.push(
            EngineFailure::ModelMissing {
                root: PathBuf::from("models"),
                missing: vec![PathBuf::from(&missing)],
            }
            .alert(),
        );
        let mut h = harness(model);
        h.get_by_label(crate::state::MODEL_MISSING_TITLE);
        h.get_by_label(&missing);
        assert!(h.query_by_label("关闭提示").is_none());
        for (label, expected) in [
            ("重试加载模型", FeedbackAction::RetryLoad),
            ("检查模型目录", FeedbackAction::RevealModelDir),
        ] {
            assert!(h.get_by_label(label).rect().max.x <= 420.0);
            h.get_by_label(label).click();
            h.run_steps(1);
            assert_eq!(h.state().action, Some(expected));
        }
    }

    #[test]
    fn feedback_failure_details_toggle_without_business_action_and_retry_returns() {
        let error = OcrError::Backend("后端详细原因\n下一行原因".into());
        let mut model = model();
        model.alerts.push(
            CompletionView::from_completion(Err(&error))
                .alert(true)
                .unwrap(),
        );
        let mut h = harness(model);
        h.get_by_label(FAILURE_TITLE);
        h.get_by_label_contains(crate::state::RETAINED_TEXT);
        assert!(h.query_by_label_contains("后端详细原因").is_none());
        h.get_by_label(DETAILS_LABEL).click();
        h.run_steps(1);
        assert!(h.state().detail_open);
        assert_eq!(h.state().action, None);
        h.get_by_label_contains("后端详细原因");
        h.get_by_label(DETAILS_LABEL).click();
        h.run_steps(1);
        assert!(!h.state().detail_open);
        assert!(h.query_by_label_contains("后端详细原因").is_none());
        h.get_by_label("重试").click();
        h.run_steps(1);
        assert_eq!(h.state().action, Some(FeedbackAction::RetryRequest));
    }

    #[test]
    fn feedback_empty_result_uses_warning_without_failure_or_details() {
        let phase = EnginePhase::Ready;
        let completion = CompletionView {
            kind: OutcomeKind::Empty,
            stage: None,
            detail: None,
            source: crate::state::CompletionSource::Recognition,
        };
        let model = FeedbackModel::derive(&FeedbackInput {
            phase: &phase,
            recognizing: false,
            reading_image: false,
            cancellation_supported: true,
            last_completion: Some(&completion),
            warnings: &[],
            model_name: "PP-OCRv6",
            model_tier: "small",
            threads: 0,
            capture_available: true,
            has_text: true,
            progress_percent: None,
        });
        let h = harness(model);
        h.get_by_label(crate::state::EMPTY_TITLE);
        assert_eq!(h.state().model.alerts[0].severity, AlertSeverity::Warning);
        assert!(h.query_by_label(FAILURE_TITLE).is_none());
        assert!(h.query_by_label(DETAILS_LABEL).is_none());
        assert!(h.query_by_label("取消识别").is_none());
    }

    #[test]
    fn feedback_multiple_alerts_keep_original_dismiss_index_and_limit_to_two() {
        let mut model = model();
        for (index, severity) in [
            AlertSeverity::Success,
            AlertSeverity::Info,
            AlertSeverity::Warning,
        ]
        .into_iter()
        .enumerate()
        {
            model.alerts.push(AlertModel {
                severity,
                title: Some(format!("提示{index}")),
                body: format!("说明{index}"),
                mono_paths: Vec::new(),
                actions: if index == 1 {
                    vec![AlertAction::Dismiss]
                } else {
                    Vec::new()
                },
                dismissible: index == 0,
            });
        }
        let mut h = harness(model);
        h.get_by_label("提示0");
        h.get_by_label("提示1");
        assert!(h.query_by_label("提示2").is_none());
        h.get_by_label("关闭").click();
        h.run_steps(1);
        assert_eq!(h.state().action, Some(FeedbackAction::Dismiss(1)));
        h.get_by_label("关闭提示").click();
        h.run_steps(1);
        assert_eq!(h.state().action, Some(FeedbackAction::Dismiss(0)));
    }

    #[test]
    fn feedback_does_not_consume_or_duplicate_toast() {
        let mut h = harness(model());
        h.state_mut().toast.show("已复制 4 个字符");
        h.run_steps(1);
        assert_eq!(
            h.state().toast.visible_at(Instant::now()),
            Some("已复制 4 个字符")
        );
        assert!(h.query_by_label("已复制 4 个字符").is_none());
    }

    #[test]
    fn feedback_extra_alerts_expand_and_dismiss_original_index_independently_of_details() {
        let mut model = model();
        for index in 0..3 {
            model.alerts.push(AlertModel {
                severity: AlertSeverity::Warning,
                title: Some(format!("提示{index}")),
                body: format!("说明{index}"),
                mono_paths: Vec::new(),
                actions: if index == 2 {
                    vec![AlertAction::Dismiss]
                } else {
                    Vec::new()
                },
                dismissible: index == 2,
            });
        }
        let mut h = harness(model);
        h.state_mut().detail_open = true;
        h.run_steps(1);
        h.get_by_label("还有 1 条");
        assert!(h.query_by_label("提示2").is_none());
        h.get_by_label("还有 1 条").click();
        h.run_steps(2);
        h.get_by_label("提示2");
        assert!(h.state().detail_open, "展开余下提示不得改变错误详情状态");
        assert_eq!(h.state().action, None);
        h.run_steps(1);
        h.get_by_label("提示2");
        h.get_by_label("关闭").click();
        h.run_steps(1);
        assert_eq!(h.state().action, Some(FeedbackAction::Dismiss(2)));
        h.get_by_label("关闭提示").click();
        h.run_steps(1);
        assert_eq!(h.state().action, Some(FeedbackAction::Dismiss(2)));
        h.get_by_label("收起其余提示").click();
        h.run_steps(2);
        assert!(h.query_by_label("提示2").is_none());
        h.get_by_label("还有 1 条");
        assert!(h.state().detail_open, "收起余下提示不得改变错误详情状态");
        assert_eq!(h.state().action, None);
    }
}
