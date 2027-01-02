//! 组件的真实布局、可访问性和交互测试。
use super::*;
use crate::theme;
use eframe::egui;
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use std::time::{Duration, Instant};

fn painted_rects(shapes: &[egui::epaint::ClippedShape]) -> Vec<&egui::epaint::RectShape> {
    fn collect<'a>(shape: &'a egui::epaint::Shape, result: &mut Vec<&'a egui::epaint::RectShape>) {
        match shape {
            egui::epaint::Shape::Rect(rect) => result.push(rect),
            egui::epaint::Shape::Vec(shapes) => {
                for shape in shapes {
                    collect(shape, result);
                }
            }
            _ => {}
        }
    }
    let mut result = Vec::new();
    for shape in shapes {
        collect(&shape.shape, &mut result);
    }
    result
}

#[test]
fn buttons_variants_sizes_click_disabled_and_icon_name() {
    let mut h = Harness::builder().allow_missing_glyphs().build_ui_state(
        |ui, state: &mut usize| {
            theme::apply(ui.ctx());
            for (i, kind) in [
                ButtonKind::Primary,
                ButtonKind::Secondary,
                ButtonKind::Ghost,
                ButtonKind::Danger,
            ]
            .into_iter()
            .enumerate()
            {
                for (j, size) in [ButtonSize::Lg, ButtonSize::Md, ButtonSize::Sm]
                    .into_iter()
                    .enumerate()
                {
                    if button(ui, &format!("按钮{i}{j}"), kind, size).clicked() {
                        *state += 1;
                    }
                }
            }
            ui.add_enabled_ui(false, |ui| {
                if secondary_button(ui, "禁用").clicked() {
                    *state += 100;
                }
            });
            icon_button(ui, "×", "关闭窗口");
        },
        0,
    );
    for i in 0..4 {
        for (j, height) in [36.0, 32.0, 28.0].into_iter().enumerate() {
            assert_eq!(
                h.get_by_label(&format!("按钮{i}{j}")).rect().height(),
                height
            );
        }
    }
    assert!(h.get_by_label("禁用").accesskit_node().is_disabled());
    let icon = h.get_by_label("关闭窗口");
    assert!(icon.rect().width() >= 32.0 && icon.rect().height() >= 32.0);
    h.get_by_label("按钮00").click();
    h.run();
    assert_eq!(*h.state(), 1);
    h.get_by_label("禁用").click();
    h.run();
    assert_eq!(*h.state(), 1);
}

