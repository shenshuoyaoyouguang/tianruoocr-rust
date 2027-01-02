use super::*;
use crate::test_support::*;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use std::sync::{
    Arc, Condvar, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};
use tianruo_core::{OcrError, OcrResult};

#[test]
fn layout_breakpoints_show_expected_actions() {
    for width in [720.0, 600.0, 420.0] {
        let mut harness = harness_for(Desktop {
            text: "测试结果".into(),
            ..Default::default()
        });
        harness.set_size(egui::vec2(width, 520.0));
        harness.run();
        let capture = harness.get_by_label(capture_button_label()).rect();
        assert_eq!(capture.height(), theme::BTN_LG);
        assert_eq!(capture.top(), theme::HEADER_H + (theme::SPACE_5 / 2.0));
        // 翻译固定为第二位：截图识别之后、复制全部之前；选择图片已移除。
        let translate = harness.get_by_label("翻译").rect();
        let copy = harness.get_by_label("复制全部").rect();
        assert!(
            capture.right() <= translate.left() && translate.right() <= copy.left(),
            "{width}: capture={capture:?} translate={translate:?} copy={copy:?}"
        );
        assert!(harness.query_by_label("选择图片…").is_none());
        for label in [
            capture_button_label(),
            "翻译",
            "复制全部",
            "文字工具",
            "历史",
            "设置",
        ] {
            let rect = harness.get_by_label(label).rect();
            assert!(
                rect.left() >= 0.0 && rect.right() <= width,
                "{width}: {label} {rect:?}"
            );
        }
        let labels = [
            capture_button_label(),
            "翻译",
            "复制全部",
            "文字工具",
            "历史",
            "设置",
        ];
        for (index, label) in labels.iter().enumerate() {
            let rect = harness.get_by_label(label).rect();
            for other in &labels[index + 1..] {
                assert!(
                    !rect.intersects(harness.get_by_label(other).rect()),
                    "{width}: {label} 与 {other} 重叠"
                );
            }
        }
        assert_eq!(
            harness.get_by_label("设置").rect().right(),
            width - theme::SPACE_4
        );
        assert!(
            harness.get_by_label("历史").rect().right()
                < harness.get_by_label("设置").rect().left()
        );
        if width >= 560.0 {
            for label in ["翻译", "复制全部", "文字工具", "历史", "设置"] {
                let rect = harness.get_by_label(label).rect();
                assert!(
                    rect.right() <= width && rect.center().y == capture.center().y,
                    "{label}: {rect:?}"
                );
            }
        } else {
            let copy = harness.get_by_label("复制全部");
            assert!(!copy.accesskit_node().is_disabled());
            assert_eq!(copy.rect().center().y, capture.center().y);
            assert!(harness.get_by_label("文字工具").rect().top() > capture.bottom());
        }
        for label in ["合并复制", "合并断行", "查找替换"] {
            assert!(harness.query_by_label(label).is_none());
        }
        harness.get_by_label("文字工具").click();
        harness.run();
        for label in ["复制全部", "合并复制", "合并断行", "查找替换"] {
            harness.get_by_label(label);
        }
        harness.get_by_label("查找替换").click();
        harness.run();
        assert!(harness.state().search.open);
        assert_eq!(
            click_and_collect_copy(&mut harness, "复制全部"),
            ["测试结果"]
        );
    }
}

#[test]
fn empty_state_actions_stack_without_pick_button_and_pick_flow_preserves_text() {
    let mut harness = harness_for(Desktop::from_engine(
        true,
        Ok(stub_engine(text_result("图片文字"))),
    ));
    harness.set_size(egui::vec2(420.0, 360.0));
    harness.run();
    harness.get_by_label("拖入图片，或框选屏幕文字");
    let captures: Vec<_> = harness
        .get_all_by_label(capture_button_label())
        .map(|node| node.rect())
        .collect();
    assert_eq!(captures.len(), 2);
    // 选择图片按钮已在顶部与空状态移除：图片可直接拖入。
    assert!(harness.query_by_label("选择图片…").is_none());
    for capture in &captures {
        assert!(capture.left() >= 0.0 && capture.right() <= 420.0);
        assert!(capture.bottom() <= 360.0);
    }
    assert!(harness.get_by_label("翻译").accesskit_node().is_disabled());
    harness.state_mut().text = "旧文本".into();
    let generation = harness.state().generation;
    harness.state_mut().on_pick_image(Ok(None));
    assert_eq!(harness.state().text, "旧文本");
    assert_eq!(harness.state().generation, generation);
    assert_eq!(harness.state().pending, None);
    harness
        .state_mut()
        .on_pick_image(Err(OcrError::Backend("测试选择失败".into())));
    assert_eq!(harness.state().text, "旧文本");
    harness.run();
    harness.get_by_label("无法选择图片：测试选择失败");
    harness.state_mut().on_pick_image(Ok(Some(test_png())));
    assert_eq!(harness.state().generation, generation + 1);
    pump_until(&mut harness, Duration::from_secs(5), |app| {
        app.text == "图片文字"
    });
    assert!(harness.state().issue().is_none());
}

#[test]
fn hovering_files_highlights_window_without_dropping() {
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let observed = calls.clone();
    let mut harness = harness_for(Desktop::from_engine(
        true,
        Ok(stub_engine(move |request| {
            observed.fetch_add(1, Ordering::SeqCst);
            Ok(result_with_text(request, "悬停后识别"))
        })),
    ));
    harness.run_steps(3);
    let png = test_png();
    harness.input_mut().hovered_files.push(egui::HoveredFile {
        path: Some(png.clone()),
        ..Default::default()
    });
    harness.run_steps(3);
    assert!(harness.state().hovering_files);
    harness.get_by_label("松开鼠标开始识别");
    assert_eq!(harness.state().generation, 0);
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    harness.input_mut().hovered_files.clear();
    harness.run_steps(3);
    assert!(!harness.state().hovering_files);
    assert!(harness.query_by_label("松开鼠标开始识别").is_none());
    drop_file(&mut harness, &png);
    pump_until(&mut harness, Duration::from_secs(5), |app| {
        app.text == "悬停后识别"
    });
    harness.run_steps(3);
    assert_eq!(harness.state().generation, 1);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[test]
fn find_bar_shows_count_and_not_found_without_losing_focus() {
    let mut app = Desktop {
        text: "天😀天😀".into(),
        ..Default::default()
    };
    app.search.open = true;
    let mut harness = harness_for(app);
    harness.run();
    assert!(harness.get_by_label("替换").accesskit_node().is_disabled());
    assert!(
        harness
            .get_by_label("全部替换")
            .accesskit_node()
            .is_disabled()
    );
    harness.get_by_label("查找").click();
    harness.run();
    harness.get_by_label("查找").type_text("天😀");
    harness.run();
    // 尚未定位到任何一处时显示总数，点击“查找下一处”后才显示当前序号。
    harness.get_by_label("共 2 处");
    harness.get_by_label("查找下一处").click();
    harness.run();
    harness.get_by_label("1 / 2");
    harness.get_by_label("查找下一处").click();
    harness.run();
    harness.get_by_label("2 / 2");
    harness.get_by_label("查找").click();
    harness.run();
    harness
        .get_by_label("查找")
        .set_text_value_accesskit("不存在");
    harness.run();
    harness.get_by_label("未找到");
    assert!(
        harness
            .get_by_label("查找下一处")
            .accesskit_node()
            .is_disabled()
    );
    assert!(harness.get_by_label("替换").accesskit_node().is_disabled());
    assert!(
        harness
            .get_by_label("全部替换")
            .accesskit_node()
            .is_disabled()
    );
    assert!(harness.get_by_label("查找").is_focused());
    assert!(harness.output().shapes.iter().any(|shape| {
        matches!(&shape.shape, egui::Shape::Rect(rect) if rect.stroke.color == theme::WARN_FG)
    }));
    assert_eq!(harness.state().text, "天😀天😀");
}

#[test]
fn search_enter_shift_enter_and_escape_work_from_query_field() {
    let mut app = Desktop {
        text: "甲 乙 甲 丙 甲".into(),
        ..Default::default()
    };
    app.search.open = true;
    let mut harness = harness_for(app);
    harness.run();
    harness.get_by_label("查找").click();
    harness.run();
    harness.get_by_label("查找").type_text("甲");
    harness.run();
    harness.get_by_label("共 3 处");

    harness.key_press(egui::Key::Enter);
    harness.run();
    harness.get_by_label("1 / 3");
    assert!(
        harness.get_by_label("查找").is_focused(),
        "Enter 查找后焦点应留在查找框，便于连续跳转"
    );
    harness.key_press(egui::Key::Enter);
    harness.run();
    harness.get_by_label("2 / 3");
    harness.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Enter);
    harness.run();
    harness.get_by_label("1 / 3");
    harness.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Enter);
    harness.run();
    harness.get_by_label("3 / 3");

    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(!harness.state().search.open);
    assert!(harness.query_by_label("查找").is_none());
    assert!(
        harness
            .get_by_role(egui::accesskit::Role::MultilineTextInput)
            .is_focused(),
        "Esc 关闭查找栏后应把焦点还给编辑器"
    );
}

#[test]
fn search_enter_applies_same_frame_text_before_jumping() {
    let mut app = Desktop {
        text: "甲 乙 甲 丙 甲".into(),
        ..Default::default()
    };
    app.search.open = true;
    let mut harness = harness_for(app);
    harness.run();
    harness.get_by_label("查找").click();
    harness.run();
    // 同一帧到达“输入文字 + Enter”：先应用文字再查找，不能沿用空/旧查询词。
    harness
        .input_mut()
        .events
        .push(egui::Event::Text("甲".into()));
    harness.key_press(egui::Key::Enter);
    harness.run();
    harness.get_by_label("1 / 3");
    assert!(
        harness.get_by_label("查找").is_focused(),
        "Enter 查找后焦点应留在查找框"
    );
}

#[test]
fn escape_goes_to_settings_modal_before_underlying_search_bar() {
    let mut app = Desktop {
        text: "查找目标".into(),
        ..Default::default()
    };
    app.search.open = true;
    app.open_settings();
    app.settings_draft.auto_copy = !app.settings.auto_copy;
    let mut harness = harness_for(app);
    harness.run();
    harness.key_press(egui::Key::Escape);
    harness.run();
    // 第一次 Esc 必须落在最上层设置模态：进入放弃确认，底层查找栏保持原样。
    assert_eq!(harness.state().layer, state::Layer::Settings);
    harness.get_by_label("放弃未保存的修改？");
    assert!(
        harness.state().search.open,
        "模态打开时底层编辑器不得吞掉 Esc 或关闭查找栏"
    );
    // 第二次 Esc 取消确认条，仍不应影响查找栏或被遮住的编辑器。
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(harness.query_by_label("放弃未保存的修改？").is_none());
    assert_eq!(harness.state().layer, state::Layer::Settings);
    assert!(harness.state().search.open);
}

#[test]
fn clean_settings_enter_in_directory_does_not_save() {
    let file = ModalFile::new("clean-enter");
    let mut app = Desktop {
        settings_save_path: Some(file.0.clone()),
        ..Default::default()
    };
    app.open_settings();
    let mut harness = harness_for(app);
    harness.run();
    harness
        .get_all_by_label("模型目录")
        .find(|node| node.accesskit_node().role() == egui::accesskit::Role::TextInput)
        .unwrap()
        .click();
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert!(!file.0.exists(), "干净状态回车不应绕过禁用的保存按钮写盘");
    assert_eq!(harness.state().layer, state::Layer::Settings);
    assert!(harness.state().settings_status.is_none());
    harness.get_by_label("设置已与保存值同步");
}

#[test]
fn editor_card_statistics_and_search_fields_fit_all_widths() {
    // 默认与窄窗口下原文与译文并排（或堆叠）后，查找栏仍须全部落在窗口内。
    // 1400 宽时半栏足以单行容纳查找栏，额外核对单行对齐与底色高度。
    for width in [1400.0, 720.0, 600.0, 420.0] {
        let mut app = Desktop {
            text: "天😀\n若".into(),
            ..Default::default()
        };
        app.search.open = true;
        let mut harness = harness_for(app);
        harness.set_size(egui::vec2(width, 520.0));
        harness.run();
        harness.get_by_label("识别结果");
        harness.get_by_label("4 字 · 2 行");
        for label in ["查找", "替换为", "查找下一处", "替换", "全部替换"] {
            let rect = harness.get_by_label(label).rect();
            assert!(
                rect.left() >= 0.0 && rect.right() <= width,
                "{width}: {label} {rect:?}"
            );
        }
        if width == 1400.0 {
            let query = harness.get_by_label("查找").rect();
            let replace = harness.get_by_label("全部替换").rect();
            assert_eq!(query.center().y, replace.center().y);
            let search_frame = harness
                .output()
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Rect(rect)
                        if rect.fill == theme::N25
                            && rect.rect.width() > theme::BTN_SM * 8.0
                            && (rect.rect.height() - (theme::BTN_SM + theme::SPACE_4)).abs()
                                < 0.5
                            && rect.rect.contains(query.center()) =>
                    {
                        Some(rect.rect)
                    }
                    _ => None,
                })
                .expect("宽布局应绘制完整查找栏底色");
            assert_eq!(search_frame.height(), theme::BTN_SM + theme::SPACE_4);
        }
    }
}

#[test]
fn panel_actions_open_history_settings_and_settings_import() {
    for label in ["历史", "设置"] {
        let mut harness = harness_for(Desktop::default());
        harness.set_size(egui::vec2(720.0, 520.0));
        harness.run();
        assert!(harness.query_by_label("导入旧版参数").is_none());
        assert!(
            harness
                .query_by_label("从旧版天若 OCR 导入检测参数…")
                .is_none()
        );
        harness.get_by_label(label).click();
        harness.run();
        assert_eq!(harness.state().show_history, label == "历史");
        assert_eq!(
            harness.state().layer,
            if label == "设置" {
                state::Layer::Settings
            } else {
                state::Layer::None
            }
        );
        if label == "设置" {
            harness
                .get_by_label("从旧版天若 OCR 导入检测参数…")
                .scroll_to_me();
            harness.run();
            harness.get_by_label("从旧版天若 OCR 导入检测参数…").click();
            harness.run();
            assert_eq!(harness.state().layer, state::Layer::Import);
            harness.get_by_label("导入旧版 OCR2 参数");
            assert!(harness.query_by_label("识别引擎").is_none());
        }
    }
}

#[test]
fn model_load_failure_shows_error_and_disables_actions() {
    let mut harness = harness_for(Desktop::from_engine(true, Err("模型文件缺失".into())));
    harness.run();
    harness.get_by_label("模型未加载");
    harness.get_by_label("初始化失败：模型文件缺失");
    assert!(
        harness
            .get_all_by_label(capture_button_label())
            .next()
            .unwrap()
            .accesskit_node()
            .is_disabled()
    );
    assert!(
        harness
            .get_by_label("复制全部")
            .accesskit_node()
            .is_disabled()
    );
}

#[cfg(windows)]
#[test]
fn unavailable_dpi_mode_disables_capture_with_loaded_model() {
    let engine = stub_engine(text_result("ok"));
    let mut harness = harness_for(Desktop::from_engine(false, Ok(engine)));
    harness.run();
    harness.get_by_label("当前进程未处于 Per-Monitor V2 DPI 模式，截图已禁用");
    assert!(
        harness
            .get_all_by_label(capture_button_label())
            .next()
            .unwrap()
            .accesskit_node()
            .is_disabled()
    );
}

#[test]
fn loaded_model_ui_reports_size_and_enables_capture_only() {
    let engine = stub_engine(text_result("ok"));
    let mut harness = harness_for(Desktop::from_engine(true, Ok(engine)));
    harness.run();
    harness.get_by_label("就绪 PP-OCRv6 均衡 small · 本地 CPU · 自动线程");
    assert!(
        !harness
            .get_all_by_label(capture_button_label())
            .next()
            .unwrap()
            .accesskit_node()
            .is_disabled()
    );
    assert!(
        harness
            .get_by_label("复制全部")
            .accesskit_node()
            .is_disabled()
    );
}

