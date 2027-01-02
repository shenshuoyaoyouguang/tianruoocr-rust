//! 设计令牌与全局浅色样式，来源：UI_DESIGN.md §3、§7.2。
//!
//! 尺寸、字号和行高均为逻辑点，由 egui 按屏幕缩放统一换算。
//! 修改令牌时须同步核对本模块的颜色、几何、阴影及 WCAG 对比度测试。
//! TEXT_TERTIARY 调深为 #5F6F85，在 SURFACE、CANVAS、N25、N100 上均达到 4.5:1；
//! TEXT_DISABLED 调深为 #7C8BA1；新增 BORDER_CONTROL(#7C8BA1) 作为输入框、次要按钮
//! 与 Switch 关轨的控件边界色，对 SURFACE 3.46:1、对 CANVAS 3.23:1；
//! FOCUS_RING 改用 PRIMARY_700(#1D4ED8)，并配合 FOCUS_GAP 组成双环焦点指示。
//! DANGER_FG 以 §7.2 的 #B91B1C 为准，见 CONTRACTS.md 的 2027-01-01 批准记录。
//!
//! 参考代码外的令牌：OVERLAY_DIM、MODAL_DIM、MATCH_BG、MATCH_CURRENT_BG、
//! MATCH_CURRENT_BORDER、BORDER_CONTROL、FOCUS_RING/FOCUS_GAP/FOCUS_RING_WIDTH、
//! SPACE_1/2/3/4/5/6/8、
//! BTN_LG/MD/SM、PRIMARY_400、INFO_FG/BG/BD/SOLID、DANGER_DETAIL_FG/TITLE_FG、DIVIDER。
//! egui 的 TextStyles 只保存字号和字体，不能单独保存行高；
//! style_editor() 为 15 点，消费方用 RichText::line_height 或 TextFormat::line_height
//! 配合 EDITOR_LINE_H=26；style_dialog_title() 和 Heading 均为 17 点，
//! 分别配合 DIALOG_TITLE_LINE_H=24、HEADING_LINE_H=24，避免改变普通正文的行距。
//! 字体沿用 eframe 的 default_fonts 和 system_fonts，不内嵌字体文件。

use eframe::egui::{
    self, Color32, CornerRadius, FontFamily, FontId, Margin, Shadow, Stroke, TextStyle, Vec2,
};

/// 品牌选中浅底色。
pub const PRIMARY_50: Color32 = Color32::from_rgb(0xEF, 0xF6, 0xFF);
/// 品牌选中边框与进度轨道底色。
pub const PRIMARY_100: Color32 = Color32::from_rgb(0xDB, 0xEA, 0xFE);
/// 品牌浅描边。
pub const PRIMARY_200: Color32 = Color32::from_rgb(0xBF, 0xDB, 0xFE);
/// 品牌浅色点缀（信息提示图标）；焦点外环已改用 PRIMARY_700。
#[allow(dead_code)] // 供 toast 图标与后续图形点缀消费。
pub const PRIMARY_300: Color32 = Color32::from_rgb(0x93, 0xC5, 0xFD);
/// 留给可选深色主题的图标色；v1 不提供切换入口。
#[allow(dead_code)] // T01：公共令牌供后续 UI 任务消费，当前启动样式尚未使用。
pub const PRIMARY_400: Color32 = Color32::from_rgb(0x60, 0xA5, 0xFA);
/// 品牌图形点缀色，仅供图形使用。
#[allow(dead_code)] // T01：公共令牌供后续 UI 任务消费，当前启动样式尚未使用。
pub const PRIMARY_500: Color32 = Color32::from_rgb(0x3B, 0x82, 0xF6);
/// 主按钮、链接与开启状态的主色。
pub const PRIMARY_600: Color32 = Color32::from_rgb(0x25, 0x63, 0xEB);
/// 主按钮悬停与选中文字色。
pub const PRIMARY_700: Color32 = Color32::from_rgb(0x1D, 0x4E, 0xD8);
/// 主按钮按下与信息提示前景色。
#[allow(dead_code)] // T01：公共令牌供后续 UI 任务消费，当前启动样式尚未使用。
pub const PRIMARY_800: Color32 = Color32::from_rgb(0x1E, 0x40, 0xAF);