#[test]
fn button_hover_pressed_palette_and_keyboard_focus_ring() {
    assert_eq!(
        super::button::palette(ButtonKind::Primary, false, true).0,
        theme::PRIMARY_700
    );
    assert_eq!(
        super::button::palette(ButtonKind::Primary, true, false).0,
        theme::PRIMARY_800
    );
    // 次要按钮在默认、悬停与按下状态都使用高对比控件边界色。
    for (down, hover) in [(false, false), (false, true), (true, true)] {
        assert_eq!(
            super::button::palette(ButtonKind::Secondary, down, hover).1,
            theme::BORDER_CONTROL
        );
    }
    let mut h = Harness::builder().allow_missing_glyphs().build_ui_state(
        |ui, state: &mut (bool, bool)| {
            theme::apply(ui.ctx());
            let r = primary_button(ui, "执行");
            state.1 = r.has_focus();
            if r.clicked() {
                state.0 = true;
            }
        },
        (false, false),
    );
    h.key_press(egui::Key::Tab);
    h.run();
    assert!(h.state().1);
    assert!(h.output().shapes.iter().any(|s| matches!(&s.shape,egui::epaint::Shape::Rect(r) if r.stroke.color==theme::FOCUS_RING && r.stroke.width==2.0)));
    // 焦点双环：紧邻控件是 2 点表面色间隙环，其外再隔 2 点为 2 点深蓝外环。
    let mut gap_rect = None;
    let mut outer_rect = None;
    for shape in &h.output().shapes {
        if let egui::epaint::Shape::Rect(r) = &shape.shape
            && r.stroke.width == 2.0
        {
            if r.stroke.color == theme::FOCUS_GAP {
                gap_rect = Some(r.rect);
            } else if r.stroke.color == theme::FOCUS_RING {
                outer_rect = Some(r.rect);
            }
        }
    }
    let gap_rect = gap_rect.expect("缺少表面色焦点间隙环");
    let outer_rect = outer_rect.expect("缺少深蓝焦点外环");
    assert_eq!(gap_rect.center(), outer_rect.center());
    assert!((outer_rect.width() - gap_rect.width() - 4.0).abs() < 0.01);
    assert!((outer_rect.height() - gap_rect.height() - 4.0).abs() < 0.01);
    h.key_press(egui::Key::Space);
    h.run();
    assert!(h.state().0);
    h.get_by_label("执行").hover();
    h.run_steps(1);
    assert!(
        h.output()
            .shapes
            .iter()
            .any(|s| matches!(&s.shape,egui::epaint::Shape::Rect(r) if r.fill==theme::PRIMARY_700))
    );
    let pos = h.get_by_label("执行").rect().center();
    h.event(egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    h.run_steps(1);
    assert!(
        h.output()
            .shapes
            .iter()
            .any(|s| matches!(&s.shape,egui::epaint::Shape::Rect(r) if r.fill==theme::PRIMARY_800))
    );
    assert!(h.output().shapes.iter().any(|s| matches!(&s.shape,egui::epaint::Shape::Text(t) if t.override_text_color==Some(theme::SURFACE))));
}

#[test]
fn toggle_switch_and_segmented_mouse_and_keyboard() {
    let mut h = Harness::builder().allow_missing_glyphs().build_ui_state(
        |ui, state: &mut (bool, bool, usize)| {
            theme::apply(ui.ctx());
            toggle_button(ui, "查找替换", &mut state.0);
            switch(ui, "自动复制", &mut state.1);
            segmented(
                ui,
                "模型档位",
                &mut state.2,
                [
                    Segment {
                        title: "轻量",
                        detail: "tiny",
                    },
                    Segment {
                        title: "均衡",
                        detail: "small",
                    },
                    Segment {
                        title: "精准",
                        detail: "medium",
                    },
                ],
            );
        },
        (false, false, 0),
    );
    h.get_by_label("查找替换").click();
    h.run();
    assert!(h.state().0);
    h.get_by_label("自动复制").click();
    h.run();
    assert!(h.state().1);
    assert_eq!(
        h.get_by_label("自动复制").accesskit_node().toggled(),
        Some(egui::accesskit::Toggled::True)
    );
    h.get_by_label("模型档位 精准 medium").click();
    h.run();
    assert_eq!(h.state().2, 2);
    h.get_by_label("模型档位 精准 medium").focus();
    h.run();
    h.key_press(egui::Key::ArrowLeft);
    h.run();
    assert_eq!(h.state().2, 1);
}

fn model_segments() -> [Segment<'static>; 3] {
    [
        Segment {
            title: "轻量",
            detail: "tiny",
        },
        Segment {
            title: "均衡",
            detail: "small",
        },
        Segment {
            title: "精准",
            detail: "medium",
        },
    ]
}

#[test]
fn segmented_continuous_arrows_wrap_keep_focus_and_consume_keys() {
    let mut h = Harness::builder().allow_missing_glyphs().build_ui_state(
        |ui, state: &mut (usize, usize, usize)| {
            theme::apply(ui.ctx());
            secondary_button(ui, "前一个控件");
            if segmented(ui, "模型档位", &mut state.0, model_segments()) {
                state.1 += 1;
            }
            if ui.input(|input| {
                input.key_pressed(egui::Key::ArrowLeft) || input.key_pressed(egui::Key::ArrowRight)
            }) {
                state.2 += 1;
            }
            secondary_button(ui, "后一个控件");
        },
        (2, 0, 0),
    );
    h.get_by_label("模型档位 精准 medium").focus();
    h.run();
    h.key_press(egui::Key::ArrowLeft);
    h.run();
    assert_eq!(h.state().0, 1);
    h.key_press(egui::Key::ArrowLeft);
    h.run();
    assert_eq!(h.state().0, 0, "连续两次左键应从第三项移到第一项");
    assert!(h.get_by_label("模型档位 轻量 tiny").is_focused());
    assert_eq!(h.state().1, 2, "每次按键只改变一次选中项");
    assert_eq!(h.state().2, 0, "已处理的方向键不能传给后面的控件");

    for (step, (key, selected, label)) in [
        (egui::Key::ArrowLeft, 2, "模型档位 精准 medium"),
        (egui::Key::ArrowRight, 0, "模型档位 轻量 tiny"),
        (egui::Key::ArrowRight, 1, "模型档位 均衡 small"),
        (egui::Key::ArrowRight, 2, "模型档位 精准 medium"),
        (egui::Key::ArrowRight, 0, "模型档位 轻量 tiny"),
        (egui::Key::ArrowLeft, 2, "模型档位 精准 medium"),
        (egui::Key::ArrowLeft, 1, "模型档位 均衡 small"),
        (egui::Key::ArrowLeft, 0, "模型档位 轻量 tiny"),
    ]
    .into_iter()
    .enumerate()
    {
        h.key_press(key);
        h.run();
        assert_eq!(h.state().0, selected);
        assert!(h.get_by_label(label).is_focused(), "焦点应跟随选中项");
        assert_eq!(
            h.get_by_label(label).accesskit_node().toggled(),
            Some(egui::accesskit::Toggled::True)
        );
        assert_eq!(h.state().1, step + 3, "组内一次按键只处理一次");
        assert_eq!(h.state().2, 0);
    }

    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Tab);
    h.run();
    assert!(h.get_by_label("前一个控件").is_focused());
    h.get_by_label("模型档位 精准 medium").focus();
    h.run();
    h.key_press(egui::Key::Tab);
    h.run();
    assert!(h.get_by_label("后一个控件").is_focused());
    assert_eq!(h.state().0, 0, "Tab 不改变模型选择");
}

