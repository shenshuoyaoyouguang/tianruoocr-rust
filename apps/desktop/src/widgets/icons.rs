//! 不依赖外部字体文件的内置文字图标。
/// 关闭符号，调用方仍须传入无障碍名称。
#[allow(dead_code)] // T03B/T04B/T07B 消费。
pub const CLOSE: &str = "×";
/// 四种提示使用的辅助图形。
pub(crate) const INFO: &str = "i";
pub(crate) const SUCCESS: &str = "✓";
pub(crate) const WARNING: &str = "!";
pub(crate) const ERROR: &str = "×";