#[test]
fn dropped_png_runs_ocr_updates_editor_and_copies_text() {
    let mut harness = harness_for(Desktop {
        phase: EnginePhase::Ready,
        engine: Some(stub_engine(text_result("第一行\n第二行"))),
        ..Default::default()
    });
    harness.run();
    drop_file(&mut harness, &test_png());
    pump_until(&mut harness, Duration::from_secs(10), |app| {
        app.pending.is_none() && !app.text.is_empty()
    });
    assert_eq!(harness.state().text, "第一行\n第二行");
    assert_eq!(harness.state().issue(), None);
    harness.run();
    harness.get_by_label("截图不可用 PP-OCRv6 均衡 small · 本地 CPU · 自动线程");
    let editor = harness.get_by_role(egui::accesskit::Role::MultilineTextInput);
    assert_eq!(editor.value().as_deref(), Some("第一行\n第二行"));

    let copied = click_and_collect_copy(&mut harness, "复制全部");
    assert_eq!(copied, ["第一行\n第二行"]);
}

#[test]
fn new_ocr_does_not_inherit_a_search_selection() {
    use egui::accesskit::Role;
    let mut harness = harness_for(Desktop {
        phase: EnginePhase::Ready,
        engine: Some(stub_engine(text_result("Invoice 12345 paid"))),
        text: "Old ref:abcde now".into(),
        ..Default::default()
    });
    harness.run();
    harness.get_by_label("文字工具").click();
    harness.run();
    harness.get_by_label("查找替换").click();
    harness.run();
    harness
        .get_all_by_role(Role::TextInput)
        .next()
        .unwrap()
        .set_text_value_accesskit("abcde");
    harness.run();
    harness.get_by_label("查找下一处").click();
    harness.run();
    assert!(harness.get_by_role(Role::MultilineTextInput).is_focused());
    drop_file(&mut harness, &test_png());
    pump_until(&mut harness, Duration::from_secs(5), |app| {
        app.text == "Invoice 12345 paid"
    });
    harness.get_by_role(Role::MultilineTextInput).type_text("X");
    harness.run();
    assert_eq!(harness.state().text, "Invoice 12345 paidX");
}

#[test]
fn clearing_text_keeps_native_editor_focus_input_paste_and_undo() {
    use egui::accesskit::Role;
    let mut harness = harness_for(Desktop {
        text: "原有文字".into(),
        ..Default::default()
    });
    harness.run();
    harness.get_by_role(Role::MultilineTextInput).click();
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness.run();
    harness.key_press(egui::Key::Backspace);
    harness.run();
    assert_eq!(harness.state().text, "");
    harness.run_steps(3);
    assert!(harness.get_by_role(Role::MultilineTextInput).is_focused());
    assert!(harness.output().shapes.iter().any(|shape| {
        matches!(&shape.shape, egui::Shape::Text(text)
                if text.galley.text() == "在此粘贴或编辑文字")
    }));
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    harness.run();
    assert_eq!(harness.state().text, "原有文字");
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness.run();
    harness.key_press(egui::Key::Backspace);
    harness.run();
    harness
        .get_by_role(Role::MultilineTextInput)
        .type_text("新输入");
    harness.run();
    harness
        .input_mut()
        .events
        .push(egui::Event::Paste("粘贴文字".into()));
    harness.run();
    assert_eq!(harness.state().text, "新输入粘贴文字");
    assert!(harness.get_by_role(Role::MultilineTextInput).is_focused());
}

#[test]
fn initial_empty_state_can_open_native_editor() {
    use egui::accesskit::Role;
    let mut harness = harness_for(Desktop::default());
    harness.set_size(egui::vec2(420.0, 360.0));
    harness.run();
    harness.get_by_label("拖入图片，或框选屏幕文字");
    let entry = harness.get_by_label("在此粘贴或编辑文字");
    assert!(entry.rect().bottom() <= 360.0);
    entry.click();
    harness.run();
    harness.get_by_role(Role::MultilineTextInput).click();
    harness.run();
    harness
        .get_by_role(Role::MultilineTextInput)
        .type_text("初次编辑");
    harness.run();
    assert_eq!(harness.state().text, "初次编辑");
    assert!(!harness.state().search.open);
}

#[test]
fn merged_copy_matches_editor_without_changing_the_original() {
    let mut harness = harness_for(Desktop {
        text: "123\n456".into(),
        ..Default::default()
    });
    harness.run();
    harness.get_by_label("文字工具").click();
    harness.run();
    let copied = click_and_collect_copy(&mut harness, "合并复制");
    assert_eq!(copied, ["123 456"]);
    assert_eq!(harness.state().text, "123\n456");
    harness.get_by_label("文字工具").click();
    harness.run();
    harness.get_by_label("合并断行").click();
    harness.run();
    assert_eq!(harness.state().text, copied[0]);
}

#[test]
fn dropped_unsupported_file_shows_read_error_and_keeps_text() {
    let mut harness = harness_for(Desktop {
        phase: EnginePhase::Ready,
        engine: Some(stub_engine(text_result("ok"))),
        text: "已有文本".into(),
        ..Default::default()
    });
    harness.run();
    let path = test_file("notes.txt", b"not an image");
    drop_file(&mut harness, &path);
    pump_until(&mut harness, Duration::from_secs(5), |app| {
        app.issue().is_some()
    });
    let error = harness
        .state()
        .issue()
        .clone()
        .expect("read error must be reported");
    assert!(error.starts_with("无法读取图片："), "{error}");
    assert_eq!(harness.state().text, "已有文本");
    assert_eq!(harness.state().pending, None);
    harness.run();
    harness.get_by_label("无法读取图片");
    assert!(
        !harness
            .get_by_label("复制全部")
            .accesskit_node()
            .is_disabled()
    );
}

#[test]
fn backend_failure_is_shown_and_keeps_existing_text() {
    let mut harness = harness_for(Desktop {
        phase: EnginePhase::Ready,
        engine: Some(stub_engine(|_| Err(OcrError::Backend("识别失败".into())))),
        text: "保留".into(),
        ..Default::default()
    });
    harness.run();
    drop_file(&mut harness, &test_png());
    pump_until(&mut harness, Duration::from_secs(10), |app| {
        app.issue().is_some()
    });
    assert_eq!(harness.state().issue().as_deref(), Some("识别失败"));
    assert_eq!(harness.state().text, "保留");
    assert_eq!(harness.state().pending, None);
    harness.run();
    harness.get_by_label("识别失败");
}

#[test]
fn empty_ocr_result_reports_no_text() {
    let mut harness = harness_for(Desktop {
        phase: EnginePhase::Ready,
        engine: Some(stub_engine(|request| {
            Ok(OcrResult {
                generation: request.generation,
                blocks: Vec::new(),
                metrics: tianruo_core::OcrMetrics::default(),
            })
        })),
        ..Default::default()
    });
    harness.run();
    drop_file(&mut harness, &test_png());
    pump_until(&mut harness, Duration::from_secs(10), |app| {
        app.issue().is_some()
    });
    assert_eq!(harness.state().issue().as_deref(), Some("未识别到文字"));
    assert_eq!(harness.state().text, "");
    harness.run();
    harness.get_by_label("未识别到文字");
}

#[test]
fn editing_text_clears_pending_and_late_result_is_ignored() {
    let (started, wait_started) = std::sync::mpsc::channel();
    let (release, wait_release) = std::sync::mpsc::channel();
    let mut harness = harness_for(Desktop {
        phase: EnginePhase::Ready,
        engine: Some(stub_engine(move |request| {
            started.send(()).unwrap();
            wait_release.recv().unwrap();
            Ok(result_with_text(request, "迟到的结果"))
        })),
        ..Default::default()
    });
    harness.run();
    drop_file(&mut harness, &test_png());
    pump_until(&mut harness, Duration::from_secs(5), |_| {
        wait_started.try_recv().is_ok()
    });
    assert_eq!(harness.state().pending, Some(Generation(1)));
    harness.get_by_label_contains("正在识别… PP-OCRv6 均衡 small · 本地 CPU · 自动线程");

    let editor = harness.get_by_role(egui::accesskit::Role::MultilineTextInput);
    editor.click();
    editor.type_text("手工输入");
    pump_until(&mut harness, Duration::from_secs(5), |app| {
        app.text == "手工输入"
    });
    assert_eq!(harness.state().text, "手工输入");
    assert_eq!(harness.state().pending, None);

    release.send(()).unwrap();
    let Some(engine) = &harness.state().engine else {
        panic!("expected a loaded OCR engine")
    };
    let completion = engine
        .worker
        .recv_timeout(Duration::from_secs(5))
        .expect("late OCR result never arrived");
    assert_eq!(completion.result.as_ref().unwrap().text(), "迟到的结果");
    harness.state_mut().receive(completion);
    harness.step();
    assert_eq!(harness.state().text, "手工输入");
    assert_eq!(harness.state().issue(), None);
}

