//! 跨面板的桌面回归：驱动真实 App，组合识别、设置、历史和可访问操作。
use super::*;
use crate::test_support::*;
use egui_kittest::kittest::{NodeT, Queryable};
use std::time::Duration;

#[test]
fn drop_success_keeps_old_text_then_records_unicode_metrics_and_expiring_toast() {
    let (started, wait_started) = mpsc::channel();
    let (release, wait_release) = mpsc::channel();
    let mut app = Desktop::from_engine(
        true,
        Ok(stub_engine(move |request| {
            started.send(()).unwrap();
            wait_release.recv().unwrap();
            let mut result = result_with_text(request, "天😀\n若");
            result.metrics = OcrMetrics::from_blocks(&result.blocks);
            result.metrics.total_ms = 720;
            result.metrics.detect_ms = 120;
            result.metrics.recognize_ms = 600;
            Ok(result)
        })),
    );
    app.text = "已有文字".into();
    app.history = history_entries(&["旧历史"]);
    let mut h = harness_for(app);
    h.run();
    drop_file(&mut h, &test_png());
    pump_until(&mut h, Duration::from_secs(1), |_| {
        wait_started.try_recv().is_ok()
    });
    assert_eq!(h.state().text, "已有文字");
    assert_eq!(history_texts(h.state()), ["旧历史"]);
    assert_eq!(
        h.get_by_role(egui::accesskit::Role::MultilineTextInput)
            .value()
            .as_deref(),
        Some("已有文字")
    );
    h.get_by_label("取消识别");
    release.send(()).unwrap();
    pump_until(&mut h, Duration::from_secs(1), |app| app.pending.is_none());
    h.run();
    h.get_by_label("4 字 · 2 行");
    assert_eq!(history_texts(h.state()), ["旧历史", "天😀\n若"]);
    let metrics = h.state().history.back().unwrap().metrics;
    assert_eq!(
        (metrics.chars, metrics.lines, metrics.total_ms),
        (4, 2, 720)
    );
    assert_eq!((metrics.detect_ms, metrics.recognize_ms), (120, 600));
    h.get_by_label("历史").click();
    h.run();
    h.get_by_label("刚刚 · 4 字 · 0.72 s");
    assert_eq!(click_and_collect_copy(&mut h, "复制全部"), ["天😀\n若"]);
    h.get_by_label("已复制 4 个字符");
    let after_copy = Instant::now();
    assert_eq!(
        h.state().toast.visible_at(after_copy),
        Some("已复制 4 个字符")
    );
    assert_eq!(
        h.state()
            .toast
            .visible_at(after_copy + Duration::from_millis(1800)),
        None
    );
    assert_eq!(h.state().text, "天😀\n若");
}

#[test]
fn history_drawer_and_find_actions_use_available_width() {
    for width in [720.0, 600.0] {
        let mut app = Desktop {
            text: "天若天若".into(),
            history: history_entries(&["历史记录"]),
            ..Default::default()
        };
        app.search.open = true;
        let mut h = harness_for(app);
        h.set_size(egui::vec2(width, 520.0));
        h.run();
        h.get_by_label("查找").click();
        h.run();
        h.get_by_label("查找").type_text("天若");
        h.run();
        h.get_by_label("替换为").click();
        h.run();
        h.get_by_label("替换为").type_text("文字");
        h.run();
        h.get_by_label("历史").click();
        h.run();
        let editor = h.get_by_label("编辑工作区").rect();
        assert!(editor.width() >= 340.0);
        for label in ["查找", "替换为", "查找下一处", "替换", "全部替换"] {
            let rect = h.get_by_label(label).rect();
            assert!(
                editor.contains_rect(rect),
                "{width}: {label}: {rect:?}, {editor:?}"
            );
        }
        if width < 720.0 {
            h.key_press(egui::Key::Escape);
            h.run();
        }
        h.get_by_label("全部替换").click();
        h.run();
        assert_eq!(h.state().text, "文字文字");
        assert_eq!(history_texts(h.state()), ["历史记录"]);
        assert_eq!(h.state().show_history, width >= 720.0);
    }
}