/// 卡片、输入框、头部与模态底色。
pub const SURFACE: Color32 = Color32::from_rgb(0xFF, 0xFF, 0xFF);
/// 查找栏与弹层底栏底色。
pub const N25: Color32 = Color32::from_rgb(0xF8, 0xFA, 0xFC);
/// 主窗口底色。
pub const CANVAS: Color32 = Color32::from_rgb(0xF5, 0xF7, 0xFA);
/// 控件悬停与弱底色。
pub const N100: Color32 = Color32::from_rgb(0xF1, 0xF5, 0xF9);
/// 卡片描边与区块分割线。
pub const BORDER: Color32 = Color32::from_rgb(0xE2, 0xE8, 0xF0);
/// 卡片内的次级描边（弱分割、装饰性边界），不用于交互控件轮廓。
#[allow(dead_code)] // 保留设计令牌，供弱描边与分区使用；交互控件边界改用 BORDER_CONTROL。
pub const BORDER_STRONG: Color32 = Color32::from_rgb(0xCB, 0xD5, 0xE1);
/// 控件边界色：输入框、次要按钮与 Switch 关轨；对 SURFACE 3.46:1、对 CANVAS 3.23:1。
pub const BORDER_CONTROL: Color32 = Color32::from_rgb(0x7C, 0x8B, 0xA1);
/// 禁用态与占位文字色，不用于普通说明（禁用内容不受 4.5:1 约束）。
pub const TEXT_DISABLED: Color32 = Color32::from_rgb(0x7C, 0x8B, 0xA1);
/// 辅助说明文字色，在 SURFACE、CANVAS、N25、N100 上均达到 4.5:1。
pub const TEXT_TERTIARY: Color32 = Color32::from_rgb(0x5F, 0x6F, 0x85);
/// 次要文字色。
#[allow(dead_code)] // T01：公共令牌供后续 UI 任务消费，当前启动样式尚未使用。
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(0x47, 0x55, 0x69);
/// 正文、标题与 Toast 底色。
pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(0x0F, 0x17, 0x2A);