#[test]
fn rapid_drops_keep_only_the_latest_result() {
    let gate = Arc::new((Mutex::new(false), Condvar::new()));
    let started = Arc::new(AtomicBool::new(false));
    let backend_gate = Arc::clone(&gate);
    let backend_started = Arc::clone(&started);
    let mut harness = harness_for(Desktop {
        phase: EnginePhase::Ready,
        engine: Some(stub_engine(move |request| {
            if request.generation == Generation(1) {
                backend_started.store(true, Ordering::SeqCst);
                let (lock, condvar) = &*backend_gate;
                let mut released = lock.lock().unwrap();
                while !*released {
                    released = condvar.wait(released).unwrap();
                }
                Ok(result_with_text(request, "旧结果"))
            } else {
                Ok(result_with_text(request, "新结果"))
            }
        })),
        ..Default::default()
    });
    harness.run();

    drop_file(&mut harness, &test_png());
    let wait_start = Instant::now();
    loop {
        harness.step();
        if started.load(Ordering::SeqCst) {
            break;
        }
        assert!(
            wait_start.elapsed() < Duration::from_secs(5),
            "first OCR request never started"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    harness.step();
    assert_eq!(harness.state().pending, Some(Generation(1)));
    harness.get_by_label_contains("正在识别… PP-OCRv6 均衡 small · 本地 CPU · 自动线程");

    drop_file(&mut harness, &test_png());
    harness.step();
    assert_eq!(harness.state().generation, 2);
    assert_eq!(harness.state().pending, Some(Generation(2)));

    *gate.0.lock().unwrap() = true;
    gate.1.notify_all();
    let drain_start = Instant::now();
    loop {
        harness.step();
        assert_ne!(
            harness.state().text,
            "旧结果",
            "stale result must never be shown"
        );
        if harness.state().pending.is_none() {
            break;
        }
        assert!(
            drain_start.elapsed() < Duration::from_secs(10),
            "latest OCR result never arrived"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(harness.state().text, "新结果");
    assert_eq!(harness.state().issue(), None);
    harness.run();
    harness.get_by_label("截图不可用 PP-OCRv6 均衡 small · 本地 CPU · 自动线程");
}

#[test]
fn stale_results_and_errors_preserve_edits() {
    let mut app = Desktop {
        pending: Some(Generation(2)),
        text: "已编辑".into(),
        ..Default::default()
    };
    app.receive(result(1, "过期"));
    app.receive(failure(1));
    assert_eq!(app.pending, Some(Generation(2)));
    assert_eq!(app.issue(), None);
    assert_eq!(app.text, "已编辑");
    app.receive(failure(2));
    assert_eq!(app.text, "已编辑");
    assert_eq!(app.issue().as_deref(), Some("识别失败"));
    assert_eq!(app.pending, None);

    app.pending = Some(Generation(3));
    app.receive(result(3, ""));
    assert_eq!(app.text, "已编辑");
    assert_eq!(app.issue().as_deref(), Some("未识别到文字"));
    assert_eq!(app.pending, None);
}

#[test]
fn history_success_preserves_metrics_time_and_copy_does_not_load() {
    let mut app = Desktop::default();
    app.record_history(Arc::from("旧记录"), OcrMetrics::default());
    app.pending = Some(Generation(7));
    let mut completion = result(7, "天若\n文字");
    let metrics = OcrMetrics {
        chars: 5,
        lines: 2,
        blocks: 1,
        total_ms: 720,
        detect_ms: 120,
        recognize_ms: 600,
        confidence: Some(1.0),
    };
    completion.result.as_mut().unwrap().metrics = metrics;
    let before = Instant::now();
    app.receive(completion);
    let entry = app.history.back().unwrap();
    assert_eq!(entry.text.as_ref(), "天若\n文字");
    assert_eq!(entry.metrics, metrics);
    assert!(entry.at >= before && entry.at <= Instant::now());
    assert!((1..=12).contains(&entry.local.month));
    assert!((1..=31).contains(&entry.local.day));
    let mut h = harness_for(app);
    h.set_size(egui::vec2(720.0, 520.0));
    h.run();
    h.get_by_label("历史").click();
    h.run();
    let drawer = h.get_by_label("历史抽屉");
    drawer.get_by_label("识别历史");
    drawer.get_by_label("天若 文字");
    drawer.get_by_label("刚刚 · 5 字 · 0.72 s");
    drawer.get_by_label("旧记录").hover();
    h.run();
    assert_eq!(click_and_collect_copy(&mut h, "复制"), ["旧记录"]);
    h.get_by_label("已复制 3 个字符");
    assert_eq!(h.state().text, "天若\n文字");
    assert_eq!(history_texts(h.state()), ["旧记录", "天若\n文字"]);
    assert_eq!(h.get_all_by_label("识别历史").count(), 1);
    assert_eq!(
        h.get_by_label("历史抽屉").accesskit_node().role(),
        egui::accesskit::Role::Group
    );
}

#[test]
fn history_load_clears_pending_search_and_ignores_late_completion() {
    let mut app = Desktop {
        text: "正在编辑".into(),
        history: history_entries(&["要载入的文字", "新记录"]),
        show_history: true,
        pending: Some(Generation(8)),
        recognizing: true,
        progress_percent: Some(50.0),
        last_completion: Some(CompletionView::from_completion(failure(7).result.as_ref())),
        retry_image: Some(ImageInput::from_rgb8(1, 1, vec![0; 3]).unwrap()),
        retry_path: Some(PathBuf::from("unused-history-retry.png")),
        ..Default::default()
    };
    app.search.open = true;
    let mut h = harness_for(app);
    h.set_size(egui::vec2(720.0, 520.0));
    h.run();
    h.get_by_label("查找").click();
    h.get_by_label("查找").type_text("正在");
    h.run();
    h.get_by_label("共 1 处");
    h.get_by_label("要载入的文字").hover();
    h.run();
    h.get_by_label("载入编辑").click();
    h.run();
    let pending_after_load = h.state().pending;
    assert_eq!(h.state().text, "要载入的文字");
    assert!(h.state().editor_open);
    assert!(!h.state().search.open);
    assert!(h.state().show_history);
    assert!(!h.state().recognizing);
    assert_eq!(h.state().progress_percent, None);
    assert!(h.state().retry_image.is_none());
    assert!(h.state().retry_path.is_none());
    h.get_by_label("已载入编辑");
    h.state_mut().receive(result(8, "迟到结果"));
    h.state_mut().receive(failure(8));
    h.state_mut()
        .receive_progress(Generation(8), OcrEvent::Recognizing { index: 1, total: 1 });
    assert_eq!(h.state().text, "要载入的文字");
    assert_eq!(pending_after_load, None);
    assert!(h.state().last_completion.is_none());
    assert_eq!(h.state().progress_percent, None);
    assert!(matches!(h.state().phase, EnginePhase::Failed(_)));
    assert_eq!(history_texts(h.state()), ["要载入的文字", "新记录"]);
    h.state_mut().search.open = true;
    h.run();
    assert_eq!(h.get_by_label("查找").value().as_deref(), Some(""));
    assert!(h.get_by_label("查找下一处").accesskit_node().is_disabled());
    assert!(h.query_by_label("1 / 1").is_none());
}

#[test]
fn history_clear_requires_confirmation_and_adjust_limit_opens_settings() {
    let mut h = harness_for(Desktop {
        text: "当前编辑".into(),
        history: history_entries(&["旧记录"]),
        show_history: true,
        ..Default::default()
    });
    h.set_size(egui::vec2(720.0, 520.0));
    h.run();
    h.get_by_label("清空历史").click();
    h.run();
    assert_eq!(h.state().history.len(), 1);
    h.get_by_label("清空全部 1 条记录？");
    h.get_by_label("取消").click();
    h.run();
    assert_eq!(h.state().history.len(), 1);
    h.get_by_label("清空历史").click();
    h.run();
    h.get_by_label("清空").click();
    h.run();
    assert!(h.state().history.is_empty());
    assert_eq!(h.state().text, "当前编辑");
    h.get_by_label("已清空历史");
    h.get_by_label("还没有识别记录");
    h.get_by_label("调整条数").click();
    h.run();
    assert_eq!(h.state().layer, state::Layer::Settings);
    assert!(!h.state().show_history);
    h.get_by_label("数据");
    assert!(h.query_by_label("历史抽屉").is_none());
}

#[test]
fn history_limit_three_keeps_only_newest_drawer_entries() {
    let mut app = Desktop {
        show_history: true,
        ..Default::default()
    };
    app.settings.history_limit = 3;
    for id in 1..=5 {
        app.pending = Some(Generation(id));
        app.receive(result(id, &format!("历史第{id}条")));
    }
    assert_eq!(history_texts(&app), ["历史第3条", "历史第4条", "历史第5条"]);
    let mut h = harness_for(app);
    h.set_size(egui::vec2(720.0, 520.0));
    h.run();
    let drawer = h.get_by_label("历史抽屉");
    let newest = drawer.get_by_label("历史第5条").rect();
    let middle = drawer.get_by_label("历史第4条").rect();
    let oldest = drawer.get_by_label("历史第3条").rect();
    assert!(newest.top() < middle.top() && middle.top() < oldest.top());
    assert!(drawer.query_by_label("历史第1条").is_none());
    assert!(drawer.query_by_label("历史第2条").is_none());
}

#[test]
fn history_drawer_has_wide_columns_and_narrow_overlay_without_editor_shrink() {
    for (width, height) in [(720.0, 520.0), (600.0, 480.0), (420.0, 360.0)] {
        let mut h = harness_for(Desktop {
            text: "编辑区".into(),
            history: history_entries(&["历史记录"]),
            ..Default::default()
        });
        h.set_size(egui::vec2(width, height));
        h.run();
        let editor_before = h.get_by_label("编辑工作区").rect();
        h.get_by_label("历史").click();
        h.run();
        let drawer = h.get_by_label("历史抽屉").rect();
        let editor_after = h.get_by_label("编辑工作区").rect();
        assert_eq!(drawer.width(), theme::DRAWER_WIDTH, "{width}: {drawer:?}");
        assert!(
            drawer.right() <= width && drawer.bottom() <= height,
            "{width}: {drawer:?}"
        );
        assert!(editor_after.width() >= 340.0);
        if width >= 720.0 {
            assert!(editor_after.right() <= drawer.left() + theme::SPACE_4);
            let text = h
                .get_by_role(egui::accesskit::Role::MultilineTextInput)
                .rect();
            assert!(
                text.width() >= 340.0,
                "实际文字区必须保留最小宽度：{text:?}"
            );
        } else {
            assert_eq!(editor_after, editor_before);
            assert!(editor_after.intersects(drawer));
            h.get_by_label("复制全部");
        }
        h.key_press(egui::Key::Escape);
        h.run();
        assert!(!h.state().show_history);
        assert!(h.query_by_label("历史抽屉").is_none());
        h.get_by_label("历史").click();
        h.run();
        if width >= 560.0 {
            h.get_by_label("历史").click();
        } else {
            let viewport_top = theme::SPACE_2;
            assert_eq!(h.get_by_label("历史抽屉").rect().top(), viewport_top);
            assert_eq!(
                h.get_by_label("历史抽屉").rect().height(),
                height - theme::SPACE_4
            );
            let close = h.get_by_label("关闭历史");
            assert_eq!(close.accesskit_node().role(), egui::accesskit::Role::Button);
            assert!(close.rect().left() >= theme::SPACE_8);
            assert!(close.rect().right() <= h.get_by_label("历史抽屉").rect().left());
            close.click();
        }
        h.run();
        assert!(!h.state().show_history);
    }
}

#[test]
fn history_overlay_closes_on_outside_click_and_layers_are_mutually_exclusive() {
    let mut h = harness_for(Desktop {
        text: "编辑区".into(),
        show_history: true,
        ..Default::default()
    });
    h.set_size(egui::vec2(420.0, 360.0));
    h.run();
    for y in [300.0, theme::SPACE_4] {
        h.state_mut().show_history = true;
        h.run();
        let pos = egui::pos2(theme::SPACE_5, y);
        h.drag_at(pos);
        h.drop_at(pos);
        h.run();
        assert!(!h.state().show_history, "整窗左侧外部点击应关闭：{pos:?}");
    }
    for layer in [state::Layer::Settings, state::Layer::Import] {
        h.state_mut().toggle_history();
        match layer {
            state::Layer::Settings => h.state_mut().open_settings(),
            state::Layer::Import => h.state_mut().open_import(),
            state::Layer::None => unreachable!(),
        }
        h.run();
        assert!(!h.state().show_history);
        assert_eq!(h.state().layer, layer);
        h.state_mut().toggle_history();
        h.run();
        assert!(h.state().show_history);
        assert_eq!(h.state().layer, state::Layer::None);
        assert!(h.query_by_label("保存设置").is_none());
        assert!(h.query_by_label("应用到当前会话").is_none());
        h.get_by_label("历史抽屉");
    }
}

#[test]
fn history_load_closes_overlay_on_non_wide_breakpoints() {
    for width in [600.0, 420.0] {
        let mut h = harness_for(Desktop {
            text: "旧文本".into(),
            history: history_entries(&["载入后可见"]),
            show_history: true,
            ..Default::default()
        });
        h.set_size(egui::vec2(width, 520.0));
        h.run();
        h.get_by_label("载入后可见").hover();
        h.run();
        h.get_by_label("载入编辑").click();
        h.run();
        assert_eq!(h.state().text, "载入后可见");
        assert!(
            !h.state().show_history,
            "{width}: 覆盖抽屉载入后应自动关闭，避免挡住编辑结果"
        );
        h.get_by_label("已载入编辑");
        h.get_by_label("编辑工作区");
        assert!(
            h.get_by_role(egui::accesskit::Role::MultilineTextInput)
                .is_focused(),
            "{width}: 载入后关闭抽屉应把焦点交还编辑器"
        );
    }
}

#[test]
fn history_keeps_twenty_successful_snapshots_and_ignores_invalid_results() {
    let mut app = Desktop::default();
    app.settings.auto_copy = false;
    for id in 1..=21 {
        app.pending = Some(Generation(id));
        assert_eq!(app.receive(result(id, &id.to_string())), None);
    }
    app.text = "正在编辑".into();
    app.settings.auto_copy = true;
    app.pending = Some(Generation(22));
    assert_eq!(app.receive(result(21, "过期")), None);
    assert_eq!(app.receive(result(22, "  \n ")), None);
    assert_eq!(app.receive(result(22, "迟到")), None);
    app.pending = Some(Generation(23));
    assert_eq!(app.receive(failure(23)), None);
    assert_eq!(app.text, "正在编辑");
    assert_eq!(app.history.len(), 20);
    assert_eq!(app.history.front().unwrap().text.as_ref(), "2");
    assert_eq!(app.history.back().unwrap().text.as_ref(), "21");
}

#[test]
fn lowering_history_limit_keeps_newest_entries_before_next_result() {
    let mut app = Desktop {
        history: history_entries(&["一", "二", "三", "四"]),
        layer: state::Layer::Settings,
        ..Default::default()
    };
    app.settings.history_limit = 2;
    let mut harness = harness_for(app);
    harness.run();
    assert_eq!(history_texts(harness.state()), ["三", "四"]);
}

#[test]
fn settings_and_import_paths_are_named_and_actions_scroll_into_view() {
    for legacy in [false, true] {
        let mut app = Desktop {
            settings_status: Some("已保存设置".into()),
            ..Default::default()
        };
        if legacy {
            app.open_import();
        } else {
            app.open_settings();
        }
        app.legacy_preview.config = Some(legacy_config::LegacyConfig {
            det_limit_side_len: Some(0),
            det_box_score_threshold: Some(0.65),
            det_binary_threshold: Some(0.3),
            det_unclip_ratio: Some(1.5),
        });
        let mut harness = harness_for(app);
        harness.set_size(egui::vec2(340., 200.));
        harness.run();
        let path = if legacy {
            harness.get_by_role(egui::accesskit::Role::TextInput)
        } else {
            harness
                .get_all_by_label("模型目录")
                .find(|node| node.accesskit_node().role() == egui::accesskit::Role::TextInput)
                .unwrap()
        };
        let name = path.accesskit_node().label().unwrap();
        let action = if legacy {
            assert!(name.contains("my.Config"));
            harness.get_by_label("检测边长：旧版 0，已调整为上限 4000");
            "应用到当前会话"
        } else {
            assert!(name.contains("模型目录"));
            path.set_text_value_accesskit("new_folder");
            harness.run();
            assert!(harness.state().settings_status.is_none());
            "保存设置"
        };
        harness.get_by_label(action).scroll_to_me();
        harness.run();
        assert!(
            harness.get_by_label(action).rect().bottom() <= 200.,
            "legacy={legacy}, 按钮矩形：{:?}",
            harness.get_by_label(action).rect()
        );
    }
}

#[test]
fn settings_and_legacy_windows_show_only_their_own_status() {
    for settings_open in [true, false] {
        let mut app = Desktop {
            settings_status: Some("已保存设置".into()),
            ..Default::default()
        };
        app.legacy_preview.status = Some("正在读取旧版配置…");
        if settings_open {
            app.open_settings();
        } else {
            app.open_import();
        }
        let harness = harness_for(app);
        assert_eq!(
            harness.query_by_label("已保存设置").is_some(),
            settings_open
        );
        assert_eq!(
            harness.query_by_label("正在读取旧版配置…").is_some(),
            !settings_open
        );
    }
}

#[test]
fn settings_modal_opens_with_groups_and_restart_markers() {
    let mut harness = harness_for(Desktop::default());
    harness.get_by_label("设置").click();
    harness.run();
    assert_eq!(harness.state().layer, state::Layer::Settings);
    for label in ["识别引擎", "输出", "翻译", "数据", "高级"] {
        assert!(harness.get_all_by_label(label).count() >= 1, "{label}");
    }
    assert_eq!(harness.get_all_by_label("需重启").count(), 3);
    assert!(harness.get_all_by_label("模型目录").count() >= 2);
    harness.get_by_label("翻译 AppID");
    harness.get_by_label("速度与准确率均衡，推荐日常使用。");
    harness.get_by_label("模型档位 轻量 tiny").click();
    harness.run();
    harness.get_by_label("体积更小，适合快速识别。");
    harness.get_by_label("有未保存的修改");
}

#[test]
fn settings_cancel_discards_draft_and_save_persists() {
    let file = ModalFile::new("save");
    let mut app = Desktop {
        settings_save_path: Some(file.0.clone()),
        history: history_entries(&["一", "二", "三", "四"]),
        ..Default::default()
    };
    app.open_settings();
    let mut harness = harness_for(app);
    harness.get_by_label("模型档位 轻量 tiny").click();
    harness.get_by_label("识别成功后自动复制").click();
    harness.run();
    harness.state_mut().settings_draft.history_limit = 1;
    // 脏状态下第一次“取消”只进入确认条，不直接丢草稿。
    harness.get_by_label("取消").click();
    harness.run();
    assert_eq!(harness.state().layer, state::Layer::Settings);
    harness.get_by_label("放弃未保存的修改？");
    assert!(
        harness.get_by_label("继续编辑").is_focused(),
        "确认条出现时焦点应落在安全的“继续编辑”"
    );
    harness.get_by_label("继续编辑").click();
    harness.run();
    assert_eq!(harness.state().layer, state::Layer::Settings);
    assert_eq!(harness.state().settings_draft.history_limit, 1);
    harness.get_by_label("取消").click();
    harness.run();
    harness.get_by_label("放弃修改").click();
    harness.run();
    assert_eq!(harness.state().layer, state::Layer::None);
    assert!(!file.0.exists());
    assert_eq!(harness.state().settings.model, ModelSize::Small);
    assert!(harness.state().settings.auto_copy);
    assert_eq!(harness.state().history.len(), 4);
    harness.state_mut().open_settings();
    harness.run();
    assert_eq!(harness.state().settings_draft, harness.state().settings);
    assert!(
        !harness.get_by_label("取消").is_focused(),
        "放弃后重新打开设置不得残留确认条焦点"
    );
    harness.get_by_label("模型档位 轻量 tiny").click();
    harness.run();
    harness.state_mut().settings_draft.history_limit = 2;
    harness.get_by_label("保存设置").click();
    harness.run();
    harness.get_by_label("已保存，重启后生效");
    assert_eq!(harness.state().settings.model, ModelSize::Tiny);
    assert_eq!(history_texts(harness.state()), ["三", "四"]);
    assert!(
        matches!(harness.state().phase, EnginePhase::Failed(_)),
        "保存不自动加载模型"
    );
    assert!(
        std::fs::read_to_string(&file.0)
            .unwrap()
            .contains("model=tiny")
    );
    assert!(
        !harness
            .state()
            .settings_draft
            .dirty(&harness.state().settings)
    );
}

#[test]
fn secret_only_change_marks_settings_dirty_and_requires_explicit_discard() {
    let file = ModalFile::new("secret-dirty");
    let mut app = Desktop {
        settings_save_path: Some(file.0.clone()),
        ..Default::default()
    };
    app.open_settings();
    let mut harness = harness_for(app);
    harness.run();
    assert!(
        harness
            .get_by_label("保存设置")
            .accesskit_node()
            .is_disabled()
    );
    harness.get_by_label("密钥").scroll_to_me();
    harness.run();
    harness
        .get_all_by_label("翻译密钥")
        .find(|node| {
            matches!(
                node.accesskit_node().role(),
                egui::accesskit::Role::TextInput | egui::accesskit::Role::PasswordInput
            )
        })
        .unwrap()
        .set_text_value_accesskit("s3cret");
    harness.run();
    harness.get_by_label("有未保存的修改");
    assert!(
        !harness
            .get_by_label("保存设置")
            .accesskit_node()
            .is_disabled()
    );
    harness.get_by_label("取消").click();
    harness.run();
    harness.get_by_label("放弃未保存的修改？");
    assert_eq!(harness.state().layer, state::Layer::Settings);
    harness.get_by_label("继续编辑").click();
    harness.run();
    assert_eq!(harness.state().settings_secret.input, "s3cret");
    harness.get_by_label("取消").click();
    harness.run();
    harness.get_by_label("放弃修改").click();
    harness.run();
    assert_eq!(harness.state().layer, state::Layer::None);
    assert!(!file.0.exists());
    assert!(harness.state().settings_secret.input.is_empty());
}

#[test]
fn settings_discard_confirmation_fits_minimum_window() {
    let mut app = Desktop::default();
    app.open_settings();
    app.settings_draft.auto_copy = !app.settings.auto_copy;
    let mut harness = harness_for(app);
    let size = egui::vec2(420.0, 360.0);
    harness.set_size(size);
    harness.run();
    harness.get_by_label("取消").click();
    harness.run();
    let viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
    for label in ["放弃未保存的修改？", "继续编辑", "放弃修改"] {
        let rect = harness.get_by_label(label).rect();
        assert!(
            viewport.contains_rect(rect),
            "{label} 超出最小窗口：{rect:?}"
        );
    }
    assert!(harness.get_by_label("继续编辑").is_focused());
    harness.get_by_label("继续编辑").click();
    harness.run();
    assert_eq!(harness.state().layer, state::Layer::Settings);
    assert_eq!(
        harness.state().settings_draft.auto_copy,
        !harness.state().settings.auto_copy
    );
    harness.get_by_label("有未保存的修改");
    // 确认条显示期间继续编辑任意字段，确认条应收起并回到未保存状态；
    // 草稿保留，且焦点留在刚编辑的控件上，不能被“取消”抢走。
    harness.get_by_label("取消").click();
    harness.run();
    harness.get_by_label("放弃未保存的修改？");
    harness.get_by_label("模型档位 轻量 tiny").click();
    harness.run();
    assert!(harness.query_by_label("放弃未保存的修改？").is_none());
    assert_eq!(harness.state().settings_draft.model, ModelSize::Tiny);
    assert!(
        !harness.get_by_label("取消").is_focused(),
        "继续编辑收起确认条后不得把焦点抢到“取消”"
    );
    harness.get_by_label("有未保存的修改");
}

#[test]
fn cpu_thread_change_uses_restart_save_message() {
    let file = ModalFile::new("cpu-save");
    let mut app = Desktop {
        settings_save_path: Some(file.0.clone()),
        ..Default::default()
    };
    app.open_settings();
    let mut harness = harness_for(app);
    harness.run();
    harness.state_mut().settings_draft.cpu_threads = 3;
    harness.run();
    harness.get_by_label("保存设置").click();
    harness.run();
    harness.get_by_label("已保存，重启后生效");
    assert_eq!(harness.state().settings.cpu_threads, 3);
    assert_eq!(harness.state().layer, state::Layer::Settings);
    // 保存后立即回到干净状态，保存按钮再次禁用。
    assert!(
        harness
            .get_by_label("保存设置")
            .accesskit_node()
            .is_disabled()
    );
}

#[test]
fn directory_change_uses_restart_save_message() {
    let file = ModalFile::new("directory-save");
    let mut app = Desktop {
        settings_save_path: Some(file.0.clone()),
        ..Default::default()
    };
    app.open_settings();
    let mut harness = harness_for(app);
    harness.run();
    harness.state_mut().settings_draft.directory = "C:\\models".into();
    harness.run();
    harness.get_by_label("保存设置").click();
    harness.run();
    harness.get_by_label("已保存，重启后生效");
    assert_eq!(harness.state().settings.directory, "C:\\models");
    assert_eq!(harness.state().layer, state::Layer::Settings);
}

#[test]
fn import_from_settings_preserves_dirty_draft_and_returns_to_settings() {
    let mut app = Desktop::default();
    app.open_settings();
    app.settings_draft.auto_copy = !app.settings.auto_copy;
    let mut harness = harness_for(app);
    harness.run();
    harness
        .get_by_label("从旧版天若 OCR 导入检测参数…")
        .scroll_to_me();
    harness.run();
    harness.get_by_label("从旧版天若 OCR 导入检测参数…").click();
    harness.run();
    assert_eq!(harness.state().layer, state::Layer::Import);
    assert_eq!(
        harness.state().settings_draft.auto_copy,
        !harness.state().settings.auto_copy
    );
    harness.get_by_label("关闭").click();
    harness.run();
    assert_eq!(harness.state().layer, state::Layer::Settings);
    assert_eq!(
        harness.state().settings_draft.auto_copy,
        !harness.state().settings.auto_copy
    );
    harness.get_by_label("有未保存的修改");
    harness.get_by_label("从旧版天若 OCR 导入检测参数…");
    harness.get_by_label("取消").click();
    harness.run();
    harness.get_by_label("放弃未保存的修改？");
}

#[test]
fn import_from_settings_applies_and_returns_to_settings_with_draft() {
    let xml = ModalFile::new("legacy-sub");
    std::fs::write(
        &xml.0,
        "<configuration><OCR2><add key='maxSideLen' value='0'/></OCR2></configuration>",
    )
    .unwrap();
    let mut app = Desktop::from_engine(false, Ok(stub_engine(|_| unreachable!())));
    app.open_settings();
    app.settings_draft.auto_copy = !app.settings.auto_copy;
    let mut harness = harness_for(app);
    harness.run();
    harness
        .get_by_label("从旧版天若 OCR 导入检测参数…")
        .scroll_to_me();
    harness.run();
    harness.get_by_label("从旧版天若 OCR 导入检测参数…").click();
    harness.run();
    assert_eq!(harness.state().layer, state::Layer::Import);
    harness.state_mut().legacy_path = xml.0.to_string_lossy().into_owned();
    harness.run();
    harness.get_by_label("读取并预览").click();
    pump_until(&mut harness, Duration::from_secs(5), |app| {
        app.legacy_preview.config.is_some()
    });
    harness.run();
    harness.get_by_label("已解析 1 项检测参数");
    harness.get_by_label("应用到当前会话").click();
    harness.run();
    // 应用成功只影响当前引擎参数，并返回设置；草稿与引擎参数各自保留。
    assert_eq!(harness.state().layer, state::Layer::Settings);
    assert_eq!(
        harness.state().settings_draft.auto_copy,
        !harness.state().settings.auto_copy
    );
    harness.get_by_label("有未保存的修改");
    let engine = harness.state().engine.as_ref().expect("引擎应保持就绪");
    assert_eq!(engine.options.det_limit_side_len, 4000);
    harness.get_by_label("旧版参数已应用到当前会话");
}

#[test]
fn settings_reset_is_draft_only_and_invalid_save_keeps_file_and_layer() {
    let file = ModalFile::new("invalid");
    let mut app = Desktop {
        settings_save_path: Some(file.0.clone()),
        ..Default::default()
    };
    app.settings.auto_copy = false;
    app.settings.save(&file.0).unwrap();
    let before = std::fs::read(&file.0).unwrap();
    app.open_settings();
    let mut harness = harness_for(app);
    harness.get_by_label("恢复默认").click();
    harness.run();
    assert!(harness.state().settings_draft.auto_copy);
    assert!(!harness.state().settings.auto_copy);
    assert_eq!(std::fs::read(&file.0).unwrap(), before);
    harness.state_mut().settings_draft.directory = "bad\nmodel".into();
    harness.get_by_label("保存设置").click();
    harness.run();
    harness.get_by_label("模型目录不能包含换行");
    assert_eq!(harness.state().layer, state::Layer::Settings);
    assert_eq!(std::fs::read(&file.0).unwrap(), before);
    harness.state_mut().settings_draft.history_limit = 0;
    harness.state_mut().save_settings();
    assert!(
        harness
            .state()
            .settings_errors
            .iter()
            .any(|error| error.field == "history_limit")
    );
}

#[test]
fn settings_and_import_are_mutually_exclusive_and_backdrop_does_not_close() {
    let mut app = Desktop::default();
    app.open_settings();
    let mut harness = harness_for(app);
    harness.event(egui::Event::PointerMoved(egui::pos2(2., 2.)));
    harness.event(egui::Event::PointerButton {
        pos: egui::pos2(2., 2.),
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: Default::default(),
    });
    harness.event(egui::Event::PointerButton {
        pos: egui::pos2(2., 2.),
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Default::default(),
    });
    harness.run();
    assert_eq!(harness.state().layer, state::Layer::Settings);
    harness
        .get_by_label("从旧版天若 OCR 导入检测参数…")
        .scroll_to_me();
    harness.run();
    harness.get_by_label("从旧版天若 OCR 导入检测参数…").click();
    harness.run();
    assert_eq!(harness.state().layer, state::Layer::Import);
    assert!(harness.query_by_label("识别引擎").is_none());
    harness.get_by_label("导入旧版 OCR2 参数");
    harness.key_press(egui::Key::Escape);
    harness.run();
    // 从设置进入的导入关闭后回到设置，而不是直接回主界面。
    assert_eq!(harness.state().layer, state::Layer::Settings);
    assert!(harness.query_by_label("导入旧版 OCR2 参数").is_none());
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert_eq!(harness.state().layer, state::Layer::None);
    harness.state_mut().open_import();
    harness.run();
    harness.state_mut().open_settings();
    harness.run();
    assert_eq!(harness.state().layer, state::Layer::Settings);
    assert!(harness.query_by_label("导入旧版 OCR2 参数").is_none());
    harness.get_by_label("关闭").click();
    harness.run();
    assert_eq!(harness.state().layer, state::Layer::None);
}

#[test]
fn legacy_import_preview_shows_diff_card_and_applies() {
    let file = ModalFile::new("legacy");
    let xml = r#"<configuration><OCR2><add key='maxSideLen' value='0'/><add key='boxScoreThresh' value='0.65'/><add key='boxThresh' value='0.3'/><add key='unClipRatio' value='1.5'/></OCR2></configuration>"#;
    std::fs::write(&file.0, xml).unwrap();
    let mut app = Desktop::from_engine(false, Ok(stub_engine(|_| unreachable!())));
    app.open_import();
    app.legacy_path = file.0.to_string_lossy().into_owned();
    let mut harness = harness_for(app);
    assert!(
        harness
            .get_by_label("应用到当前会话")
            .accesskit_node()
            .is_disabled()
    );
    harness.get_by_label("读取并预览").click();
    for _ in 0..200 {
        harness.run();
        if harness.state().legacy_preview.config.is_some() {
            break;
        }
        thread::yield_now();
    }
    harness.get_by_label("已解析 4 项检测参数");
    harness.get_by_label("检测边长：旧版 0，已调整为上限 4000");
    for key in ["maxSideLen", "boxScoreThresh", "boxThresh", "unClipRatio"] {
        harness.get_by_label(key);
    }
    harness.get_by_label("应用到当前会话").click();
    harness.run();
    assert_eq!(harness.state().layer, state::Layer::None);
    let Some(engine) = &harness.state().engine else {
        panic!("引擎应就绪");
    };
    assert_eq!(engine.options.det_limit_side_len, 4000);
    assert_eq!(engine.options.det_box_score_threshold, 0.65);
    assert_eq!(std::fs::read_to_string(&file.0).unwrap(), xml);
    assert_eq!(harness.state().settings, settings::Settings::default());
    harness.get_by_label("旧版参数已应用到当前会话");
}

#[test]
fn legacy_import_error_is_specific_and_application_remains_disabled() {
    let missing = ModalFile::new("missing");
    let mut app = Desktop::default();
    app.open_import();
    app.legacy_path = missing.0.to_string_lossy().into_owned();
    let mut harness = harness_for(app);
    harness.get_by_label("读取并预览").click();
    for _ in 0..200 {
        harness.run();
        if harness.state().legacy_preview.error.is_some() {
            break;
        }
        thread::yield_now();
    }
    let error = harness
        .state()
        .legacy_preview
        .error
        .as_deref()
        .unwrap()
        .to_string();
    assert!(error.contains("配置") || error.contains("文件"));
    harness.get_by_label(&error);
    assert!(
        harness
            .get_by_label("应用到当前会话")
            .accesskit_node()
            .is_disabled()
    );
    harness.get_by_label("应用到当前会话").click();
    harness.run();
    assert_eq!(harness.state().layer, state::Layer::Import);
    assert!(harness.state().legacy_preview.config.is_none());
}

#[test]
fn settings_modal_respects_window_breakpoint_and_narrow_footer_bounds() {
    for (size, compact) in [
        (egui::vec2(720., 520.), false),
        (egui::vec2(420., 360.), true),
    ] {
        let mut app = Desktop::default();
        app.open_settings();
        let mut harness = harness_for(app);
        harness.set_size(size);
        harness.run();
        harness.run();
        let outer = harness
            .ctx
            .memory(|memory| memory.area_rect(egui::Id::unique("settings_modal")))
            .unwrap();
        let expected_width = theme::MODAL_WIDTH.min(size.x - theme::SPACE_6);
        assert!(
            (outer.width() - expected_width).abs() <= 0.5,
            "外框宽度：{outer:?}"
        );
        assert!(outer.left() >= theme::SPACE_3 && outer.right() <= size.x - theme::SPACE_3);
        assert!(
            outer.top() >= 0.0 && outer.bottom() <= size.y,
            "模态不应超出视口：outer={outer:?}, size={size:?}"
        );
        let input = harness
            .get_all_by_label("模型目录")
            .find(|node| node.accesskit_node().role() == egui::accesskit::Role::TextInput)
            .unwrap()
            .rect();
        let label = harness
            .get_all_by_label("模型目录")
            .find(|node| node.accesskit_node().role() == egui::accesskit::Role::Label)
            .unwrap()
            .rect();
        if compact {
            assert!(label.bottom() <= input.top());
        } else {
            assert!(input.left() >= label.left() + 108.);
        }
        for text in ["保存设置", "取消", "恢复默认"] {
            let rect = harness.get_by_label(text).rect();
            assert!(
                rect.left() >= 0. && rect.right() <= size.x && rect.bottom() <= size.y,
                "{text}: {rect:?}"
            );
        }
        let close = harness.get_by_label("关闭").rect();
        let save = harness.get_by_label("保存设置").rect();
        harness
            .get_by_label("从旧版天若 OCR 导入检测参数…")
            .scroll_to_me();
        harness.run();
        assert_eq!(harness.get_by_label("关闭").rect(), close);
        assert_eq!(harness.get_by_label("保存设置").rect(), save);
        harness.state_mut().open_import();
        harness.run();
        let legacy_outer = harness
            .ctx
            .memory(|memory| memory.area_rect(egui::Id::unique("legacy_modal")))
            .unwrap();
        assert!(
            (legacy_outer.width() - expected_width).abs() <= 0.5,
            "导入外框：{legacy_outer:?}"
        );
        assert!(
            legacy_outer.left() >= theme::SPACE_3
                && legacy_outer.right() <= size.x - theme::SPACE_3
        );
        let apply = harness.get_by_label("应用到当前会话").rect();
        let close = harness.get_by_label("关闭").rect();
        harness.state_mut().legacy_preview.config = Some(legacy_config::LegacyConfig {
            det_limit_side_len: Some(0),
            ..Default::default()
        });
        harness.run();
        harness
            .get_by_label("检测边长：旧版 0，已调整为上限 4000")
            .scroll_to_me();
        harness.run();
        assert_eq!(harness.get_by_label("关闭").rect(), close);
        assert_eq!(harness.get_by_label("应用到当前会话").rect(), apply);
        assert!(apply.left() >= 0. && apply.right() <= size.x && apply.bottom() <= size.y);
    }
}

#[test]
fn settings_save_feedback_stays_visible_at_scrolled_narrow_footer() {
    for fails in [false, true] {
        let file = ModalFile::new("footer-save");
        if fails {
            std::fs::write(&file.0, b"block").unwrap();
        }
        let target = if fails {
            file.0.join("settings.ini")
        } else {
            file.0.clone()
        };
        let mut app = Desktop {
            settings_save_path: Some(target.clone()),
            ..Default::default()
        };
        app.settings.auto_copy = false;
        app.open_settings();
        app.settings_draft.auto_copy = true;
        let mut harness = harness_for(app);
        let size = egui::vec2(420., 360.);
        let viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
        harness.set_size(size);
        harness.run();
        harness
            .get_by_label("从旧版天若 OCR 导入检测参数…")
            .scroll_to_me();
        harness.run();
        let save_before = harness.get_by_label("保存设置").rect();
        let advanced = harness.get_by_label("从旧版天若 OCR 导入检测参数…").rect();
        assert!(
            viewport.contains_rect(advanced),
            "正文已滚到底：{advanced:?}"
        );
        harness.get_by_label("保存设置").click();
        harness.run();
        let message = if fails {
            assert!(!target.exists());
            assert!(!harness.state().settings.auto_copy);
            let status = harness.state_mut().settings_status.as_mut().unwrap();
            assert!(status.starts_with("保存设置失败："));
            // 长错误继续留在正文，不能改变底栏的高度或按钮位置。
            status.push_str(&"详细写入错误。".repeat(200));
            harness.run();
            "保存失败，详情见正文"
        } else {
            assert!(harness.state().settings.auto_copy);
            assert!(
                std::fs::read_to_string(&target)
                    .unwrap()
                    .contains("auto_copy=true")
            );
            // 仅修改输出设置（无需重启）时不能谎称“重启后生效”。
            "已保存，立即生效"
        };
        let feedback = harness
            .query_by_label(message)
            .unwrap_or_else(|| panic!("固定底栏缺少保存回执：{message}"))
            .rect();
        assert!(
            viewport.contains_rect(feedback),
            "fails={fails}，反馈：{feedback:?}"
        );
        for label in ["保存设置", "取消", "恢复默认"] {
            let rect = harness.get_by_label(label).rect();
            assert!(
                viewport.contains_rect(rect),
                "fails={fails}，{label}：{rect:?}"
            );
            assert!(feedback.bottom() <= rect.top(), "反馈与按钮不能重叠");
        }
        assert_eq!(harness.get_by_label("保存设置").rect(), save_before);
        assert_eq!(harness.state().layer, state::Layer::Settings);
        println!(
            "fails={fails}; viewport={viewport:?}; feedback={feedback:?}; save={save_before:?}"
        );
    }
}

#[test]
fn legacy_preview_read_is_disabled_for_empty_or_whitespace_path() {
    let mut app = Desktop::default();
    app.open_import();
    let mut harness = harness_for(app);
    for path in ["", "   "] {
        harness
            .get_by_role(egui::accesskit::Role::TextInput)
            .set_text_value_accesskit(path);
        harness.run();
        assert!(
            harness
                .get_by_label("读取并预览")
                .accesskit_node()
                .is_disabled()
        );
        harness.get_by_label("读取并预览").click();
        harness.run();
        assert!(harness.state().legacy_preview.status.is_none());
        assert!(harness.state().legacy_preview.error.is_none());
    }
    harness
        .get_by_role(egui::accesskit::Role::TextInput)
        .set_text_value_accesskit("my.Config");
    harness.run();
    assert!(
        !harness
            .get_by_label("读取并预览")
            .accesskit_node()
            .is_disabled()
    );
}

#[test]
fn settings_warnings_are_retained_without_forcing_modal_and_capture_is_blocked() {
    let mut app = Desktop::default();
    app.accept_settings_report(Ok(settings::SettingsLoad {
        warnings: vec!["设置回退警告".into()],
        ..Default::default()
    }));
    assert_eq!(app.layer, state::Layer::None);
    app.open_settings();
    let harness = harness_for(app);
    harness.get_by_label("设置回退警告");
    let mut failed = Desktop::default();
    failed.accept_settings_report(Err(std::io::Error::other("设置无法读取")));
    assert_eq!(failed.layer, state::Layer::None);
    failed.open_settings();
    harness_for(failed).get_by_label("读取设置失败：设置无法读取");
    let mut app = Desktop {
        text: "保留文字".into(),
        pending: Some(Generation(7)),
        ..Default::default()
    };
    app.open_settings();
    app.start_capture(&egui::Context::default(), &eframe::Frame::_new_kittest());
    assert_eq!(app.pending, Some(Generation(7)));
    assert_eq!(app.text, "保留文字");
    assert!(matches!(app.capture, capture::Capture::Idle));
}

#[test]
fn settings_keyboard_stays_in_modal_and_directory_enter_saves() {
    let file = ModalFile::new("keyboard");
    let mut app = Desktop {
        settings_save_path: Some(file.0.clone()),
        ..Default::default()
    };
    app.open_settings();
    let mut harness = harness_for(app);
    harness.get_by_label("模型档位 轻量 tiny").click();
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert!(!file.0.exists(), "分段选项的回车不能同时保存");
    for modifiers in [egui::Modifiers::NONE, egui::Modifiers::SHIFT] {
        for _ in 0..20 {
            harness.key_press_modifiers(modifiers, egui::Key::Tab);
            harness.run();
            for label in ["复制全部", "翻译", "历史", "设置", "文字工具"] {
                let nodes: Vec<_> = harness.get_all_by_label(label).collect();
                assert!(!nodes.is_empty(), "背景操作仍应存在：{label}");
                for node in nodes {
                    assert!(!node.is_focused(), "焦点不能落到背景：{label}");
                }
            }
        }
    }
    harness
        .get_all_by_label("模型目录")
        .find(|node| node.accesskit_node().role() == egui::accesskit::Role::TextInput)
        .unwrap()
        .click();
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert!(file.0.is_file());
    harness.get_by_label("已保存，重启后生效");
}

#[test]
fn settings_escape_requires_confirmation_and_save_failure_does_not_apply() {
    let parent = ModalFile::new("blocked-parent");
    std::fs::write(&parent.0, b"block").unwrap();
    let mut app = Desktop {
        settings_save_path: Some(parent.0.join("settings.ini")),
        ..Default::default()
    };
    app.open_settings();
    let mut harness = harness_for(app);
    harness.get_by_label("模型档位 轻量 tiny").click();
    harness.run();
    harness.get_by_label("保存设置").click();
    harness.run();
    assert_eq!(harness.state().layer, state::Layer::Settings);
    assert_eq!(harness.state().settings.model, ModelSize::Small);
    assert!(
        harness
            .state()
            .settings_status
            .as_deref()
            .unwrap()
            .starts_with("保存设置失败：")
    );
    harness.key_press(egui::Key::Escape);
    harness.run();
    // 首次 Esc 只呼出“放弃未保存的修改？”确认，不直接关闭或丢草稿。
    assert_eq!(harness.state().layer, state::Layer::Settings);
    harness.get_by_label("放弃未保存的修改？");
    assert_eq!(harness.state().settings_draft.model, ModelSize::Tiny);
    // 再次 Esc 等同于“继续编辑”，确认条收起但设置仍打开。
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert_eq!(harness.state().layer, state::Layer::Settings);
    assert!(harness.query_by_label("放弃未保存的修改？").is_none());
    assert!(
        harness.get_by_label("取消").is_focused(),
        "退出确认条后焦点应回到“取消”，避免键盘焦点悬空"
    );
    harness.key_press(egui::Key::Escape);
    harness.run();
    harness.get_by_label("放弃修改").click();
    harness.run();
    assert_eq!(harness.state().layer, state::Layer::None);
    assert_eq!(harness.state().settings_draft, harness.state().settings);
}

#[test]
fn legacy_path_edit_discards_preview_before_apply_and_enter_needs_preview() {
    let mut app = Desktop::from_engine(false, Ok(stub_engine(|_| unreachable!())));
    app.open_import();
    app.legacy_path = "old.Config".into();
    app.legacy_preview.config = Some(legacy_config::LegacyConfig {
        det_limit_side_len: Some(0),
        ..Default::default()
    });
    let mut harness = harness_for(app);
    harness
        .get_by_role(egui::accesskit::Role::TextInput)
        .set_text_value_accesskit("changed.Config");
    harness.get_by_label("应用到当前会话").click();
    harness.run();
    assert_eq!(harness.state().layer, state::Layer::Import);
    assert!(harness.state().legacy_preview.config.is_none());
    let Some(engine) = &harness.state().engine else {
        panic!("引擎应就绪");
    };
    assert_eq!(engine.options, OcrOptions::default());
    assert!(
        harness
            .get_by_label("应用到当前会话")
            .accesskit_node()
            .is_disabled()
    );
    harness
        .get_by_role(egui::accesskit::Role::TextInput)
        .click();
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert_eq!(harness.state().layer, state::Layer::Import);
}

#[test]
fn modal_browse_actions_are_emitted_without_opening_native_dialogs() {
    use panels::{legacy_modal, settings_modal};
    let mut settings = Harness::builder()
        .with_theme(egui::Theme::Light)
        .allow_missing_glyphs()
        .build_ui_state(
            |ui,
             state: &mut (
                settings::Settings,
                Option<settings_modal::SettingsModalAction>,
            )| {
                theme::apply(ui.ctx());
                if let Some(action) = settings_modal::show(
                    ui.ctx(),
                    &mut state.0,
                    &settings::Settings::default(),
                    &mut panels::settings_modal::SecretDraft::default(),
                    panels::settings_modal::SettingsModalMeta::default(),
                ) {
                    state.1 = Some(action);
                }
            },
            (settings::Settings::default(), None),
        );
    settings.get_by_label("浏览…").click();
    settings.run();
    assert_eq!(
        settings.state().1,
        Some(settings_modal::SettingsModalAction::Browse)
    );
    let mut legacy = Harness::builder()
        .with_theme(egui::Theme::Light)
        .allow_missing_glyphs()
        .build_ui_state(
            |ui,
             state: &mut (
                String,
                legacy_config::Preview,
                Option<legacy_modal::LegacyModalAction>,
            )| {
                theme::apply(ui.ctx());
                if let Some(action) =
                    legacy_modal::show(ui.ctx(), &mut state.0, &state.1, OcrOptions::default())
                {
                    state.2 = Some(action);
                }
            },
            (String::new(), legacy_config::Preview::default(), None),
        );
    legacy.get_by_label("浏览…").click();
    legacy.run();
    assert_eq!(
        legacy.state().2,
        Some(legacy_modal::LegacyModalAction::Browse)
    );
}

#[test]
fn auto_copy_copies_once_per_result_when_enabled_without_modifying_editor() {
    for auto_copy in [false, true] {
        for append_newline in [false, true] {
            let mut app = Desktop {
                pending: Some(Generation(1)),
                ..Default::default()
            };
            app.settings.auto_copy = auto_copy;
            app.settings.append_newline = append_newline;
            let expected = if append_newline { "文字\n" } else { "文字" };
            assert_eq!(
                app.receive(result(1, "文字")).as_deref(),
                auto_copy.then_some(expected)
            );
            assert_eq!(app.receive(result(1, "文字")), None);
            assert_eq!(app.text, "文字");
            assert_eq!(app.history.len(), 1);
            assert_eq!(app.history[0].text.as_ref(), "文字");
        }
    }
}

#[test]
fn auto_copy_repeats_for_identical_results_and_uses_merged_editor_text() {
    let mut app = Desktop::default();
    app.settings.auto_copy = true;
    app.settings.merge_lines = true;
    app.settings.append_newline = true;
    for generation in 1..=2 {
        app.pending = Some(Generation(generation));
        assert_eq!(
            app.receive(result(generation, "天\n若")).as_deref(),
            Some("天若\n")
        );
    }
    assert_eq!(app.text, "天若");
    assert_eq!(history_texts(&app), ["天若", "天若"]);
}

#[test]
fn auto_copy_applies_to_dropped_and_picked_images_once() {
    let mut dropped = Desktop::from_engine(true, Ok(fake_engine()));
    dropped.settings.auto_copy = true;
    let mut harness = harness_for(dropped);
    harness.run();
    drop_file(&mut harness, &test_png());
    assert_eq!(pump_copy_until_text(&mut harness, "250"), ["250"]);
    assert_eq!(history_texts(harness.state()), ["250"]);

    let mut picked = Desktop::from_engine(true, Ok(fake_engine()));
    picked.settings.auto_copy = true;
    let mut harness = harness_for(picked);
    harness.run();
    harness.state_mut().on_pick_image(Ok(Some(test_png())));
    assert_eq!(pump_copy_until_text(&mut harness, "250"), ["250"]);
    assert_eq!(history_texts(harness.state()), ["250"]);
}

#[test]
fn auto_copy_failure_keeps_result_and_reports_warning_without_echoing_text() {
    for error in [
        clipboard::CopyError::Occupied,
        clipboard::CopyError::Unavailable,
    ] {
        let mut app = Desktop::from_engine(true, Ok(stub_engine(text_result("机密识别内容"))));
        app.settings.auto_copy = true;
        app.clipboard_failure = Some(error);
        let mut harness = harness_for(app);
        harness.run();
        harness.state_mut().begin_request();
        harness
            .state_mut()
            .submit_image(ImageInput::from_rgb8(1, 1, vec![7; 3]).unwrap());
        let mut copied = Vec::new();
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        loop {
            harness.step();
            copied.extend(copied_text(&harness));
            if harness.state().pending.is_none() {
                break;
            }
            assert!(std::time::Instant::now() < deadline);
            thread::yield_now();
        }
        harness.run_steps(2);
        copied.extend(copied_text(&harness));
        assert!(copied.is_empty());
        assert_eq!(harness.state().text, "机密识别内容");
        assert_eq!(history_texts(harness.state()), ["机密识别内容"]);
        assert!(
            harness
                .state()
                .toast
                .visible_at(std::time::Instant::now())
                .is_none()
        );
        let alerts = &harness.state().operation_alerts;
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].severity, state::AlertSeverity::Warning);
        assert!(alerts[0].dismissible);
        assert_eq!(
            alerts[0].body,
            format!("自动复制失败：{error}。识别结果已保留在编辑区，可点击「复制全部」手动复制。")
        );
        assert!(!alerts[0].body.contains("机密"));
        harness.state_mut().clipboard_failure = None;
        assert_eq!(
            click_and_collect_copy(&mut harness, "复制全部"),
            ["机密识别内容"]
        );
        harness.get_by_label("已复制 6 个字符");
    }
}

#[test]
fn manual_copy_failure_reports_danger_without_echoing_text_or_success_toast() {
    for error in [
        clipboard::CopyError::Occupied,
        clipboard::CopyError::Unavailable,
    ] {
        let mut app = Desktop::from_engine(true, Ok(fake_engine()));
        app.text = "私密正文".into();
        app.clipboard_failure = Some(error);
        let mut harness = harness_for(app);
        harness.run();
        assert!(click_and_collect_copy(&mut harness, "复制全部").is_empty());
        assert!(
            harness
                .state()
                .toast
                .visible_at(std::time::Instant::now())
                .is_none()
        );
        let alerts = &harness.state().operation_alerts;
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].severity, state::AlertSeverity::Danger);
        assert_eq!(alerts[0].body, format!("复制失败：{error}。"));
        assert!(!alerts[0].body.contains("私密正文"));
    }
}

