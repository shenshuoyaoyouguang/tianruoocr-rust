mod actions;
mod init;
mod ocr;
mod translate;
#[cfg(windows)]
mod update;
mod view;
pub(crate) use init::run;