/// 成功提示前景。
#[allow(dead_code)] // T01：公共令牌供后续 UI 任务消费，当前启动样式尚未使用。
pub const SUCCESS_FG: Color32 = Color32::from_rgb(0x15, 0x80, 0x3D);
/// 成功提示底色。
#[allow(dead_code)] // T01：公共令牌供后续 UI 任务消费，当前启动样式尚未使用。
pub const SUCCESS_BG: Color32 = Color32::from_rgb(0xF0, 0xFD, 0xF4);
/// 成功提示描边。
#[allow(dead_code)] // T01：公共令牌供后续 UI 任务消费，当前启动样式尚未使用。
pub const SUCCESS_BD: Color32 = Color32::from_rgb(0xBB, 0xF7, 0xD0);
/// 成功提示实心色。
#[allow(dead_code)] // T01：公共令牌供后续 UI 任务消费，当前启动样式尚未使用。
pub const SUCCESS_SOLID: Color32 = Color32::from_rgb(0x16, 0xA3, 0x4A);
/// 警告提示前景。
pub const WARN_FG: Color32 = Color32::from_rgb(0xB4, 0x53, 0x09);
/// 警告提示底色。
#[allow(dead_code)] // T01：公共令牌供后续 UI 任务消费，当前启动样式尚未使用。
pub const WARN_BG: Color32 = Color32::from_rgb(0xFF, 0xFB, 0xEB);
/// 警告提示描边。
#[allow(dead_code)] // T01：公共令牌供后续 UI 任务消费，当前启动样式尚未使用。
pub const WARN_BD: Color32 = Color32::from_rgb(0xFD, 0xE6, 0x8A);
/// 警告提示实心色。
#[allow(dead_code)] // T01：公共令牌供后续 UI 任务消费，当前启动样式尚未使用。
pub const WARN_SOLID: Color32 = Color32::from_rgb(0xD9, 0x77, 0x06);
/// 错误提示前景，以参考实现 §7.2 为准。
pub const DANGER_FG: Color32 = Color32::from_rgb(0xB9, 0x1B, 0x1C);
/// 错误提示底色。
#[allow(dead_code)] // T01：公共令牌供后续 UI 任务消费，当前启动样式尚未使用。
pub const DANGER_BG: Color32 = Color32::from_rgb(0xFE, 0xF2, 0xF2);
/// 错误提示描边。
#[allow(dead_code)] // T01：公共令牌供后续 UI 任务消费，当前启动样式尚未使用。
pub const DANGER_BD: Color32 = Color32::from_rgb(0xFE, 0xCA, 0xCA);
/// 危险操作实心色。
#[allow(dead_code)] // T01：公共令牌供后续 UI 任务消费，当前启动样式尚未使用。
pub const DANGER_SOLID: Color32 = Color32::from_rgb(0xDC, 0x26, 0x26);
/// 错误说明文字使用的深红色。
#[allow(dead_code)] // T01：公共令牌供后续 UI 任务消费，当前启动样式尚未使用。
pub const DANGER_DETAIL_FG: Color32 = Color32::from_rgb(0x99, 0x1B, 0x1B);
/// 错误标题使用的深红色。
#[allow(dead_code)] // T01：公共令牌供后续 UI 任务消费，当前启动样式尚未使用。
pub const DANGER_TITLE_FG: Color32 = Color32::from_rgb(0x7F, 0x1D, 0x1D);
/// 信息提示前景。
#[allow(dead_code)] // T01：公共令牌供后续 UI 任务消费，当前启动样式尚未使用。
pub const INFO_FG: Color32 = PRIMARY_800;
/// 信息提示底色。
#[allow(dead_code)] // T01：公共令牌供后续 UI 任务消费，当前启动样式尚未使用。
pub const INFO_BG: Color32 = PRIMARY_50;
/// 信息提示描边。
#[allow(dead_code)] // T01：公共令牌供后续 UI 任务消费，当前启动样式尚未使用。
pub const INFO_BD: Color32 = PRIMARY_200;
/// 信息提示实心色。
#[allow(dead_code)] // T01：公共令牌供后续 UI 任务消费，当前启动样式尚未使用。
pub const INFO_SOLID: Color32 = PRIMARY_600;
/// 框选遮罩：rgba(15,23,42,.55)，透明度按 8 位取整为 140。
#[allow(dead_code)] // T01：公共令牌供后续 UI 任务消费，当前启动样式尚未使用。
pub const OVERLAY_DIM: Color32 = Color32::from_rgba_unmultiplied_const(15, 23, 42, 140);
/// 模态遮罩：rgba(15,23,42,.32)，透明度按 8 位取整为 82。
#[allow(dead_code)] // T01：公共令牌供后续 UI 任务消费，当前启动样式尚未使用。
pub const MODAL_DIM: Color32 = Color32::from_rgba_unmultiplied_const(15, 23, 42, 82);
/// 普通查找命中底色。
#[allow(dead_code)] // T01：公共令牌供后续 UI 任务消费，当前启动样式尚未使用。
pub const MATCH_BG: Color32 = Color32::from_rgb(0xFD, 0xE6, 0x8A);
/// 当前查找命中底色。
#[allow(dead_code)] // T01：公共令牌供后续 UI 任务消费，当前启动样式尚未使用。
pub const MATCH_CURRENT_BG: Color32 = Color32::from_rgb(0xFC, 0xD3, 0x4D);
/// 当前查找命中的内描边。
#[allow(dead_code)] // T01：公共令牌供后续 UI 任务消费，当前启动样式尚未使用。
pub const MATCH_CURRENT_BORDER: Color32 = Color32::from_rgb(0xF5, 0x9E, 0x0B);
/// 焦点外环颜色：使用 PRIMARY_700 深蓝，对 SURFACE 6.70:1、对 CANVAS 6.24:1。
pub const FOCUS_RING: Color32 = PRIMARY_700;
/// 焦点间隙环颜色：与表面同色，绘制在控件外侧 2 点处，在控件与外环之间形成净空。
pub const FOCUS_GAP: Color32 = SURFACE;
/// 焦点环宽度：间隙环与外环均为 2 点。
pub const FOCUS_RING_WIDTH: f32 = 2.0;
/// 卡片内部细分割线。
#[allow(dead_code)] // T01：公共令牌供后续 UI 任务消费，当前启动样式尚未使用。
pub const DIVIDER: Color32 = Color32::from_rgb(0xEE, 0xF2, 0xF7);