#[test]
fn cancel_button_keeps_text_and_history_ignores_late_result_and_accepts_new_drop() {
    let (started, wait_started) = mpsc::channel();
    let (release, wait_release) = mpsc::channel();
    let mut app = Desktop::from_engine(
        true,
        Ok(stub_engine(move |request| {
            if request.generation == Generation(1) {
                started.send(()).unwrap();
                wait_release.recv().unwrap();
                Ok(result_with_text(request, "迟到旧结果"))
            } else {
                Ok(result_with_text(request, "新结果"))
            }
        })),
    );
    app.text = "旧文本".into();
    app.history = history_entries(&["旧历史"]);
    let mut harness = harness_for(app);
    harness.run();
    drop_file(&mut harness, &test_png());
    pump_until(&mut harness, Duration::from_secs(2), |_| {
        wait_started.try_recv().is_ok()
    });
    harness.get_by_label("取消识别").click();
    harness.run_steps(3);
    assert_eq!(harness.state().text, "旧文本");
    assert_eq!(history_texts(harness.state()), ["旧历史"]);
    assert_eq!(harness.state().pending, None);
    assert!(!harness.state().feedback_model().busy);
    assert!(harness.query_by_label("取消识别").is_none());
    assert!(
        !harness
            .state()
            .feedback_model()
            .alerts
            .iter()
            .any(|alert| alert.severity == state::AlertSeverity::Danger)
    );
    assert!(copied_text(&harness).is_empty());
    harness.state_mut().receive(result(1, "迟到成功"));
    assert_eq!(harness.state().text, "旧文本");
    drop_file(&mut harness, &test_png());
    harness.step();
    assert_eq!(harness.state().pending, Some(Generation(2)));
    release.send(()).unwrap();
    pump_until(&mut harness, Duration::from_secs(2), |app| {
        app.text == "新结果"
    });
    assert_eq!(history_texts(harness.state()), ["旧历史", "新结果"]);
}