#[test]
fn segmented_disabled_does_not_change_from_arrows_or_clicks() {
    let mut h = Harness::builder().allow_missing_glyphs().build_ui_state(
        |ui, state: &mut (usize, bool, usize)| {
            theme::apply(ui.ctx());
            ui.add_enabled_ui(state.1, |ui| {
                if segmented(ui, "模型档位", &mut state.0, model_segments()) {
                    state.2 += 1;
                }
            });
        },
        (1, true, 0),
    );
    h.get_by_label("模型档位 均衡 small").focus();
    h.run();
    h.state_mut().1 = false;
    h.key_press(egui::Key::ArrowLeft);
    h.run();
    assert_eq!(h.state().0, 1);
    h.key_press(egui::Key::ArrowRight);
    h.run();
    assert_eq!(h.state().0, 1);
    assert!(
        h.get_by_label("模型档位 精准 medium")
            .accesskit_node()
            .is_disabled()
    );
    h.get_by_label("模型档位 精准 medium").click();
    h.run();
    assert_eq!(h.state().0, 1);
    assert_eq!(h.state().2, 0);
}

#[test]
fn pills_all_states_compact_detail_and_kbd_are_accessible() {
    let mut h = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
        theme::apply(ui.ctx());
        for (index, state) in [
            PillState::Ready,
            PillState::Busy,
            PillState::Loading,
            PillState::Error,
            PillState::Neutral,
        ]
        .into_iter()
        .enumerate()
        {
            status_pill(ui, state, &format!("状态{index}"), Some("0.6 s"), false);
        }
        status_pill(ui, PillState::Busy, "紧凑", Some("Small"), true);
        kbd(ui, "Ctrl+F");
    });
    h.run_steps(2);
    for index in 0..5 {
        let name = format!("状态{index} 0.6 s");
        let pill = h.get_by_label(&name);
        assert!(
            (pill.rect().height() - 26.0).abs() <= 1.0,
            "{:?}",
            pill.rect()
        );
    }
    h.get_by_label("紧凑 Small");
    assert!(h.query_by_label("Small").is_none());
    h.get_by_label("Ctrl+F");
}

#[test]
fn banner_long_paths_stay_inside_420_and_actions_dismiss() {
    let paths = vec![format!("C:/{}model.onnx", "long-directory/".repeat(16))];
    let body =
        "请检查模型目录中的模型文件是否完整，当前文本会保留，您可以检查目录后重新尝试。".repeat(5);
    let mut h = Harness::builder()
        .allow_missing_glyphs()
        .with_size(egui::vec2(420.0, 600.0))
        .build_ui_state(
            move |ui, state: &mut BannerOutcome| {
                theme::apply(ui.ctx());
                *state = alert_banner(
                    ui,
                    AlertBanner {
                        kind: BannerKind::Danger,
                        title: Some("模型缺失"),
                        body: &body,
                        mono_paths: &paths,
                        actions: &[
                            BannerAction {
                                label: "重试",
                                primary: true,
                            },
                            BannerAction {
                                label: "检查目录",
                                primary: false,
                            },
                        ],
                        dismissible: true,
                    },
                );
                assert!(
                    ui.min_rect().max.x <= ui.max_rect().max.x,
                    "提示条撑宽父容器"
                );
            },
            BannerOutcome::None,
        );
    for name in ["重试", "检查目录", "关闭提示"] {
        let r = h.get_by_label(name).rect();
        assert!(r.max.x <= 420.0, "{name}: {r:?}");
    }
    h.get_by_label_contains("model.onnx");
    h.get_by_label("重试").click();
    h.run_steps(1);
    assert_eq!(*h.state(), BannerOutcome::Action(0));
    h.get_by_label("关闭提示").click();
    h.run_steps(1);
    assert_eq!(*h.state(), BannerOutcome::Dismissed);
}