/// 小圆角，适用于键帽。
#[allow(dead_code)] // T01：公共令牌供后续 UI 任务消费，当前启动样式尚未使用。
pub const R_XS: u8 = 4;
/// 按钮与输入框圆角。
pub const R_SM: u8 = 6;
/// 卡片、Toast 与抽屉圆角。
pub const R_MD: u8 = 8;
/// 模态圆角。
pub const R_LG: u8 = 12;
/// 一级间距。
#[allow(dead_code)] // T01：公共令牌供后续 UI 任务消费，当前启动样式尚未使用。
pub const SPACE_1: f32 = 4.0;
/// 二级间距。
pub const SPACE_2: f32 = 8.0;
/// 三级间距。
pub const SPACE_3: f32 = 12.0;
/// 四级间距。
#[allow(dead_code)] // T01：公共令牌供后续 UI 任务消费，当前启动样式尚未使用。
pub const SPACE_4: f32 = 16.0;
/// 编辑区左右留白。
#[allow(dead_code)] // T01：公共令牌供后续 UI 任务消费，当前启动样式尚未使用。
pub const SPACE_5: f32 = 20.0;
/// 模态左右留白。
#[allow(dead_code)] // T01：公共令牌供后续 UI 任务消费，当前启动样式尚未使用。
pub const SPACE_6: f32 = 24.0;
/// 页面级留白。
#[allow(dead_code)] // T01：公共令牌供后续 UI 任务消费，当前启动样式尚未使用。
pub const SPACE_8: f32 = 32.0;
/// 大按钮高度。
#[allow(dead_code)] // T01：公共令牌供后续 UI 任务消费，当前启动样式尚未使用。
pub const BTN_LG: f32 = 36.0;
/// 默认按钮与输入框高度。
pub const BTN_MD: f32 = 32.0;
/// 小按钮高度。
#[allow(dead_code)] // T01：公共令牌供后续 UI 任务消费，当前启动样式尚未使用。
pub const BTN_SM: f32 = 28.0;

/// 编辑卡片与抽屉阴影。
#[allow(dead_code)] // T01：公共令牌供后续 UI 任务消费，当前启动样式尚未使用。
pub const SHADOW_CARD: Shadow = Shadow {
    offset: [0, 1],
    blur: 2,
    spread: 0,
    color: Color32::from_black_alpha(10),
};
/// Toast 与尺寸标签阴影。
pub const SHADOW_TOAST: Shadow = Shadow {
    offset: [0, 10],
    blur: 30,
    spread: 0,
    color: Color32::from_black_alpha(56),
};
/// 模态阴影，按设计允许的单层近似。
pub const SHADOW_DIALOG: Shadow = Shadow {
    offset: [0, 12],
    blur: 32,
    spread: 0,
    color: Color32::from_black_alpha(46),
};
/// 主窗口默认客户区尺寸。
pub const WINDOW_DEFAULT: [f32; 2] = [720.0, 520.0];
/// 主窗口最小客户区尺寸。
pub const WINDOW_MIN: [f32; 2] = [420.0, 360.0];
/// 默认模态宽度。
#[allow(dead_code)] // T01：公共令牌供后续 UI 任务消费，当前启动样式尚未使用。
pub const MODAL_WIDTH: f32 = 480.0;
/// 默认历史抽屉宽度。
#[allow(dead_code)] // T01：公共令牌供后续 UI 任务消费，当前启动样式尚未使用。
pub const DRAWER_WIDTH: f32 = 288.0;
/// 头部栏高度。
#[allow(dead_code)] // T01：公共令牌供后续 UI 任务消费，当前启动样式尚未使用。
pub const HEADER_H: f32 = 48.0;
/// 编辑正文行高，供 RichText::line_height 或 TextFormat::line_height 使用。
#[allow(dead_code)] // T01：公共令牌供后续 UI 任务消费，当前启动样式尚未使用。
pub const EDITOR_LINE_H: f32 = 26.0;
/// 模态标题行高，消费方法同编辑正文。
#[allow(dead_code)] // T01：公共令牌供后续 UI 任务消费，当前启动样式尚未使用。
pub const DIALOG_TITLE_LINE_H: f32 = 24.0;
/// 全局 Heading 行高，消费方法同编辑正文。
#[allow(dead_code)] // T01：公共令牌供后续 UI 任务消费，当前启动样式尚未使用。
pub const HEADING_LINE_H: f32 = DIALOG_TITLE_LINE_H;

/// 识别正文样式：15 点字号，配合 EDITOR_LINE_H 使用。
pub fn style_editor() -> TextStyle {
    TextStyle::Name("Editor".into())
}

/// 模态标题样式：17 点字号，配合 DIALOG_TITLE_LINE_H 使用。
pub fn style_dialog_title() -> TextStyle {
    TextStyle::Name("DialogTitle".into())
}

/// 快捷键键帽字体：沿用 Small 样式减 1 点的字号，并使用等宽字体。
pub fn font_kbd(style: &egui::Style) -> FontId {
    FontId::monospace(TextStyle::Small.resolve(style).size - 1.0)
}