#[test]
fn stale_completion_and_progress_leave_every_feedback_source_unchanged() {
    let mut app = Desktop::from_engine(true, Ok(fake_engine()));
    app.pending = Some(Generation(2));
    app.recognizing = true;
    app.progress_percent = Some(25.0);
    app.text = "手工编辑".into();
    app.history = history_entries(&["历史"]);
    let before = app.feedback_model();
    for completion in [
        result(1, "旧结果"),
        failure(1),
        OcrCompletion {
            generation: Generation(1),
            result: Err(OcrError::Cancelled),
        },
    ] {
        assert_eq!(app.receive(completion), None);
        assert_eq!(app.feedback_model(), before);
        assert_eq!(app.pending, Some(Generation(2)));
        assert_eq!(app.text, "手工编辑");
        assert_eq!(history_texts(&app), ["历史"]);
    }
    app.receive_progress(
        Generation(1),
        OcrEvent::Recognizing {
            index: 9,
            total: 10,
        },
    );
    assert_eq!(app.feedback_model(), before);
    app.receive_progress(Generation(2), OcrEvent::Recognizing { index: 1, total: 2 });
    assert_eq!(app.feedback_model().progress_percent, Some(50.0));
    app.receive_progress(Generation(2), OcrEvent::Recognizing { index: 1, total: 0 });
    assert_eq!(app.feedback_model().progress_percent, None);
    app.receive_progress(Generation(2), OcrEvent::Detecting);
    assert_eq!(app.feedback_model().progress_percent, None);
    app.cancel_ocr();
    app.receive_progress(Generation(2), OcrEvent::Recognizing { index: 2, total: 2 });
    assert!(!app.feedback_model().busy);
    assert_eq!(app.progress_percent, None);
}

#[test]
fn empty_failure_and_cancelled_preserve_text_and_only_success_writes_history() {
    let mut app = Desktop::from_engine(true, Ok(fake_engine()));
    app.text = "已有编辑".into();
    app.settings.auto_copy = true;
    for (generation, completion, kind, severity) in [
        (
            1,
            result(1, " \n\t"),
            OutcomeKind::Empty,
            Some(state::AlertSeverity::Warning),
        ),
        (
            2,
            failure(2),
            OutcomeKind::Failure,
            Some(state::AlertSeverity::Danger),
        ),
        (
            3,
            OcrCompletion {
                generation: Generation(3),
                result: Err(OcrError::Cancelled),
            },
            OutcomeKind::Cancelled,
            None,
        ),
    ] {
        app.pending = Some(Generation(generation));
        app.recognizing = true;
        assert_eq!(app.receive(completion), None);
        assert_eq!(app.last_completion.as_ref().unwrap().kind, kind);
        assert_eq!(
            app.feedback_model()
                .alerts
                .first()
                .map(|alert| alert.severity),
            severity
        );
        assert_eq!(app.text, "已有编辑");
        assert!(app.history.is_empty());
        assert_eq!(app.pending, None);
        assert!(app.toast.visible_at(std::time::Instant::now()).is_none());
    }
    app.pending = Some(Generation(4));
    assert_eq!(app.receive(result(4, "成功")).as_deref(), Some("成功"));
    assert_eq!(history_texts(&app), ["成功"]);
}

