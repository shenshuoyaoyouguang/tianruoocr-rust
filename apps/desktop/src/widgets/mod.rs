//! 语义组件：按钮、状态胶囊、提示条、短提示、键帽与表单。
//!
//! 视觉只读取 `theme`；纯图标按钮的无障碍名称与悬停说明一致。
//! 测试通过独立 `egui_kittest::Harness` 构造组件，不依赖 Desktop。

pub mod banner;
pub mod button;
pub mod form;
pub mod icons;
pub mod kbd;
pub mod pill;
pub mod toast;
pub mod tooltip;

#[allow(unused_imports)] // T03B/T04B/T06B/T07B 消费这些公共入口。
pub use banner::{AlertBanner, BannerAction, BannerKind, BannerOutcome, alert_banner};
#[allow(unused_imports)] // T03B/T07B 消费这些公共入口。
pub use button::{
    ButtonKind, ButtonSize, button, ghost_button, icon_button, primary_button,
    primary_button_enabled, secondary_button, toggle_button,
};
#[allow(unused_imports)] // T07B 消费这些公共入口。
pub use form::{
    Segment, form_row, form_row_compact, number_input, number_slider, segmented, switch, text_input,
};
#[allow(unused_imports)] // T03B 消费键帽。
pub use kbd::kbd;
#[allow(unused_imports)] // T04B 消费胶囊。
pub use pill::{PillState, status_pill};
#[allow(unused_imports)] // T04B/T06B 消费短提示。
pub use toast::{ToastKind, ToastState};
#[allow(unused_imports)] // T03B/T07B 消费统一悬停说明。
pub use tooltip::tooltip;

#[cfg(test)]
mod tests;