#[test]
fn dirty_settings_survive_import_subdialog_and_discard_needs_confirmation() {
    let file = ModalFile::new("layer-draft");
    let mut app = Desktop {
        text: "当前文字".into(),
        history: history_entries(&["历史快照"]),
        settings_save_path: Some(file.0.clone()),
        ..Default::default()
    };
    app.settings.save(&file.0).unwrap();
    let saved = std::fs::read(&file.0).unwrap();
    app.show_history = true;
    let mut h = harness_for(app);
    h.run();
    h.get_by_label("设置").click();
    h.run();
    assert!(h.query_by_label("历史抽屉").is_none());
    h.get_by_label("识别成功后自动复制").click();
    h.run();
    h.get_by_label("有未保存的修改");
    h.get_by_label("从旧版天若 OCR 导入检测参数…")
        .scroll_to_me();
    h.run();
    h.get_by_label("从旧版天若 OCR 导入检测参数…").click();
    h.run();
    h.get_by_label("导入旧版 OCR2 参数");
    assert!(!h.state().show_history);
    assert!(h.query_by_label("保存设置").is_none());
    // 从设置进入导入时，未保存的草稿必须保留；关闭导入后回到设置。
    h.get_by_label("关闭").click();
    h.run();
    assert_eq!(h.state().layer, state::Layer::Settings);
    assert_eq!(
        h.state().settings_draft.auto_copy,
        !h.state().settings.auto_copy
    );
    h.get_by_label("有未保存的修改");
    assert_eq!(std::fs::read(&file.0).unwrap(), saved);
    // 取消不能静默丢草稿，确认放弃后才关闭并恢复已保存值。
    h.get_by_label("取消").click();
    h.run();
    h.get_by_label("放弃未保存的修改？");
    h.get_by_label("放弃修改").click();
    h.run();
    assert_eq!(h.state().layer, state::Layer::None);
    assert!(h.state().settings.auto_copy);
    assert_eq!(h.state().settings_draft, h.state().settings);
    h.get_by_label("历史").click();
    h.run();
    h.get_by_label("历史抽屉");
    h.state_mut().open_settings();
    h.run();
    assert_eq!(h.state().settings_draft, h.state().settings);
    assert!(h.state().settings.auto_copy);
    assert_eq!(std::fs::read(&file.0).unwrap(), saved);
    assert_eq!(h.state().text, "当前文字");
    assert_eq!(history_texts(h.state()), ["历史快照"]);
    assert!(h.query_by_label("历史抽屉").is_none());
}

#[test]
fn clear_history_then_drop_repopulates_once_with_new_metrics() {
    let mut app = Desktop::from_engine(
        true,
        Ok(stub_engine(|request| {
            let mut result = result_with_text(request, "新😀");
            result.metrics = OcrMetrics::from_blocks(&result.blocks);
            result.metrics.total_ms = 340;
            Ok(result)
        })),
    );
    app.text = "保留编辑".into();
    app.history = history_entries(&["旧一", "旧二"]);
    app.show_history = true;
    let mut h = harness_for(app);
    h.run();
    h.get_by_label("清空历史").click();
    h.run();
    h.get_by_label("清空全部 2 条记录？");
    h.get_by_label("清空").click();
    h.run();
    h.get_by_label("已清空历史");
    h.get_by_label("还没有识别记录");
    assert_eq!(h.state().text, "保留编辑");
    drop_file(&mut h, &test_png());
    pump_until(&mut h, Duration::from_secs(1), |app| app.text == "新😀");
    h.run();
    assert_eq!(history_texts(h.state()), ["新😀"]);
    let entry = h.state().history.back().unwrap();
    assert_eq!(
        (
            entry.metrics.chars,
            entry.metrics.lines,
            entry.metrics.total_ms
        ),
        (2, 1, 340)
    );
    h.get_by_label("刚刚 · 2 字 · 0.34 s");
    assert!(h.query_by_label("旧一").is_none());
    assert!(h.query_by_label("旧二").is_none());
}