#[test]
fn failed_request_retries_cached_image_with_new_generation_then_releases_cache() {
    let mut app = Desktop::from_engine(
        true,
        Ok(stub_engine(|request| {
            if request.generation == Generation(1) {
                Err(OcrError::Backend("可重试失败".into()))
            } else {
                Ok(result_with_text(request, "重试成功"))
            }
        })),
    );
    app.text = "保留文本".into();
    app.begin_request();
    app.submit_image(ImageInput::from_rgb8(1, 1, vec![7; 3]).unwrap());
    await_ocr(&mut app);
    assert_eq!(app.text, "保留文本");
    let model = app.feedback_model();
    assert!(
        model.alerts[0]
            .actions
            .contains(&state::AlertAction::RetryRequest)
    );
    app.handle_feedback_action(Some(panels::feedback::FeedbackAction::RetryRequest), &model);
    assert_eq!(app.pending, Some(Generation(2)));
    await_ocr(&mut app);
    assert_eq!(app.text, "重试成功");
    assert_eq!(history_texts(&app), ["重试成功"]);
    assert!(app.retry_image.is_none());
    assert!(app.retry_path.is_none());
}

#[test]
fn reload_waits_for_old_inference_and_only_replays_latest_queued_drop() {
    let (started, wait_started) = mpsc::channel();
    let (release, wait_release) = mpsc::channel();
    let finished = Arc::new(AtomicBool::new(false));
    let old_finished = Arc::clone(&finished);
    let mut app = Desktop::from_engine(
        true,
        Ok(stub_engine(move |request| {
            started.send(()).unwrap();
            wait_release.recv().unwrap();
            old_finished.store(true, Ordering::SeqCst);
            Ok(result_with_text(request, "旧推理结果"))
        })),
    );
    app.text = "编辑保留".into();
    app.history = history_entries(&["原历史"]);
    app.begin_request();
    app.submit_image(ImageInput::from_rgb8(1, 1, vec![1; 3]).unwrap());
    wait_started.recv_timeout(Duration::from_secs(2)).unwrap();
    let called = Arc::new(AtomicBool::new(false));
    let observed = Arc::clone(&called);
    app.reload_engine(move |_| {
        assert!(finished.load(Ordering::SeqCst), "新引擎不能先于旧推理退出");
        observed.store(true, Ordering::SeqCst);
        Ok(fake_engine())
    });
    assert!(matches!(app.phase, EnginePhase::Reloading));
    app.reload_engine(|_| panic!("不得重复重载"));
    app.drop_image(Path::new("A"));
    app.drop_image(Path::new("B"));
    assert_eq!(app.queued_drop.as_deref(), Some(Path::new("B")));
    app.poll_engine(&egui::Context::default());
    assert!(!called.load(Ordering::SeqCst));
    assert_eq!(app.text, "编辑保留");
    assert_eq!(history_texts(&app), ["原历史"]);
    app.loader = Some(
        image_load::Loader::spawn(|path| {
            assert_eq!(path, Path::new("B"));
            Ok(ImageInput::from_rgb8(1, 1, vec![9; 3]).unwrap())
        })
        .unwrap(),
    );
    release.send(()).unwrap();
    await_engine(&mut app);
    assert!(called.load(Ordering::SeqCst));
    await_decode(&mut app);
    await_ocr(&mut app);
    assert_eq!(app.generation, 3);
    assert_eq!(app.text, "9");
    assert_eq!(history_texts(&app), ["原历史", "9"]);
}

#[test]
fn failed_reload_spawn_keeps_old_worker_until_a_later_background_shutdown() {
    let (started, wait_started) = mpsc::channel();
    let (release, wait_release) = mpsc::channel();
    let finished = Arc::new(AtomicBool::new(false));
    let old_finished = Arc::clone(&finished);
    let mut app = Desktop::from_engine(
        true,
        Ok(stub_engine(move |request| {
            started.send(()).unwrap();
            wait_release.recv().unwrap();
            old_finished.store(true, Ordering::SeqCst);
            Ok(result_with_text(request, "旧结果"))
        })),
    );
    app.text = "保留编辑".into();
    app.begin_request();
    app.submit_image(ImageInput::from_rgb8(1, 1, vec![1; 3]).unwrap());
    wait_started.recv_timeout(Duration::from_secs(2)).unwrap();
    app.reload_engine_with_spawn(
        |_| panic!("spawn 失败不得加载"),
        |_| Err(std::io::Error::other("测试线程启动失败")),
    );
    assert!(
        matches!(&app.phase, EnginePhase::Failed(EngineFailure::LoadFailed { detail }) if detail.contains("测试线程启动失败"))
    );
    assert!(
        app.engine.is_some(),
        "线程资源必须可恢复，不能在spawn错误时被Drop分离"
    );
    assert_eq!(app.text, "保留编辑");
    let called = Arc::new(AtomicBool::new(false));
    let observed = Arc::clone(&called);
    app.reload_engine(move |_| {
        assert!(finished.load(Ordering::SeqCst));
        observed.store(true, Ordering::SeqCst);
        Ok(fake_engine())
    });
    assert!(!called.load(Ordering::SeqCst));
    release.send(()).unwrap();
    await_engine(&mut app);
    assert!(called.load(Ordering::SeqCst));
    assert!(matches!(app.phase, EnginePhase::Ready));
}

#[test]
fn worker_stopped_uses_dedicated_event_and_rejects_other_phases() {
    let mut app = Desktop::from_engine(true, Ok(fake_engine()));
    app.text = "文本".into();
    app.pending = Some(Generation(1));
    app.recognizing = true;
    app.worker_stopped("工作线程关闭详情");
    assert!(
        matches!(&app.phase, EnginePhase::Failed(EngineFailure::WorkerStopped { detail }) if detail == "工作线程关闭详情")
    );
    let model = app.feedback_model();
    assert_eq!(model.pill.label, "识别不可用");
    assert_eq!(model.alerts[0].title.as_deref(), Some("识别线程已停止"));
    assert_eq!(model.alerts[0].actions, [state::AlertAction::RetryLoad]);
    assert_eq!(app.text, "文本");
    assert_eq!(app.pending, None);
    assert!(app.engine.is_some());
    for phase in [
        EnginePhase::Loading,
        EnginePhase::Reloading,
        app.phase.clone(),
    ] {
        app.phase = phase.clone();
        app.pending = Some(Generation(2));
        app.worker_stopped("错误引擎通知");
        assert_eq!(app.phase, phase);
        assert_eq!(app.pending, Some(Generation(2)));
    }
}

#[test]
fn feedback_dismiss_updates_original_source_and_reveal_failure_stays_visible() {
    let mut app = Desktop::from_engine(true, Ok(fake_engine()));
    app.pending = Some(Generation(1));
    app.receive(failure(1));
    app.accept_reveal_result(Err(OcrError::Backend("测试目录访问失败".into())));
    let model = app.feedback_model();
    assert_eq!(model.alerts.len(), 2);
    app.handle_feedback_action(Some(panels::feedback::FeedbackAction::Dismiss(1)), &model);
    assert!(app.operation_alerts.is_empty());
    assert!(app.last_completion.is_some());
    let model = app.feedback_model();
    app.handle_feedback_action(Some(panels::feedback::FeedbackAction::Dismiss(0)), &model);
    assert!(app.last_completion.is_none());
    assert!(app.feedback_model().alerts.is_empty());
    #[cfg(windows)]
    {
        app.shell.warnings.push("热键冲突测试".into());
        let model = app.feedback_model();
        app.handle_feedback_action(Some(panels::feedback::FeedbackAction::Dismiss(0)), &model);
        assert!(app.feedback_model().alerts.is_empty());
        assert_eq!(app.shell.warnings, ["热键冲突测试"]);
    }
}

#[test]
fn copy_all_merged_history_and_auto_copy_share_character_count_toast() {
    let mut app = Desktop::from_engine(true, Ok(fake_engine()));
    app.text = "天\n若".into();
    app.history = history_entries(&["历史文字"]);
    let mut harness = harness_for(app);
    harness.run();
    assert_eq!(click_and_collect_copy(&mut harness, "复制全部"), ["天\n若"]);
    harness.get_by_label("已复制 3 个字符");
    harness.get_by_label("文字工具").click();
    harness.run();
    assert_eq!(click_and_collect_copy(&mut harness, "合并复制"), ["天若"]);
    harness.get_by_label("已复制 2 个字符");
    harness.state_mut().show_history = true;
    harness.run();
    harness.get_by_label("历史文字").hover();
    harness.run();
    assert_eq!(click_and_collect_copy(&mut harness, "复制"), ["历史文字"]);
    harness.get_by_label("已复制 4 个字符");
    harness.state_mut().settings.auto_copy = true;
    harness.state_mut().settings.append_newline = true;
    harness.state_mut().begin_request();
    harness
        .state_mut()
        .submit_image(ImageInput::from_rgb8(1, 1, vec![7; 3]).unwrap());
    let mut copied = Vec::new();
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    loop {
        harness.step();
        copied.extend(copied_text(&harness));
        if harness.state().pending.is_none() {
            break;
        }
        assert!(std::time::Instant::now() < deadline);
        thread::yield_now();
    }
    assert_eq!(copied, ["7\n"]);
    harness.run_steps(2);
    harness.get_by_label("已复制 2 个字符");
    assert_eq!(harness.state().text, "7");
    assert!(copied_text(&harness).is_empty());
}

