//! 保持原生键盘与无障碍语义的主题按钮。
use crate::theme::*;
use eframe::egui::{self, Response, Stroke, StrokeKind, Ui, Vec2};

/// 按钮用途，危险操作使用红色描边。
#[allow(dead_code)] // T03B/T04B/T07B 消费。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonKind {
    Primary,
    Secondary,
    Ghost,
    Danger,
}
/// 按钮高度分别为 36、32、28 逻辑点。
#[allow(dead_code)] // T03B/T04B/T07B 消费。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonSize {
    Lg,
    Md,
    Sm,
}

/// 绘制语义按钮；继承父级禁用状态，返回原生点击与焦点响应。
#[allow(dead_code)] // T03B/T04B/T07B 消费。
pub fn button(ui: &mut Ui, label: &str, kind: ButtonKind, size: ButtonSize) -> Response {
    button_with_enabled(ui, label, kind, size, true)
}

/// 以显式 enabled 绘制按钮，不依赖 `Ui::disable()` 的整体透明度。
/// 供“按钮在可用时也保持清晰禁用样式”的场景使用（例如设置底栏的保存按钮）。
fn button_with_enabled(
    ui: &mut Ui,
    label: &str,
    kind: ButtonKind,
    size: ButtonSize,
    enabled: bool,
) -> Response {
    let enabled = enabled && ui.is_enabled();
    let height = match size {
        ButtonSize::Lg => BTN_LG,
        ButtonSize::Md => BTN_MD,
        ButtonSize::Sm => BTN_SM,
    };
    let font = egui::TextStyle::Button.resolve(ui.style());
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, TEXT_PRIMARY);
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new((galley.size().x + SPACE_6).max(BTN_MD), height),
        sense,
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    let (fill, border, fg) = if enabled {
        palette(
            kind,
            response.is_pointer_button_down_on(),
            response.hovered(),
        )
    } else {
        (N100, BORDER, TEXT_DISABLED)
    };
    ui.painter().rect_filled(rect, R_SM, fill);
    ui.painter()
        .rect_stroke(rect, R_SM, Stroke::new(1.0, border), StrokeKind::Inside);
    ui.painter()
        .galley_with_override_text_color(rect.center() - galley.size() / 2.0, galley, fg);
    if enabled {
        focus_ring(ui, &response);
    }
    response
}

pub(super) fn palette(
    kind: ButtonKind,
    down: bool,
    hover: bool,
) -> (egui::Color32, egui::Color32, egui::Color32) {
    match kind {
        ButtonKind::Primary => (
            if down {
                PRIMARY_800
            } else if hover {
                PRIMARY_700
            } else {
                PRIMARY_600
            },
            egui::Color32::TRANSPARENT,
            SURFACE,
        ),
        ButtonKind::Secondary => (
            if down || hover { N100 } else { SURFACE },
            // 次要按钮边界使用 BORDER_CONTROL，对白底与画布均达到 3:1 非文本对比度。
            BORDER_CONTROL,
            TEXT_PRIMARY,
        ),
        ButtonKind::Ghost => (
            if down || hover {
                N100
            } else {
                egui::Color32::TRANSPARENT
            },
            egui::Color32::TRANSPARENT,
            TEXT_SECONDARY,
        ),
        ButtonKind::Danger => (
            if down || hover { DANGER_BG } else { SURFACE },
            DANGER_BD,
            DANGER_FG,
        ),
    }
}
/// 键盘焦点双环：先铺表面色间隙环，再绘制深蓝外环；只绘制、不改变控件尺寸与响应。
pub(super) fn focus_ring(ui: &Ui, response: &Response) {
    if response.has_focus() {
        // 间隙环位于控件外侧 2 点处，用表面色隔开控件边界与焦点外环。
        let gap = response.rect.expand(FOCUS_RING_WIDTH);
        ui.painter().rect_stroke(
            gap,
            R_SM,
            Stroke::new(FOCUS_RING_WIDTH, FOCUS_GAP),
            StrokeKind::Middle,
        );
        // 外环位于控件外侧 4 点处，使用 PRIMARY_700，先画间隙环再画外环以保证可见。
        let outer = response.rect.expand(FOCUS_RING_WIDTH * 2.0);
        ui.painter().rect_stroke(
            outer,
            R_SM,
            Stroke::new(FOCUS_RING_WIDTH, FOCUS_RING),
            StrokeKind::Middle,
        );
    }
}
/// 36 点主按钮。
#[allow(dead_code)] // T03B/T07B 消费。
pub fn primary_button(ui: &mut Ui, label: &str) -> Response {
    button(ui, label, ButtonKind::Primary, ButtonSize::Lg)
}
/// 带显式可用状态的 36 点主按钮：禁用时保持完整不透明度的禁用配色与语义，
/// 避免 `add_enabled_ui` 再次叠加 disabled_alpha 导致文字/边框几乎不可见。
pub fn primary_button_enabled(ui: &mut Ui, label: &str, enabled: bool) -> Response {
    button_with_enabled(ui, label, ButtonKind::Primary, ButtonSize::Lg, enabled)
}
/// 32 点次要按钮。
#[allow(dead_code)] // T03B/T07B 消费。
pub fn secondary_button(ui: &mut Ui, label: &str) -> Response {
    button(ui, label, ButtonKind::Secondary, ButtonSize::Md)
}
/// 32 点无边框按钮。
#[allow(dead_code)] // T03B/T06B/T07B 消费。
pub fn ghost_button(ui: &mut Ui, label: &str) -> Response {
    button(ui, label, ButtonKind::Ghost, ButtonSize::Md)
}
/// 点击或键盘激活后反转选中值，响应带有可读取的选中状态。
#[allow(dead_code)] // T03B 消费。
pub fn toggle_button(ui: &mut Ui, label: &str, selected: &mut bool) -> Response {
    let mut response =
        ui.add(egui::Button::selectable(*selected, label).min_size(Vec2::splat(BTN_MD)));
    if response.clicked() {
        *selected = !*selected;
        response.mark_changed();
    }
    focus_ring(ui, &response);
    response
}
/// 32×32 图标热区；无障碍名称与 400ms 悬停说明均为 tooltip。
#[allow(dead_code)] // T03B/T04B/T06B/T07B 消费。
pub fn icon_button(ui: &mut Ui, glyph: &str, tooltip: &str) -> Response {
    let response = button(ui, glyph, ButtonKind::Ghost, ButtonSize::Md);
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), tooltip));
    focus_ring(ui, &response);
    super::tooltip::tooltip(response, tooltip)
}