#[test]
fn banner_four_semantics_render() {
    let mut h = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
        theme::apply(ui.ctx());
        for (i, kind) in [
            BannerKind::Success,
            BannerKind::Warning,
            BannerKind::Danger,
            BannerKind::Info,
        ]
        .into_iter()
        .enumerate()
        {
            alert_banner(
                ui,
                AlertBanner {
                    kind,
                    title: None,
                    body: &format!("提示{i}"),
                    mono_paths: &[],
                    actions: &[],
                    dismissible: false,
                },
            );
        }
    });
    h.run();
    for i in 0..4 {
        h.get_by_label(&format!("提示{i}"));
    }
}

#[test]
fn toast_boundaries_replace_and_reset_without_waiting() {
    let start = Instant::now();
    let mut toast = ToastState::default();
    assert!(toast.visible_at(start).is_none());
    toast.show_at(ToastKind::Info, "旧消息", start);
    assert_eq!(toast.visible_at(start), Some("旧消息"));
    assert_eq!(
        toast.visible_at(start + Duration::from_millis(1799)),
        Some("旧消息")
    );
    assert_eq!(toast.visible_at(start + Duration::from_millis(1800)), None);
    toast.show_at(
        ToastKind::Success,
        "新消息",
        start + Duration::from_millis(1700),
    );
    assert_eq!(
        toast.visible_at(start + Duration::from_millis(1800)),
        Some("新消息")
    );
    assert_eq!(toast.visible_at(start + Duration::from_millis(3500)), None);
    toast.show("普通");
    assert_eq!(toast.visible_at(Instant::now()), Some("普通"));
    toast.show_kind(ToastKind::Error, "错误");
    assert_eq!(toast.visible_at(Instant::now()), Some("错误"));
}

#[test]
fn toast_paint_exposes_text_and_only_latest_message() {
    let mut toast = ToastState::default();
    toast.show("旧提示");
    toast.show_kind(ToastKind::Warning, "最新提示");
    let mut h = Harness::builder()
        .allow_missing_glyphs()
        .build_ui(move |ui| {
            theme::apply(ui.ctx());
            toast.paint(ui.ctx());
        });
    h.run_steps(3);
    h.get_by_label("最新提示");
    assert!(h.query_by_label("旧提示").is_none());
    assert!(
        painted_rects(&h.output().shapes)
            .iter()
            .any(|r| r.fill == theme::TEXT_PRIMARY && (r.rect.height() - 36.0).abs() < 0.1)
    );
}

#[test]
fn form_compact_and_wide_modal_label_geometry() {
    for compact in [false, true] {
        let h = Harness::builder()
            .allow_missing_glyphs()
            .with_size(egui::vec2(480.0, 300.0))
            .build_ui(move |ui| {
                theme::apply(ui.ctx());
                form_row_compact(ui, "线程数", Some("帮助说明"), true, compact, |ui| {
                    secondary_button(ui, "字段控件");
                });
            });
        let label = h.get_by_label("线程数").rect();
        let field = h.get_by_label("字段控件").rect();
        if compact {
            assert!(field.min.y >= label.max.y);
        } else {
            assert!(field.min.x - label.min.x >= 108.0);
            assert!(field.min.y < label.max.y);
        }
        h.get_by_label("需重启");
        h.get_by_label("帮助说明");
    }
    let h = Harness::builder()
        .allow_missing_glyphs()
        .with_size(egui::vec2(420.0, 300.0))
        .build_ui(|ui| {
            form_row(ui, "标签", None, false, |ui| {
                ghost_button(ui, "默认窄屏");
            });
        });
    assert!(h.get_by_label("默认窄屏").rect().min.y >= h.get_by_label("标签").rect().max.y);
}

#[test]
fn number_inputs_clamp_and_text_errors_are_accessible() {
    let mut h = Harness::builder().allow_missing_glyphs().build_ui_state(
        |ui, state: &mut (i32, i32, String)| {
            theme::apply(ui.ctx());
            number_input(ui, "历史条数", &mut state.0, 1..=1000);
            number_slider(ui, "线程数", &mut state.1, 0..=16, 0..=256);
            text_input(ui, "模型目录", &mut state.2, Some("不能包含换行"));
        },
        (-20, 200, String::new()),
    );
    h.run();
    assert_eq!(h.state().0, 1);
    assert_eq!(h.state().1, 200);
    h.get_by_label("历史条数");
    h.get_by_label("模型目录");
    h.get_by_label("不能包含换行");
}