#[test]
fn engine_load_runtime_classification_is_explicit_in_an_isolated_process() {
    const CASE: &str = "TIANRUO_T04B_LOAD_CASE";
    if let Ok(case) = env::var(CASE) {
        let root = env::temp_dir().join(format!("tianruo-load-stage-{}", std::process::id()));
        let mut settings = settings::Settings {
            directory: root.to_string_lossy().into_owned(),
            ..Default::default()
        };
        settings.model = ModelSize::Small;
        assert!(
            matches!(Engine::load(&settings), Err(EngineFailure::ModelMissing { missing, .. }) if missing.len() == 3)
        );
        let det = root.join(settings.model.directory_name("det"));
        let rec = root.join(settings.model.directory_name("rec"));
        std::fs::create_dir_all(&det).unwrap();
        std::fs::create_dir_all(&rec).unwrap();
        for file in [
            det.join("inference.onnx"),
            rec.join("inference.onnx"),
            rec.join("inference.yml"),
        ] {
            std::fs::write(file, b"invalid model").unwrap();
        }
        let result = Engine::load(&settings);
        if case == "runtime" {
            assert!(matches!(result, Err(EngineFailure::Runtime { .. })));
        } else {
            assert!(matches!(result, Err(EngineFailure::LoadFailed { .. })));
        }
        std::fs::remove_dir_all(root).unwrap();
        return;
    }
    let mut cases = vec![(
        "runtime",
        env::temp_dir().join("tianruo-absent-runtime.dll"),
    )];
    if let Some(dll) = env::var_os("ORT_DYLIB_PATH")
        .map(PathBuf::from)
        .filter(|path| path.is_file())
    {
        cases.push(("model", dll));
    }
    for (case, dll) in cases {
        let output = std::process::Command::new(env::current_exe().unwrap())
            .args([
                "--exact",
                "tests::engine_load_runtime_classification_is_explicit_in_an_isolated_process",
                "--nocapture",
            ])
            .env(CASE, case)
            .env("ORT_DYLIB_PATH", dll)
            .env_remove("TIANRUO_PADDLE_MODELS")
            .env_remove("TIANRUO_OCR_MODEL")
            .env_remove("TIANRUO_TEXTLINE_ORIENTATION_MODEL")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{case}: {}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn blocked_load_allows_edit_and_repaint_then_retries_with_new_settings() {
    let (release, blocked) = mpsc::channel();
    let mut app = Desktop::default();
    app.reload_engine(move |_| {
        blocked.recv().unwrap();
        Err(EngineFailure::LoadFailed {
            detail: "missing model".into(),
        })
    });
    app.reload_engine(|_| Ok(fake_engine()));
    let ctx = egui::Context::default();
    theme::apply(&ctx);
    let mut output = ctx.run_ui(Default::default(), |ui| {
        app.poll_engine(&ctx);
        app.text = "天\n若".into();
        app.merge_text();
        app.editor(ui);
    });
    output.textures_delta.clear();
    assert!(
        output.viewport_output[&egui::ViewportId::ROOT].repaint_delay <= Duration::from_millis(50)
    );
    assert!(matches!(app.phase, EnginePhase::Reloading));
    assert!(!app.can_capture());
    release.send(()).unwrap();
    await_engine(&mut app);
    assert!(matches!(app.phase, EnginePhase::Failed(_)));
    assert!(app.issue().as_ref().unwrap().contains("missing model"));
    app.settings.cpu_threads = 3;
    app.reload_engine(|settings| {
        assert_eq!(settings.cpu_threads, 3);
        Ok(fake_engine())
    });
    await_engine(&mut app);
    assert!(matches!(app.phase, EnginePhase::Ready));
    assert_eq!(app.issue(), None);
    assert_eq!(app.text, "天若");
    assert!(!app.can_capture());
    app.capture_available = true;
    assert!(app.can_capture());
    app.begin_request();
    app.submit_image(ImageInput::from_rgb8(1, 1, vec![7; 3]).unwrap());
    await_ocr(&mut app);
    assert_eq!(app.text, "7");
}

#[test]
fn loading_keeps_only_the_latest_drop_until_ready() {
    let (tx, rx) = mpsc::channel();
    let loader = image_load::Loader::spawn(|path| {
        assert_eq!(path, Path::new("B"));
        Ok(ImageInput::from_rgb8(1, 1, vec![9; 3]).unwrap())
    })
    .unwrap();
    let mut app = Desktop {
        phase: EnginePhase::Loading,
        engine_load: Some(rx),
        loader: Some(loader),
        ..Default::default()
    };
    app.drop_image(Path::new("A"));
    app.drop_image(Path::new("B"));
    assert!(app.decoding.is_none());
    tx.send(Ok(fake_engine())).unwrap();
    await_engine(&mut app);
    assert!(app.queued_drop.is_none());
    assert_eq!(app.pending, Some(Generation(2)));
    await_decode(&mut app);
    await_ocr(&mut app);
    assert_eq!(app.text, "9");
}

#[test]
fn editing_or_load_failure_cancels_a_queued_drop() {
    for edit in [true, false] {
        let (tx, rx) = mpsc::channel();
        let mut app = Desktop {
            phase: EnginePhase::Loading,
            engine_load: Some(rx),
            text: "已编辑".into(),
            ..Default::default()
        };
        app.drop_image(Path::new("A"));
        if edit {
            app.merge_text();
            tx.send(Ok(fake_engine())).unwrap();
        } else {
            tx.send(Err(EngineFailure::LoadFailed {
                detail: "missing model".into(),
            }))
            .unwrap();
        }
        await_engine(&mut app);
        assert!(app.queued_drop.is_none());
        assert!(app.decoding.is_none());
        assert!(app.pending.is_none());
        assert_eq!(app.text, "已编辑");
        assert_eq!(app.issue().is_none(), edit);
    }
}

#[test]
fn model_preflight_reports_resolved_files_and_optional_orientation() {
    let root = env::temp_dir().join(format!("tianruo-preflight-{}", std::process::id()));
    let size = ModelSize::Tiny;
    let det = root.join(size.directory_name("det"));
    let rec = root.join(size.directory_name("rec"));
    let orientation = root.join("orientation.onnx");
    std::fs::create_dir(&root).unwrap();
    std::fs::create_dir(&det).unwrap();
    std::fs::create_dir(&rec).unwrap();
    let failure = engine::check_model_files(&root, size, None).unwrap_err();
    assert!(matches!(failure, EngineFailure::ModelMissing { .. }));
    let message = failure.alert().mono_paths.join("\n");
    for file in [
        det.join("inference.onnx"),
        rec.join("inference.onnx"),
        rec.join("inference.yml"),
    ] {
        assert!(message.contains(&file.display().to_string()));
        std::fs::File::create(file).unwrap();
    }
    engine::check_model_files(&root, size, None).unwrap();
    let failure = engine::check_model_files(&root, size, Some(&orientation)).unwrap_err();
    let message = failure.alert().mono_paths.join("\n");
    assert!(message.contains(&orientation.display().to_string()));
    std::fs::File::create(&orientation).unwrap();
    engine::check_model_files(&root, size, Some(&orientation)).unwrap();
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn blocked_decode_replaces_queued_drop_and_only_submits_latest() {
    let (release, blocked) = mpsc::channel();
    let (started, paths) = mpsc::channel();
    let loader = image_load::Loader::spawn(move |path| {
        started.send(path.to_owned()).unwrap();
        if path == Path::new("A") {
            blocked.recv().unwrap();
        }
        let value = if path == Path::new("C") { 3 } else { 1 };
        Ok(ImageInput::from_rgb8(1, 1, vec![value; 3]).unwrap())
    })
    .unwrap();
    let mut app = Desktop {
        phase: EnginePhase::Ready,
        engine: Some(fake_engine()),
        loader: Some(loader),
        ..Default::default()
    };
    app.drop_image(Path::new("A"));
    assert_eq!(
        paths.recv_timeout(Duration::from_secs(2)).unwrap(),
        Path::new("A")
    );
    app.drop_image(Path::new("B"));
    app.drop_image(Path::new("C"));
    assert_eq!(app.pending, Some(Generation(3)));
    release.send(()).unwrap();
    await_decode(&mut app);
    assert_eq!(paths.try_iter().collect::<Vec<_>>(), [Path::new("C")]);
    await_ocr(&mut app);
    assert_eq!(app.text, "3");
    assert_eq!(app.issue(), None);
}

#[test]
fn editing_discards_late_decode_success_and_failure() {
    let mut app = Desktop {
        phase: EnginePhase::Ready,
        engine: Some(fake_engine()),
        ..Default::default()
    };
    for result in [
        Ok(ImageInput::from_rgb8(1, 1, vec![1; 3]).unwrap()),
        Err("corrupt".into()),
    ] {
        let (reply, decoding) = mpsc::channel();
        app.begin_request();
        app.decoding = Some(decoding);
        app.text = "已编辑".into();
        app.merge_text();
        reply.send(result).unwrap();
        await_decode(&mut app);
        assert_eq!(app.pending, None);
        assert_eq!(app.issue(), None);
        assert_eq!(app.text, "已编辑");
    }
}

#[test]
#[ignore = "requires official PP-OCRv6 model files and an OCR image fixture"]
fn recognize_dropped_fixture() {
    let path =
        env::var_os("TIANRUO_OCR_FIXTURE").expect("set TIANRUO_OCR_FIXTURE to a PNG or JPEG image");
    let mut app = fixture_app();
    let path = Path::new(&path);
    app.drop_image(path);
    app.drop_image(path);
    assert_eq!(app.pending, Some(Generation(2)));
    await_decode(&mut app);
    assert_eq!(app.issue(), None);
    await_ocr(&mut app);
    assert_eq!(app.issue(), None);
    assert_eq!(app.pending, None);
    assert!(!app.text.is_empty());
    let previous = app.text.clone();
    app.drop_image(&path.join("missing.png"));
    await_decode(&mut app);
    assert!(app.issue().is_some());
    assert_eq!(app.text, previous);
}

#[test]
#[ignore = "requires official PP-OCRv6 small model files"]
fn committed_fixture_matches_expected_text() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ocr_sample.png");
    let mut app = fixture_app();
    app.drop_image(&fixture);
    await_decode(&mut app);
    assert_eq!(app.issue(), None);
    await_ocr(&mut app);
    assert_eq!(app.issue(), None);
    assert_eq!(app.text, "天若 OCR 测试样例 2026\n第二行：实机验收 ABC 123");
}

#[test]
fn translation_requires_configuration_and_consent_before_request() {
    let ctx = egui::Context::default();
    let mut app = Desktop {
        text: "中文内容".into(),
        ..Default::default()
    };
    if !tianruo_windows_platform::TRANSLATE_SUPPORTED {
        assert_eq!(
            app.translation_unavailable(),
            Some("翻译功能仅支持 Windows")
        );
        app.begin_translation(&ctx);
        assert_eq!(app.translate_state, TranslateState::Idle);
        return;
    }
    // 默认：谷歌服务 + 隐私确认默认开启，开箱即可翻译，不需要 AppID 与密钥。
    assert_eq!(app.settings.translate_provider, TranslateProvider::Google);
    assert!(app.settings.translate_consent);
    assert_eq!(app.translation_unavailable(), None);
    // 用户主动取消隐私确认后，入口禁用并说明原因。
    app.settings.translate_consent = false;
    assert_eq!(
        app.translation_unavailable(),
        Some("翻译未启用：到 设置 → 翻译 确认文字将发送至谷歌翻译")
    );
    app.begin_translation(&ctx);
    assert_eq!(app.translate_state, TranslateState::Idle);
    assert_eq!(
        app.operation_alerts.last().unwrap().body,
        "翻译未启用：到 设置 → 翻译 确认文字将发送至谷歌翻译"
    );
    // 关闭翻译服务。
    app.settings.translate_provider = TranslateProvider::Off;
    assert_eq!(
        app.translation_unavailable(),
        Some("翻译未开启：到 设置 → 翻译 选择翻译服务")
    );
    app.begin_translation(&ctx);
    assert_eq!(app.translate_state, TranslateState::Idle);
    assert_eq!(
        app.operation_alerts.last().unwrap().body,
        "翻译未开启：到 设置 → 翻译 选择翻译服务"
    );
    // 百度需要 AppID 与密钥，且同样需要隐私确认。
    app.settings.translate_provider = TranslateProvider::Baidu;
    assert!(
        app.translation_unavailable()
            .unwrap()
            .contains("填写 AppID")
    );
    app.settings.translate_app_id = "2026010100000001".into();
    assert!(
        app.translation_unavailable()
            .unwrap()
            .contains("填写 AppID")
    );
    app.translate_secret = Some("secret".into());
    assert!(
        app.translation_unavailable()
            .unwrap()
            .contains("确认文字将发送至百度翻译")
    );
    app.settings.translate_consent = true;
    assert_eq!(app.translation_unavailable(), None);
}

#[test]
fn translate_button_runs_worker_shows_aligned_pairs_and_copies_translation() {
    if !tianruo_windows_platform::TRANSLATE_SUPPORTED {
        return;
    }
    let mut app = Desktop {
        text: "中文第一行\n\n中文第二行".into(),
        history: history_entries(&["旧历史"]),
        ..Default::default()
    };
    let calls = enable_translation(&mut app, "EN:");
    let mut h = harness_for(app);
    h.run();
    // 空闲时不再显示译文占位面板与「开始翻译」，由顶部第二位「翻译」按钮发起。
    assert!(h.query_by_label("开始翻译").is_none());
    assert!(h.query_by_label("译文 · 百度翻译").is_none());
    h.get_by_label("翻译").click();
    h.run();
    pump_until(&mut h, Duration::from_secs(5), |app| {
        matches!(app.translate_state, TranslateState::Ready { .. })
    });
    h.run();
    assert_eq!(
        *calls.lock().unwrap(),
        vec![vec!["中文第一行".to_owned(), "中文第二行".to_owned()]]
    );
    // 完成后顶部唯一按钮变为「重新翻译」，对照表内不再重复。
    h.get_by_label("重新翻译");
    assert_eq!(h.get_all_by_label("重新翻译").count(), 1);
    h.get_by_label("翻译对照");
    h.get_by_label("原文");
    h.get_by_label("译文");
    h.get_by_label("EN:中文第一行");
    h.get_by_label("EN:中文第二行");
    let state = h.state();
    assert_eq!(state.text, "中文第一行\n\n中文第二行");
    assert_eq!(history_texts(state), ["旧历史"]);
    assert!(state.operation_alerts.is_empty());
    let expected = "EN:中文第一行\n\nEN:中文第二行";
    let copied = click_and_collect_copy(&mut h, "复制译文");
    assert!(copied.iter().any(|text| text == expected), "{copied:?}");
    h.get_by_label(&format!("已复制 {} 个字符", expected.chars().count()));
    assert_eq!(h.state().text, "中文第一行\n\n中文第二行");
    assert_eq!(history_texts(h.state()), ["旧历史"]);
}

#[test]
fn translation_failure_keeps_text_and_banner_retry_recovers() {
    if !tianruo_windows_platform::TRANSLATE_SUPPORTED {
        return;
    }
    let attempts = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen = Arc::clone(&attempts);
    let mut app = Desktop::from_engine(true, Ok(fake_engine()));
    app.text = "中文内容".into();
    let calls = enable_translation_with(&mut app, move |texts| {
        if seen.fetch_add(1, Ordering::SeqCst) == 0 {
            Err(TranslateError::Unauthorized)
        } else {
            Ok(texts.iter().map(|text| format!("EN:{text}")).collect())
        }
    });
    let mut h = harness_for(app);
    h.run();
    h.get_by_label("翻译").click();
    h.run();
    pump_until(&mut h, Duration::from_secs(5), |app| {
        matches!(app.translate_state, TranslateState::Failed { .. })
    });
    h.run();
    assert_eq!(
        h.state().operation_alerts.last().unwrap().body,
        TranslateError::Unauthorized.message()
    );
    assert_eq!(h.state().text, "中文内容");
    assert!(h.state().history.is_empty());
    assert!(copied_text(&h).is_empty());
    assert!(h.query_by_label("复制译文").is_none());
    // 失败时原文编辑区与只读失败面板都在；重试入口唯一放在顶部按钮。
    h.get_by_label("译文 · 百度翻译");
    h.get_by_label("翻译失败");
    h.get_by_role(egui::accesskit::Role::MultilineTextInput);
    assert_eq!(h.get_all_by_label("重新翻译").count(), 1);
    assert!(
        h.state()
            .operation_alerts
            .last()
            .unwrap()
            .actions
            .is_empty()
    );
    assert!(h.query_by_label("重试翻译").is_none());
    h.get_by_label("重新翻译").click();
    h.run();
    pump_until(&mut h, Duration::from_secs(5), |app| {
        matches!(app.translate_state, TranslateState::Ready { .. })
    });
    h.run();
    h.get_by_label("翻译对照");
    h.get_by_label("EN:中文内容");
    assert_eq!(calls.lock().unwrap().len(), 2);
    assert!(h.state().operation_alerts.is_empty());
}

#[test]
fn editing_merge_history_and_new_requests_invalidate_translation() {
    if !tianruo_windows_platform::TRANSLATE_SUPPORTED {
        return;
    }
    let ctx = egui::Context::default();
    // 合并断行（编辑动作之一）清空已显示译文。
    let mut app = Desktop {
        text: "中文 一\n中文二".into(),
        ..Default::default()
    };
    let _ = enable_translation(&mut app, "EN:");
    app.begin_translation(&ctx);
    wait_translate(&mut app, &ctx, |app| {
        matches!(app.translate_state, TranslateState::Ready { .. })
    });
    app.merge_text();
    assert_eq!(app.translate_state, TranslateState::Idle);

    // 载入历史清空译文。
    let mut app = Desktop {
        text: "中文内容".into(),
        history: history_entries(&["旧文"]),
        ..Default::default()
    };
    let _ = enable_translation(&mut app, "EN:");
    app.begin_translation(&ctx);
    wait_translate(&mut app, &ctx, |app| {
        matches!(app.translate_state, TranslateState::Ready { .. })
    });
    app.handle_history_action(Some(HistoryAction::Load(0)), &ctx);
    assert_eq!(app.translate_state, TranslateState::Idle);

    // 新识别开始取消在途翻译；迟到的成功不改变状态，也不弹失败提示。
    let mut app = Desktop {
        text: "中文内容".into(),
        ..Default::default()
    };
    let _ = enable_translation(&mut app, "EN:");
    app.begin_translation(&ctx);
    app.begin_request();
    assert_eq!(app.translate_state, TranslateState::Idle);
    std::thread::sleep(Duration::from_millis(80));
    app.poll_translate(&ctx);
    assert_eq!(app.translate_state, TranslateState::Idle);
    assert!(app.operation_alerts.is_empty());

    // 翻译中再次点击翻译替换为新的代次，只有最新结果生效。
    let mut app = Desktop {
        text: "中文内容".into(),
        ..Default::default()
    };
    let _ = enable_translation(&mut app, "EN:");
    app.begin_translation(&ctx);
    app.invalidate_translation();
    app.begin_translation(&ctx);
    wait_translate(&mut app, &ctx, |app| {
        matches!(app.translate_state, TranslateState::Ready { .. })
    });
}

#[test]
fn manual_editing_clears_ready_translation_and_section() {
    if !tianruo_windows_platform::TRANSLATE_SUPPORTED {
        return;
    }
    let mut app = Desktop {
        text: "中文内容".into(),
        ..Default::default()
    };
    let _ = enable_translation(&mut app, "EN:");
    let mut h = harness_for(app);
    h.run();
    h.get_by_label("翻译").click();
    h.run();
    pump_until(&mut h, Duration::from_secs(5), |app| {
        matches!(app.translate_state, TranslateState::Ready { .. })
    });
    h.run();
    h.get_by_label("复制译文");
    // 对照视图下点「编辑原文」返回编辑器，随后手动修改使译文作废。
    h.get_by_label("编辑原文").click();
    h.run();
    assert_eq!(h.state().translate_state, TranslateState::Idle);
    assert!(h.query_by_label("复制译文").is_none());
    h.get_by_role(egui::accesskit::Role::MultilineTextInput)
        .click();
    h.run();
    h.get_by_role(egui::accesskit::Role::MultilineTextInput)
        .type_text("X");
    h.run();
    assert_eq!(h.state().translate_state, TranslateState::Idle);
    assert!(h.state().text.contains('X'));
}

#[test]
fn same_language_and_too_long_input_do_not_reach_the_translator() {
    if !tianruo_windows_platform::TRANSLATE_SUPPORTED {
        return;
    }
    let ctx = egui::Context::default();
    let mut app = Desktop {
        text: "hello world".into(),
        ..Default::default()
    };
    let calls = enable_translation(&mut app, "ZH:");
    app.settings.translate_target = tianruo_translate::TranslateTarget::En;
    app.begin_translation(&ctx);
    assert_eq!(app.translate_state, TranslateState::Idle);
    assert!(calls.lock().unwrap().is_empty());

    let mut app = Desktop {
        text: "汉".repeat(2001),
        ..Default::default()
    };
    let calls = enable_translation(&mut app, "EN:");
    app.begin_translation(&ctx);
    assert_eq!(app.translate_state, TranslateState::Idle);
    assert!(calls.lock().unwrap().is_empty());
    assert_eq!(
        app.operation_alerts.last().unwrap().body,
        TranslateError::TooLong.message()
    );
}

#[test]
fn settings_modal_saves_translation_options_and_keeps_secret_out_of_file() {
    let file = ModalFile::new("translate-save");
    let mut app = Desktop {
        settings_save_path: Some(file.0.clone()),
        ..Default::default()
    };
    // 先关闭隐私确认，验证在设置里手动勾选后能随草稿保存为 true。
    app.settings.translate_consent = false;
    app.open_settings();
    let mut h = harness_for(app);
    h.run();
    h.get_by_label("翻译服务 百度 baidu").scroll_to_me();
    h.run();
    h.get_by_label("翻译服务 百度 baidu").click();
    h.run();
    assert_eq!(
        h.state().settings_draft.translate_provider,
        TranslateProvider::Baidu
    );
    h.get_by_label("AppID").scroll_to_me();
    h.run();
    h.get_all_by_label("翻译 AppID")
        .find(|node| node.accesskit_node().role() == egui::accesskit::Role::TextInput)
        .unwrap()
        .set_text_value_accesskit("2026010100000001");
    h.run();
    h.get_by_label("密钥").scroll_to_me();
    h.run();
    h.get_all_by_label("翻译密钥")
        .find(|node| {
            matches!(
                node.accesskit_node().role(),
                egui::accesskit::Role::TextInput | egui::accesskit::Role::PasswordInput
            )
        })
        .unwrap()
        .set_text_value_accesskit("top-secret");
    h.run();
    h.get_by_label("隐私确认").scroll_to_me();
    h.run();
    h.get_by_label("我已知晓文字将发送至百度翻译").click();
    h.run();
    h.get_by_label("保存设置").click();
    h.run();
    let state = h.state();
    assert_eq!(state.settings.translate_provider, TranslateProvider::Baidu);
    assert_eq!(state.settings.translate_app_id, "2026010100000001");
    assert!(state.settings.translate_consent);
    assert_eq!(state.translate_secret.as_deref(), Some("top-secret"));
    assert!(state.settings_secret.input.is_empty());
    assert!(state.settings_secret.saved);
    let content = std::fs::read_to_string(&file.0).unwrap();
    assert!(content.contains("translate_provider=baidu\n"));
    assert!(content.contains("translate_app_id=2026010100000001\n"));
    assert!(content.contains("translate_consent=true\n"));
    assert!(!content.contains("top-secret"));
    drop(file);
}

#[test]
fn clearing_saved_secret_removes_it_and_disables_translation() {
    if !tianruo_windows_platform::TRANSLATE_SUPPORTED {
        return;
    }
    let file = ModalFile::new("translate-clear");
    let mut app = Desktop {
        settings_save_path: Some(file.0.clone()),
        ..Default::default()
    };
    app.settings.translate_provider = TranslateProvider::Baidu;
    app.settings.translate_app_id = "2026010100000001".into();
    app.settings.translate_consent = true;
    app.translate_secret = Some("stored-secret".into());
    app.open_settings();
    let mut h = harness_for(app);
    h.run();
    h.get_by_label("清除密钥").scroll_to_me();
    h.run();
    h.get_by_label("清除密钥").click();
    h.run();
    assert!(h.state().settings_secret.clear);
    h.get_by_label("保存设置").click();
    h.run();
    assert_eq!(h.state().translate_secret, None);
    assert!(!h.state().settings_secret.saved);
    assert!(
        h.state()
            .translation_unavailable()
            .unwrap()
            .contains("填写 AppID")
    );
    drop(file);
}

#[test]
fn settings_test_translate_reports_connection_status() {
    let mut app = Desktop::default();
    app.open_settings();
    app.settings_draft.translate_app_id = "2026010100000001".into();
    app.settings_secret = panels::settings_modal::SecretDraft {
        input: "secret".into(),
        saved: false,
        clear: false,
    };
    app.translate_test_outcome = Some(Ok("中文".into()));
    let mut h = harness_for(app);
    h.run();
    h.get_by_label("测试翻译").scroll_to_me();
    h.run();
    h.get_by_label("测试翻译").click();
    h.run();
    h.get_by_label("翻译连接正常：hello → 中文");
    h.state_mut().translate_test_outcome = Some(Err(TranslateError::Unauthorized));
    h.get_by_label("测试翻译").click();
    h.run();
    h.get_by_label(&format!(
        "测试翻译失败：{}",
        TranslateError::Unauthorized.message()
    ));
}

#[test]
fn translate_button_is_disabled_until_configuration_is_complete() {
    let mut app = Desktop {
        text: "中文内容".into(),
        ..Default::default()
    };
    app.settings.translate_provider = TranslateProvider::Off;
    let mut h = harness_for(app);
    h.run();
    let button = h.get_by_label("翻译");
    assert!(button.accesskit_node().is_disabled());
    button.click();
    h.run();
    assert_eq!(h.state().translate_generation, 0);
    assert_eq!(h.state().translate_state, TranslateState::Idle);
    assert!(h.state().operation_alerts.is_empty());
}

#[test]
fn cancel_button_stops_translation_and_discards_late_result() {
    if !tianruo_windows_platform::TRANSLATE_SUPPORTED {
        return;
    }
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let started_cell = Mutex::new(Some(started_tx));
    let release_cell = Mutex::new(Some(release_rx));
    let mut app = Desktop {
        text: "中文内容".into(),
        ..Default::default()
    };
    let _calls = enable_translation_with(&mut app, move |texts| {
        if let Some(tx) = started_cell.lock().unwrap().take() {
            let _ = tx.send(());
        }
        if let Some(rx) = release_cell.lock().unwrap().take() {
            let _ = rx.recv();
        }
        Ok(texts.iter().map(|text| format!("EN:{text}")).collect())
    });
    let mut h = harness_for(app);
    h.run();
    h.get_by_label("翻译").click();
    h.run();
    started_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("翻译线程应开始处理");
    h.run();
    // 翻译中顶部唯一按钮变为「取消翻译」，面板内不再重复取消入口。
    h.get_by_label("译文 · 正在翻译…");
    assert_eq!(h.get_all_by_label("取消翻译").count(), 1);
    assert!(h.query_by_label("复制译文").is_none());
    h.get_by_label("取消翻译").click();
    h.run();
    assert_eq!(h.state().translate_state, TranslateState::Idle);
    assert!(h.query_by_label("取消翻译").is_none());
    assert!(!h.get_by_label("翻译").accesskit_node().is_disabled());
    // 释放阻塞中的传输，迟到成功既不改状态也不产生失败提示。
    release_tx.send(()).unwrap();
    std::thread::sleep(Duration::from_millis(80));
    h.run();
    assert_eq!(h.state().translate_state, TranslateState::Idle);
    assert!(h.query_by_label("复制译文").is_none());
    assert!(h.state().operation_alerts.is_empty());
    assert!(h.state().history.is_empty());
}

#[test]
fn translate_button_is_disabled_for_blank_text_even_when_configured() {
    if !tianruo_windows_platform::TRANSLATE_SUPPORTED {
        return;
    }
    let mut app = Desktop {
        text: "  \n  ".into(),
        ..Default::default()
    };
    let calls = enable_translation(&mut app, "EN:");
    let mut h = harness_for(app);
    h.run();
    let button = h.get_by_label("翻译");
    assert!(button.accesskit_node().is_disabled());
    button.click();
    h.run();
    assert_eq!(h.state().translate_state, TranslateState::Idle);
    assert_eq!(h.state().translate_generation, 0);
    assert!(calls.lock().unwrap().is_empty());
    h.state_mut().text = "中文内容".into();
    h.run();
    assert!(!h.get_by_label("翻译").accesskit_node().is_disabled());
}

#[test]
fn google_translation_is_default_and_works_without_keys() {
    if !tianruo_windows_platform::TRANSLATE_SUPPORTED {
        return;
    }
    let mut app = Desktop {
        text: "中文内容".into(),
        ..Default::default()
    };
    assert_eq!(app.settings.translate_provider, TranslateProvider::Google);
    let calls = enable_google_translation(&mut app, "EN:");
    let mut h = harness_for(app);
    h.run();
    h.get_by_label("翻译").click();
    h.run();
    pump_until(&mut h, Duration::from_secs(5), |app| {
        matches!(app.translate_state, TranslateState::Ready { .. })
    });
    h.run();
    h.get_by_label("重新翻译");
    h.get_by_label("翻译对照");
    h.get_by_label("原文");
    h.get_by_label("译文");
    h.get_by_label("EN:中文内容");
    assert_eq!(*calls.lock().unwrap(), vec![vec!["中文内容".to_owned()]]);
    assert_eq!(h.state().text, "中文内容");
}

#[test]
fn settings_translation_service_defaults_to_google_and_switches_to_baidu() {
    let mut app = Desktop::default();
    app.open_settings();
    let mut h = harness_for(app);
    h.run();
    h.get_by_label("翻译服务 谷歌 google").scroll_to_me();
    h.run();
    assert_eq!(
        h.state().settings_draft.translate_provider,
        TranslateProvider::Google
    );
    h.get_by_label("隐私确认").scroll_to_me();
    h.run();
    h.get_by_label("我已知晓文字将发送至谷歌翻译");
    h.get_by_label("翻译服务 谷歌 google").scroll_to_me();
    h.run();
    h.get_by_label("翻译服务 百度 baidu").click();
    h.run();
    assert_eq!(
        h.state().settings_draft.translate_provider,
        TranslateProvider::Baidu
    );
    h.get_by_label("隐私确认").scroll_to_me();
    h.run();
    h.get_by_label("我已知晓文字将发送至百度翻译");
}

#[test]
fn idle_view_has_no_translation_placeholder_and_top_translate_starts_job() {
    if !tianruo_windows_platform::TRANSLATE_SUPPORTED {
        return;
    }
    let mut app = Desktop {
        text: "中文内容".into(),
        ..Default::default()
    };
    // 默认谷歌服务 + 隐私确认默认开启：不进设置也能直接翻译。
    assert_eq!(app.settings.translate_provider, TranslateProvider::Google);
    assert!(app.settings.translate_consent);
    let calls = enable_google_translation(&mut app, "EN:");
    let mut h = harness_for(app);
    h.run();
    // 空闲时编辑器整宽，不再有占位译文框、引导文字或「开始翻译」按钮。
    assert!(h.query_by_label("开始翻译").is_none());
    assert!(h.query_by_label("译文 · 谷歌翻译").is_none());
    assert!(h.query_by_label("选择图片…").is_none());
    assert!(!h.get_by_label("翻译").accesskit_node().is_disabled());
    h.get_by_role(egui::accesskit::Role::MultilineTextInput);
    // 顶部第二位「翻译」发起翻译，完成后进入整宽对照表。
    h.get_by_label("翻译").click();
    h.run();
    pump_until(&mut h, Duration::from_secs(5), |app| {
        matches!(app.translate_state, TranslateState::Ready { .. })
    });
    h.run();
    h.get_by_label("翻译对照");
    h.get_by_label("原文");
    h.get_by_label("译文");
    h.get_by_label("EN:中文内容");
    h.get_by_label("编辑原文");
    h.get_by_label("复制译文");
    assert_eq!(h.get_all_by_label("重新翻译").count(), 1);
    assert_eq!(h.state().text, "中文内容");
    assert_eq!(*calls.lock().unwrap(), vec![vec!["中文内容".to_owned()]]);
}

#[test]
fn narrow_idle_keeps_editor_without_placeholder_pane() {
    if !tianruo_windows_platform::TRANSLATE_SUPPORTED {
        return;
    }
    let mut app = Desktop {
        text: "中文内容".into(),
        ..Default::default()
    };
    let _calls = enable_google_translation(&mut app, "EN:");
    let mut h = harness_for(app);
    h.set_size(egui::vec2(theme::WINDOW_MIN[0], theme::WINDOW_MIN[1]));
    h.run();
    let editor = h
        .get_by_role(egui::accesskit::Role::MultilineTextInput)
        .rect();
    assert!(editor.width() > 250.0, "editor={editor:?}");
    assert!(h.query_by_label("开始翻译").is_none());
    assert!(h.query_by_label("译文 · 谷歌翻译").is_none());
    let translate = h.get_by_label("翻译");
    assert!(!translate.accesskit_node().is_disabled());
    assert!(translate.rect().left() >= 0.0 && translate.rect().right() <= 420.0);
}

#[test]
fn narrow_failed_pane_stacks_below_editor_with_single_top_retry() {
    if !tianruo_windows_platform::TRANSLATE_SUPPORTED {
        return;
    }
    let mut app = Desktop::from_engine(true, Ok(fake_engine()));
    app.text = "中文内容".into();
    let _calls = enable_translation_with(&mut app, |_| Err(TranslateError::Unauthorized));
    let mut h = harness_for(app);
    h.set_size(egui::vec2(420.0, 560.0));
    h.run();
    h.get_by_label("翻译").click();
    h.run();
    pump_until(&mut h, Duration::from_secs(5), |app| {
        matches!(app.translate_state, TranslateState::Failed { .. })
    });
    h.run();
    let editor = h
        .get_by_role(egui::accesskit::Role::MultilineTextInput)
        .rect();
    let pane = h.get_by_label("译文 · 百度翻译").rect();
    assert!(
        pane.top() >= editor.bottom(),
        "editor={editor:?} pane={pane:?}"
    );
    h.get_by_label("翻译失败");
    assert_eq!(h.get_all_by_label("重新翻译").count(), 1);
    let retry = h.get_by_label("重新翻译").rect();
    assert!(
        retry.left() >= 0.0 && retry.right() <= 420.0 && retry.bottom() <= 560.0,
        "retry={retry:?}"
    );
}

#[test]
fn default_failed_pane_sits_beside_editor_with_single_top_retry() {
    if !tianruo_windows_platform::TRANSLATE_SUPPORTED {
        return;
    }
    let mut app = Desktop::from_engine(true, Ok(fake_engine()));
    app.text = "中文内容".into();
    let _calls = enable_translation_with(&mut app, |_| Err(TranslateError::Unauthorized));
    let mut h = harness_for(app);
    h.set_size(egui::vec2(
        theme::WINDOW_DEFAULT[0],
        theme::WINDOW_DEFAULT[1],
    ));
    h.run();
    h.get_by_label("翻译").click();
    h.run();
    pump_until(&mut h, Duration::from_secs(5), |app| {
        matches!(app.translate_state, TranslateState::Failed { .. })
    });
    h.run();
    let editor = h
        .get_by_role(egui::accesskit::Role::MultilineTextInput)
        .rect();
    let pane = h.get_by_label("译文 · 百度翻译").rect();
    assert!(
        pane.left() >= editor.right(),
        "editor={editor:?} pane={pane:?}"
    );
    assert!(pane.right() <= theme::WINDOW_DEFAULT[0], "pane={pane:?}");
    assert_eq!(h.get_all_by_label("重新翻译").count(), 1);
    let retry = h.get_by_label("重新翻译").rect();
    assert!(
        retry.left() >= 0.0
            && retry.right() <= theme::WINDOW_DEFAULT[0]
            && retry.bottom() <= theme::WINDOW_DEFAULT[1],
        "retry={retry:?}"
    );
}

#[test]
fn default_settings_enable_translate_without_touching_settings() {
    if !tianruo_windows_platform::TRANSLATE_SUPPORTED {
        return;
    }
    let app = Desktop {
        text: "中文内容".into(),
        ..Default::default()
    };
    let mut h = harness_for(app);
    h.run();
    // 不修改任何设置、不注入翻译替身：默认谷歌+默认隐私确认即可点击翻译。
    assert!(!h.get_by_label("翻译").accesskit_node().is_disabled());
    assert!(h.query_by_label("选择图片…").is_none());
    assert!(h.query_by_label("开始翻译").is_none());
    assert!(h.query_by_label("译文 · 谷歌翻译").is_none());
    h.get_by_role(egui::accesskit::Role::MultilineTextInput);
}

#[test]
fn narrow_failure_keeps_retry_button_inside_window() {
    if !tianruo_windows_platform::TRANSLATE_SUPPORTED {
        return;
    }
    let mut app = Desktop::from_engine(true, Ok(fake_engine()));
    app.text = "中文内容".into();
    let _calls = enable_translation_with(&mut app, |_| Err(TranslateError::Unauthorized));
    let mut h = harness_for(app);
    h.set_size(egui::vec2(theme::WINDOW_MIN[0], theme::WINDOW_MIN[1]));
    h.run();
    h.get_by_label("翻译").click();
    h.run();
    pump_until(&mut h, Duration::from_secs(5), |app| {
        matches!(app.translate_state, TranslateState::Failed { .. })
    });
    h.run();
    // 唯一的重试入口在顶部操作栏，最小窗口下也必须完整可点。
    assert_eq!(h.get_all_by_label("重新翻译").count(), 1);
    let retry = h.get_by_label("重新翻译").rect();
    assert!(
        retry.left() >= 0.0
            && retry.top() >= 0.0
            && retry.right() <= theme::WINDOW_MIN[0]
            && retry.bottom() <= theme::WINDOW_MIN[1],
        "重试按钮被裁切：{retry:?}"
    );
    assert_eq!(
        h.state().operation_alerts.last().unwrap().body,
        TranslateError::Unauthorized.message()
    );
}

#[test]
fn find_from_compare_returns_to_editor_and_opens_search() {
    if !tianruo_windows_platform::TRANSLATE_SUPPORTED {
        return;
    }
    let mut app = Desktop {
        text: "中文内容".into(),
        ..Default::default()
    };
    let _calls = enable_google_translation(&mut app, "EN:");
    let mut h = harness_for(app);
    h.run();
    h.get_by_label("翻译").click();
    h.run();
    pump_until(&mut h, Duration::from_secs(5), |app| {
        matches!(app.translate_state, TranslateState::Ready { .. })
    });
    h.run();
    h.get_by_label("翻译对照");
    // 对照视图下没有查找栏：点击查找替换应先回到原文编辑并打开查找。
    h.get_by_label("文字工具").click();
    h.run();
    h.get_by_label("查找替换").click();
    h.run();
    assert_eq!(h.state().translate_state, TranslateState::Idle);
    assert!(h.state().search.open);
    h.get_by_role(egui::accesskit::Role::MultilineTextInput);
    h.get_by_label("查找");
}

#[cfg(windows)]
#[test]
fn installer_exit_sets_shell_exit_before_requesting_close() {
    let mut app = Desktop::default();
    let ctx = egui::Context::default();
    app.request_installer_exit(&ctx);
    // 必须先置位退出，随后发送的 Close 才不会被托盘改写为 Hide + CancelClose。
    assert!(app.shell.is_exiting());
    assert_eq!(
        app.update_status.as_deref(),
        Some("更新安装程序已启动，应用即将关闭")
    );
    let mut output = ctx.run_ui(egui::RawInput::default(), |_| {});
    output.textures_delta.clear();
    let root = output
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .expect("根视口输出应存在");
    assert!(
        root.commands
            .iter()
            .any(|command| matches!(command, egui::ViewportCommand::Close)),
        "安装交接后必须向根视口发送关闭请求：{:?}",
        root.commands
    );
}