#[test]
fn invalid_then_valid_settings_save_preserves_result_and_history_metrics() {
    let file = ModalFile::new("result-settings");
    let mut app = Desktop {
        pending: Some(Generation(1)),
        ..Default::default()
    };
    let mut completion = result(1, "已识别😀");
    completion.result.as_mut().unwrap().metrics.total_ms = 415;
    app.receive(completion);
    app.settings_save_path = Some(file.0.clone());
    app.settings.auto_copy = false;
    app.settings.save(&file.0).unwrap();
    let saved = std::fs::read(&file.0).unwrap();
    let snapshot = app.history.back().unwrap().clone();
    app.open_settings();
    app.settings_draft.directory = "bad\nmodel".into();
    app.settings_draft.auto_copy = true;
    let mut h = harness_for(app);
    h.run();
    h.get_by_label("保存设置").click();
    h.run();
    h.get_by_label("模型目录不能包含换行");
    assert_eq!(std::fs::read(&file.0).unwrap(), saved);
    assert_eq!(h.state().layer, state::Layer::Settings);
    assert!(h.state().settings_draft.auto_copy);
    assert!(!h.state().settings.auto_copy);
    h.state_mut().settings_draft.directory.clear();
    h.get_by_label("保存设置").click();
    h.run();
    assert_eq!(h.state().layer, state::Layer::Settings);
    // 仅输出/历史项改变，不需要重启：提示必须与字段的“需重启”标记一致。
    h.get_by_label("已保存，立即生效");
    assert!(h.state().settings.auto_copy);
    assert_ne!(std::fs::read(&file.0).unwrap(), saved);
    assert_eq!(h.state().text, "已识别😀");
    assert_eq!(h.state().history.len(), 1);
    let entry = h.state().history.back().unwrap();
    assert_eq!(entry.metrics, snapshot.metrics);
    assert_eq!(entry.at, snapshot.at);
    assert!(Arc::ptr_eq(&entry.text, &snapshot.text));
    h.get_by_label("取消").click();
    h.run();
    h.get_by_label("4 字 · 1 行");
}

#[test]
fn icon_accessibility_names_remain_queryable_across_breakpoints_and_layers() {
    for width in [720.0, 600.0, 420.0] {
        let mut h = harness_for(Desktop {
            text: "文字".into(),
            ..Default::default()
        });
        h.set_size(egui::vec2(width, 520.0));
        h.run();
        let labels: &[&str] = &["历史", "设置", "文字工具"];
        for label in labels {
            let node = h.get_by_label(label);
            assert_eq!(node.accesskit_node().role(), egui::accesskit::Role::Button);
            assert_eq!(node.accesskit_node().label().as_deref(), Some(*label));
            assert!(node.rect().is_positive());
        }
        h.get_by_label("历史").click();
        h.run();
        if width < 560.0 {
            let close = h.get_by_label("关闭历史");
            assert_eq!(close.accesskit_node().label().as_deref(), Some("关闭历史"));
            close.click();
            h.run();
        }
        h.state_mut().open_settings();
        h.run();
        for layer in [state::Layer::Settings, state::Layer::Import] {
            if layer == state::Layer::Import {
                h.state_mut().open_import();
                h.run();
            }
            let close = h.get_by_label("关闭");
            assert_eq!(close.accesskit_node().role(), egui::accesskit::Role::Button);
            assert_eq!(close.accesskit_node().label().as_deref(), Some("关闭"));
            close.click();
            h.run();
            assert_eq!(h.state().layer, state::Layer::None);
        }
    }
}