#[test]
fn switch_keyboard_disabled_and_numeric_invalid_input() {
    let mut h = Harness::builder().allow_missing_glyphs().build_ui_state(
        |ui, state: &mut (bool, bool, i32)| {
            theme::apply(ui.ctx());
            switch(ui, "键盘开关", &mut state.0);
            ui.add_enabled_ui(false, |ui| {
                switch(ui, "禁用开关", &mut state.1);
            });
            number_input(ui, "数字", &mut state.2, 1..=10);
        },
        (false, false, 99),
    );
    assert_eq!(h.state().2, 10);
    assert!(h.get_by_label("禁用开关").accesskit_node().is_disabled());
    h.key_press(egui::Key::Tab);
    h.run();
    h.key_press(egui::Key::Space);
    h.run();
    assert!(h.state().0);
    h.key_press(egui::Key::Enter);
    h.run();
    assert!(!h.state().0);
    h.get_by_label("禁用开关").click();
    h.run();
    assert!(!h.state().1);
    h.get_by_label("数字").click();
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::A);
    h.event(egui::Event::Text("abc".into()));
    h.key_press(egui::Key::Enter);
    h.run();
    assert!((1..=10).contains(&h.state().2));
}

#[test]
fn switch_track_uses_control_border_when_off_and_primary_when_on() {
    // 关闭态轨道用 BORDER_CONTROL，与白色滑块及表面均有 3:1 边界；开启态保持主色。
    for (initial, expected) in [(false, theme::BORDER_CONTROL), (true, theme::PRIMARY_600)] {
        let mut h = Harness::builder()
            .allow_missing_glyphs()
            .build_ui(move |ui| {
                theme::apply(ui.ctx());
                let mut value = initial;
                switch(ui, "开关", &mut value);
            });
        h.run();
        let tracks: Vec<_> = painted_rects(&h.output().shapes)
            .into_iter()
            .filter(|r| {
                (r.rect.width() - 36.0).abs() < 0.01 && (r.rect.height() - 20.0).abs() < 0.01
            })
            .map(|r| r.fill)
            .filter(|fill| *fill != theme::CANVAS)
            .collect();
        assert_eq!(tracks, vec![expected], "initial={initial}");
        assert!(!tracks.contains(&theme::BORDER_STRONG));
    }
    // 禁用态不跟随开启/关闭变色，保持弱边界 BORDER，明确不可交互。
    let mut h = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
        theme::apply(ui.ctx());
        ui.add_enabled_ui(false, |ui| {
            let mut value = false;
            switch(ui, "禁用开关", &mut value);
        });
    });
    h.run();
    let tracks: Vec<_> = painted_rects(&h.output().shapes)
        .into_iter()
        .filter(|r| (r.rect.width() - 36.0).abs() < 0.01 && (r.rect.height() - 20.0).abs() < 0.01)
        .map(|r| r.fill)
        .filter(|fill| *fill != theme::CANVAS)
        .collect();
    assert_eq!(tracks.len(), 1, "禁用开关应完成绘制: {tracks:?}");
    let track = tracks[0];
    assert_ne!(track, theme::BORDER_CONTROL);
    assert_ne!(track, theme::PRIMARY_600);
    if track.a() == 255 {
        assert_eq!(track, theme::BORDER);
    } else {
        // 禁用 UI 会整体乘以不透明度；按 alpha 还原后应与 BORDER 一致。
        let [r, g, b, a] = track.to_array();
        let normalize = |channel: u8| (f32::from(channel) * 255.0 / f32::from(a)).round() as i32;
        let [er, eg, eb, _] = theme::BORDER.to_array();
        for (actual, want) in [
            (normalize(r), i32::from(er)),
            (normalize(g), i32::from(eg)),
            (normalize(b), i32::from(eb)),
        ] {
            assert!((actual - want).abs() <= 1, "{track:?}");
        }
    }
}

#[test]
fn tooltip_uses_400ms_delay_and_icon_help() {
    let mut h = Harness::builder()
        .allow_missing_glyphs()
        .with_step_dt(0.1)
        .build_ui(|ui| {
            theme::apply(ui.ctx());
            icon_button(ui, "?", "查看帮助");
        });
    assert_eq!(h.ctx.global_style().interaction.tooltip_delay, 0.4);
    h.get_by_label("查看帮助").hover();
    h.run_steps(1);
    assert_eq!(h.get_all_by_label("查看帮助").count(), 1);
    h.run_steps(6);
    assert!(h.get_all_by_label("查看帮助").count() >= 2);
}