/// 在原生窗口创建闭包中注入浅色主题；重复调用不会累积修改。
pub fn apply(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Light);
    let mut v = egui::Visuals::light();
    v.weak_text_color = Some(TEXT_TERTIARY);
    v.panel_fill = CANVAS;
    v.window_fill = SURFACE;
    v.extreme_bg_color = SURFACE;
    v.faint_bg_color = N25;
    v.window_stroke = Stroke::new(1.0, BORDER);
    v.window_corner_radius = CornerRadius::same(R_LG);
    v.window_shadow = SHADOW_DIALOG;
    v.popup_shadow = SHADOW_TOAST;
    v.menu_corner_radius = CornerRadius::same(R_MD);
    v.selection.bg_fill = PRIMARY_100;
    v.selection.stroke = Stroke::new(1.0, PRIMARY_600);
    v.hyperlink_color = PRIMARY_600;
    v.warn_fg_color = WARN_FG;
    v.error_fg_color = DANGER_FG;

    let w = &mut v.widgets;
    w.noninteractive.bg_fill = SURFACE;
    w.noninteractive.weak_bg_fill = SURFACE;
    w.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
    w.noninteractive.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
    w.noninteractive.corner_radius = CornerRadius::same(R_SM);
    w.inactive.bg_fill = N100;
    w.inactive.weak_bg_fill = SURFACE;
    w.inactive.bg_stroke = Stroke::new(1.0, BORDER_CONTROL);
    w.inactive.fg_stroke = Stroke::new(1.5, TEXT_PRIMARY);
    w.inactive.corner_radius = CornerRadius::same(R_SM);
    w.inactive.expansion = 0.0;
    w.hovered.bg_fill = N100;
    w.hovered.weak_bg_fill = N25;
    w.hovered.bg_stroke = Stroke::new(1.0, TEXT_TERTIARY);
    w.hovered.fg_stroke = Stroke::new(1.5, TEXT_PRIMARY);
    w.hovered.corner_radius = CornerRadius::same(R_SM);
    w.hovered.expansion = 0.0;
    w.active.bg_fill = N100;
    w.active.weak_bg_fill = N100;
    w.active.bg_stroke = Stroke::new(1.0, PRIMARY_600);
    w.active.fg_stroke = Stroke::new(1.5, TEXT_PRIMARY);
    w.active.corner_radius = CornerRadius::same(R_SM);
    w.active.expansion = 0.0;
    w.open.bg_fill = PRIMARY_50;
    w.open.weak_bg_fill = PRIMARY_50;
    w.open.bg_stroke = Stroke::new(1.0, PRIMARY_200);
    w.open.fg_stroke = Stroke::new(1.5, PRIMARY_700);
    w.open.corner_radius = CornerRadius::same(R_SM);
    ctx.set_visuals(v);

    ctx.global_style_mut(|s| {
        s.spacing.item_spacing = Vec2::splat(SPACE_2);
        s.spacing.button_padding = Vec2::new(SPACE_3, SPACE_3 / 2.0);
        s.spacing.interact_size = Vec2::splat(BTN_MD);
        s.spacing.window_margin = Margin::same(16);
        s.spacing.menu_margin = Margin::same(6);
        s.spacing.slider_width = 180.0;
        s.spacing.tooltip_width = 280.0;
        s.text_styles = [
            (
                TextStyle::Small,
                FontId::new(12.0, FontFamily::Proportional),
            ),
            (TextStyle::Body, FontId::new(13.0, FontFamily::Proportional)),
            (
                TextStyle::Button,
                FontId::new(13.0, FontFamily::Proportional),
            ),
            (
                TextStyle::Heading,
                FontId::new(17.0, FontFamily::Proportional),
            ),
            (
                TextStyle::Monospace,
                FontId::new(12.0, FontFamily::Monospace),
            ),
            (style_editor(), FontId::new(15.0, FontFamily::Proportional)),
            (
                style_dialog_title(),
                FontId::new(17.0, FontFamily::Proportional),
            ),
        ]
        .into();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_matches_approved_design_tokens() {
        let colors = [
            (PRIMARY_50, [239, 246, 255]),
            (PRIMARY_100, [219, 234, 254]),
            (PRIMARY_200, [191, 219, 254]),
            (PRIMARY_300, [147, 197, 253]),
            (PRIMARY_400, [96, 165, 250]),
            (PRIMARY_500, [59, 130, 246]),
            (PRIMARY_600, [37, 99, 235]),
            (PRIMARY_700, [29, 78, 216]),
            (PRIMARY_800, [30, 64, 175]),
            (SURFACE, [255, 255, 255]),
            (N25, [248, 250, 252]),
            (CANVAS, [245, 247, 250]),
            (N100, [241, 245, 249]),
            (BORDER, [226, 232, 240]),
            (BORDER_STRONG, [203, 213, 225]),
            (BORDER_CONTROL, [124, 139, 161]),
            (TEXT_DISABLED, [124, 139, 161]),
            (TEXT_TERTIARY, [95, 111, 133]),
            (TEXT_SECONDARY, [71, 85, 105]),
            (TEXT_PRIMARY, [15, 23, 42]),
            (SUCCESS_FG, [21, 128, 61]),
            (SUCCESS_BG, [240, 253, 244]),
            (SUCCESS_BD, [187, 247, 208]),
            (SUCCESS_SOLID, [22, 163, 74]),
            (WARN_FG, [180, 83, 9]),
            (WARN_BG, [255, 251, 235]),
            (WARN_BD, [253, 230, 138]),
            (WARN_SOLID, [217, 119, 6]),
            (DANGER_FG, [185, 27, 28]),
            (DANGER_BG, [254, 242, 242]),
            (DANGER_BD, [254, 202, 202]),
            (DANGER_SOLID, [220, 38, 38]),
            (DANGER_DETAIL_FG, [153, 27, 27]),
            (DANGER_TITLE_FG, [127, 29, 29]),
            (INFO_FG, [30, 64, 175]),
            (INFO_BG, [239, 246, 255]),
            (INFO_BD, [191, 219, 254]),
            (INFO_SOLID, [37, 99, 235]),
            (MATCH_BG, [253, 230, 138]),
            (MATCH_CURRENT_BG, [252, 211, 77]),
            (MATCH_CURRENT_BORDER, [245, 158, 11]),
            (FOCUS_RING, [29, 78, 216]),
            (FOCUS_GAP, [255, 255, 255]),
            (DIVIDER, [238, 242, 247]),
        ];
        for (color, [r, g, b]) in colors {
            assert_eq!(color.to_array(), [r, g, b, 255]);
        }
        assert_eq!(
            OVERLAY_DIM,
            egui::Color32::from_rgba_unmultiplied(15, 23, 42, 140)
        );
        assert_eq!(
            MODAL_DIM,
            egui::Color32::from_rgba_unmultiplied(15, 23, 42, 82)
        );
    }

    #[test]
    fn geometry_and_shadows_match_logical_point_specification() {
        assert_eq!(WINDOW_DEFAULT, [720.0, 520.0]);
        assert_eq!(WINDOW_MIN, [420.0, 360.0]);
        assert_eq!((MODAL_WIDTH, DRAWER_WIDTH, HEADER_H), (480.0, 288.0, 48.0));
        assert_eq!((R_XS, R_SM, R_MD, R_LG), (4, 6, 8, 12));
        assert_eq!(
            [
                SPACE_1, SPACE_2, SPACE_3, SPACE_4, SPACE_5, SPACE_6, SPACE_8
            ],
            [4.0, 8.0, 12.0, 16.0, 20.0, 24.0, 32.0]
        );
        assert_eq!((BTN_LG, BTN_MD, BTN_SM), (36.0, 32.0, 28.0));
        assert_eq!(FOCUS_RING_WIDTH, 2.0);
        assert_eq!(
            (EDITOR_LINE_H, DIALOG_TITLE_LINE_H, HEADING_LINE_H),
            (26.0, 24.0, 24.0)
        );
        for (shadow, offset, blur, alpha) in [
            (SHADOW_CARD, [0, 1], 2, 10),
            (SHADOW_TOAST, [0, 10], 30, 56),
            (SHADOW_DIALOG, [0, 12], 32, 46),
        ] {
            assert_eq!(shadow.offset, offset);
            assert_eq!(shadow.blur, blur);
            assert_eq!(shadow.spread, 0);
            assert_eq!(shadow.color, egui::Color32::from_black_alpha(alpha));
        }
    }

    fn relative_luminance(color: egui::Color32) -> f64 {
        let [r, g, b, a] = color.to_array();
        assert_eq!(a, 255, "对比度测试仅接受不透明颜色");
        let linear = |channel: u8| {
            let srgb = f64::from(channel) / 255.0;
            if srgb <= 0.04045 {
                srgb / 12.92
            } else {
                ((srgb + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
    }

    fn contrast_ratio(first: egui::Color32, second: egui::Color32) -> f64 {
        let first = relative_luminance(first);
        let second = relative_luminance(second);
        (first.max(second) + 0.05) / (first.min(second) + 0.05)
    }

    #[test]
    fn wcag_formula_matches_reference_black_white_and_srgb_branches() {
        assert_eq!(
            contrast_ratio(egui::Color32::BLACK, egui::Color32::WHITE),
            21.0
        );
        assert_eq!(contrast_ratio(SURFACE, SURFACE), 1.0);
        assert!((relative_luminance(egui::Color32::from_gray(10)) - 0.0030352698).abs() < 1e-9);
        assert!((relative_luminance(egui::Color32::from_gray(11)) - 0.0033465358).abs() < 1e-9);
    }

    #[test]
    fn text_and_primary_button_meet_wcag_aa_contrast() {
        for foreground in [TEXT_PRIMARY, TEXT_SECONDARY, TEXT_TERTIARY] {
            for background in [SURFACE, CANVAS, N25, N100] {
                let ratio = contrast_ratio(foreground, background);
                assert!(ratio >= 4.5, "{foreground:?}/{background:?}: {ratio}");
            }
        }
        assert!(contrast_ratio(PRIMARY_600, SURFACE) >= 4.5);
        // PRIMARY_500 仅用于图形点缀，不作为普通字号文字。
        assert!(contrast_ratio(PRIMARY_500, SURFACE) >= 3.0);
    }

    #[test]
    fn control_borders_and_focus_ring_meet_wcag_non_text_contrast() {
        // 输入框、次要按钮与 Switch 关轨的边界在两种主要底色上均达到 3:1。
        for background in [SURFACE, CANVAS] {
            let border = contrast_ratio(BORDER_CONTROL, background);
            assert!(border >= 3.0, "BORDER_CONTROL/{background:?}: {border}");
            let ring = contrast_ratio(FOCUS_RING, background);
            assert!(ring >= 3.0, "FOCUS_RING/{background:?}: {ring}");
        }
        // 焦点外环在所有浅色底上都应清晰可辨。
        for background in [N25, N100] {
            let ring = contrast_ratio(FOCUS_RING, background);
            assert!(ring >= 3.0, "FOCUS_RING/{background:?}: {ring}");
        }
        // 焦点间隙环必须与表面同色，才能在控件与深蓝外环之间留出净空。
        assert_eq!(FOCUS_GAP, SURFACE);
    }

    #[test]
    fn apply_sets_light_visuals_spacing_and_named_text_styles() {
        let ctx = egui::Context::default();
        ctx.set_theme(egui::Theme::Dark);
        apply(&ctx);
        let style = ctx.global_style();
        assert_eq!(ctx.theme(), egui::Theme::Light);
        assert!(!style.visuals.dark_mode);
        assert_eq!(style.visuals.panel_fill.to_array(), [245, 247, 250, 255]);
        assert_eq!(style.spacing.interact_size, egui::vec2(32.0, 32.0));
        assert_eq!(style.spacing.item_spacing, egui::vec2(8.0, 8.0));
        for (name, size) in [("Editor", 15.0), ("DialogTitle", 17.0)] {
            let font = &style.text_styles[&egui::TextStyle::Name(name.into())];
            assert_eq!(font.size, size);
            assert_eq!(font.family, egui::FontFamily::Proportional);
        }
        assert_eq!(style.text_styles[&egui::TextStyle::Heading].size, 17.0);
        assert_eq!(style.text_styles[&style_editor()].size, 15.0);
        assert_eq!(style.text_styles[&style_dialog_title()].size, 17.0);
        assert_eq!(font_kbd(&style).size, 11.0);
        assert_eq!(font_kbd(&style).family, FontFamily::Monospace);
    }

    #[test]
    fn apply_sets_all_widget_interaction_states() {
        let ctx = egui::Context::default();
        apply(&ctx);
        let style = ctx.global_style();
        let visuals = &style.visuals;
        assert_eq!(visuals.panel_fill, CANVAS);
        assert_eq!(visuals.window_fill, SURFACE);
        assert_eq!(visuals.window_shadow, SHADOW_DIALOG);
        assert_eq!(visuals.popup_shadow, SHADOW_TOAST);
        assert_eq!(visuals.selection.bg_fill, PRIMARY_100);
        assert_eq!(visuals.selection.stroke.color, PRIMARY_600);
        assert_eq!(visuals.hyperlink_color, PRIMARY_600);
        assert_eq!(visuals.warn_fg_color, WARN_FG);
        assert_eq!(visuals.error_fg_color, DANGER_FG);
        for (widget, background, weak, border, foreground) in [
            (
                &visuals.widgets.noninteractive,
                SURFACE,
                SURFACE,
                BORDER,
                TEXT_PRIMARY,
            ),
            (
                &visuals.widgets.inactive,
                N100,
                SURFACE,
                BORDER_CONTROL,
                TEXT_PRIMARY,
            ),
            (
                &visuals.widgets.hovered,
                N100,
                N25,
                TEXT_TERTIARY,
                TEXT_PRIMARY,
            ),
            (
                &visuals.widgets.active,
                N100,
                N100,
                PRIMARY_600,
                TEXT_PRIMARY,
            ),
            (
                &visuals.widgets.open,
                PRIMARY_50,
                PRIMARY_50,
                PRIMARY_200,
                PRIMARY_700,
            ),
        ] {
            assert_eq!(widget.bg_fill, background);
            assert_eq!(widget.weak_bg_fill, weak);
            assert_eq!(widget.bg_stroke.color, border);
            assert_eq!(widget.fg_stroke.color, foreground);
            assert_eq!(widget.corner_radius, egui::CornerRadius::same(6));
        }
    }

    #[test]
    fn apply_is_idempotent() {
        let ctx = egui::Context::default();
        apply(&ctx);
        let first = ctx.global_style();
        apply(&ctx);
        assert_eq!(first, ctx.global_style());
    }

    fn show_named_styles(ui: &mut egui::Ui, text: &mut String) {
        // 实际解析并绘制命名样式，缺失时应与编辑器消费方一样直接失败。
        let label = ui.label("识别正文");
        ui.add(egui::TextEdit::multiline(text).font(style_editor()))
            .labelled_by(label.id);
        ui.label(egui::RichText::new("对话框标题").text_style(style_dialog_title()));
        assert_eq!(style_editor().resolve(ui.style()).size, 15.0);
        assert_eq!(style_dialog_title().resolve(ui.style()).size, 17.0);
        assert_eq!(ui.ctx().theme(), egui::Theme::Light);
        assert!(!ui.visuals().dark_mode);
        assert_eq!(ui.visuals().panel_fill, CANVAS);
        assert_eq!(ui.visuals().window_fill, SURFACE);
        assert_eq!(ui.visuals().window_shadow, SHADOW_DIALOG);
        assert_eq!(ui.spacing().interact_size, Vec2::splat(BTN_MD));
    }

    #[test]
    fn apply_keeps_named_styles_and_light_visuals_across_frames() {
        for initial_theme in [egui::Theme::Dark, egui::Theme::Light] {
            let ctx = egui::Context::default();
            ctx.set_theme(initial_theme);
            ctx.set_missing_glyph_policy(egui::MissingGlyphPolicy::Tofu);
            apply(&ctx);
            let mut text = "识别正文".to_owned();
            // 系统主题随输入变化时，应用锁定的浅色主题仍须保持。
            for system_theme in [Some(egui::Theme::Dark), Some(egui::Theme::Light), None] {
                let input = egui::RawInput {
                    system_theme,
                    ..Default::default()
                };
                let mut output = ctx.run_ui(input, |ui| show_named_styles(ui, &mut text));
                // 此测试只核对布局与样式，不上传文字纹理。
                output.textures_delta.clear();
            }
        }
    }

    #[derive(Default)]
    struct NamedStylesApp {
        frames: usize,
        text: String,
    }

    impl eframe::App for NamedStylesApp {
        fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
            show_named_styles(ui, &mut self.text);
            self.frames += 1;
        }
    }

    #[test]
    fn apply_in_eframe_creation_keeps_named_styles_on_later_frames() {
        use egui_kittest::kittest::Queryable;

        let mut harness = egui_kittest::Harness::builder()
            .allow_missing_glyphs()
            // kittest 会在创建闭包之后重新选择主题，须与应用的浅色启动一致。
            .with_theme(egui::Theme::Light)
            .build_eframe(|cc| {
                apply(&cc.egui_ctx);
                NamedStylesApp::default()
            });
        let initial_frames = harness.state().frames;
        harness.run_steps(3);
        assert!(harness.state().frames >= initial_frames + 3);
        harness.get_by_label("对话框标题");
    }

    #[test]
    fn apply_preserves_inactive_dark_style() {
        let ctx = egui::Context::default();
        let dark_style = ctx.style_of(egui::Theme::Dark);
        apply(&ctx);
        assert_eq!(ctx.style_of(egui::Theme::Dark), dark_style);
        assert!(!dark_style.text_styles.contains_key(&style_editor()));
        assert!(!dark_style.text_styles.contains_key(&style_dialog_title()));
    }
}