#[test]
fn contract_labels_remain_queryable_across_search_history_and_modal_states() {
    let mut app = Desktop::from_engine(false, Ok(fake_engine()));
    app.text = "契约正文".into();
    app.history = history_entries(&["历史正文"]);
    let mut h = harness_for(app);
    h.run();
    h.get_by_label("文字工具").click();
    h.run();
    for label in [
        capture_button_label(),
        "复制全部",
        "合并复制",
        "合并断行",
        "查找替换",
        "历史",
        "设置",
    ] {
        h.get_by_label(label);
    }
    #[cfg(windows)]
    h.get_by_label(state::DPI_WARNING);
    h.get_by_label("查找替换").click();
    h.run();
    h.get_by_label("查找").click();
    h.run();
    h.get_by_label("查找").type_text("不存在");
    h.run();
    for label in ["未找到", "查找下一处", "替换", "全部替换"] {
        h.get_by_label(label);
    }
    h.get_by_label("历史").click();
    h.run();
    h.get_by_label("历史正文").hover();
    h.run();
    for label in ["清空历史", "复制", "载入编辑"] {
        h.get_by_label(label);
    }
    h.state_mut().open_settings();
    h.run();
    for label in ["保存设置", "恢复默认", "从旧版天若 OCR 导入检测参数…"] {
        h.get_by_label(label);
    }
    h.state_mut().open_import();
    h.state_mut().legacy_preview.config = Some(legacy_config::LegacyConfig {
        det_limit_side_len: Some(0),
        ..Default::default()
    });
    h.run();
    for label in [
        "读取并预览",
        "应用到当前会话",
        "检测边长：旧版 0，已调整为上限 4000",
    ] {
        h.get_by_label(label);
    }
    h.state_mut().close_layer();
    h.state_mut().phase = EnginePhase::Loading;
    h.state_mut().engine_failed(EngineFailure::ModelMissing {
        root: PathBuf::from("missing-models"),
        missing: vec![PathBuf::from("missing-models/det/inference.onnx")],
    });
    h.run();
    for label in ["重试加载模型", "检查模型目录"] {
        h.get_by_label(label);
    }
}

#[test]
fn imported_options_affect_next_request_without_mutating_saved_settings_or_history() {
    let file = ModalFile::new("options-settings");
    let xml = ModalFile::new("options-import");
    std::fs::write(
        &xml.0,
        "<configuration><OCR2><add key='maxSideLen' value='0'/></OCR2></configuration>",
    )
    .unwrap();
    let (sent, received) = mpsc::channel();
    let mut app = Desktop::from_engine(
        true,
        Ok(stub_engine(move |request| {
            sent.send(request.options.det_limit_side_len).unwrap();
            Ok(result_with_text(request, "新请求结果"))
        })),
    );
    app.settings.save(&file.0).unwrap();
    let saved = std::fs::read(&file.0).unwrap();
    app.pending = Some(Generation(1));
    let mut old = result(1, "原始快照");
    old.result.as_mut().unwrap().metrics.total_ms = 735;
    app.receive(old);
    app.generation = 1;
    let snapshot = app.history.back().unwrap().clone();
    app.open_import();
    app.legacy_path = xml.0.to_string_lossy().into_owned();
    let mut h = harness_for(app);
    h.run();
    h.get_by_label("读取并预览").click();
    pump_until(&mut h, Duration::from_secs(1), |app| {
        app.legacy_preview.config.is_some()
    });
    h.run();
    h.get_by_label("检测边长：旧版 0，已调整为上限 4000");
    h.get_by_label("应用到当前会话").click();
    h.run();
    assert_eq!(h.state().text, "原始快照");
    assert_eq!(h.state().history.back().unwrap().metrics, snapshot.metrics);
    assert!(received.try_recv().is_err());
    drop_file(&mut h, &test_png());
    pump_until(&mut h, Duration::from_secs(1), |app| {
        app.text == "新请求结果"
    });
    assert_eq!(received.recv_timeout(Duration::from_secs(1)).unwrap(), 4000);
    assert!(received.try_recv().is_err());
    assert_eq!(h.state().generation, 2);
    assert_eq!(history_texts(h.state()), ["原始快照", "新请求结果"]);
    assert_eq!(h.state().history.front().unwrap().metrics, snapshot.metrics);
    assert!(Arc::ptr_eq(
        &h.state().history.front().unwrap().text,
        &snapshot.text
    ));
    assert_eq!(std::fs::read(&file.0).unwrap(), saved);
    assert_eq!(h.state().settings, settings::Settings::default());
}
