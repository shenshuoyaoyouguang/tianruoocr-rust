use crate::panels::settings_modal::SettingsModalAction;
use crate::{Desktop, update};
use eframe::egui;
use std::{
    path::PathBuf,
    process::Command,
    sync::mpsc::{self, TryRecvError},
    thread,
    time::Duration,
};

impl Desktop {
    pub(crate) fn begin_update_check(&mut self) {
        if self.update_check.is_some() || self.update_download.is_some() {
            return;
        }
        let (send, receive) = mpsc::channel();
        match thread::Builder::new()
            .name("tianruo-update-check".into())
            .spawn(move || {
                let _ = send.send(update::check_for_update());
            }) {
            Ok(_) => {
                self.update_check = Some(receive);
                self.update_status = Some("正在检查正式版本…".into());
            }
            Err(error) => self.update_status = Some(format!("无法启动更新检查：{error}")),
        }
    }

    pub(crate) fn begin_update_download(&mut self) {
        if self.update_download.is_some() {
            return;
        }
        let Some(release) = self.update_release.clone() else {
            self.update_status = Some("请先检查是否有可用更新".into());
            return;
        };
        let version = release.version.clone();
        let (send, receive) = mpsc::channel();
        match thread::Builder::new()
            .name("tianruo-update-download".into())
            .spawn(move || {
                let _ = send.send(update::download_release(&release));
            }) {
            Ok(_) => {
                self.update_download = Some(receive);
                self.update_status = Some(format!("正在下载 v{version} 更新…"));
            }
            Err(error) => self.update_status = Some(format!("无法启动更新下载：{error}")),
        }
    }

    pub(crate) fn poll_update(&mut self, ctx: &egui::Context) {
        if let Some(receiver) = &self.update_check {
            match receiver.try_recv() {
                Ok(Ok(Some(release))) => {
                    self.update_check = None;
                    self.update_status = Some(format!("发现新版本 v{}", release.version));
                    self.toast
                        .show(format!("发现 v{} 更新，请到设置安装", release.version));
                    self.update_release = Some(release);
                }
                Ok(Ok(None)) => {
                    self.update_check = None;
                    self.update_release = None;
                    self.update_status = Some("当前已是最新版本".into());
                }
                Ok(Err(error)) => {
                    self.update_check = None;
                    self.update_status = Some(format!("检查更新失败：{error}"));
                }
                Err(TryRecvError::Disconnected) => {
                    self.update_check = None;
                    self.update_status = Some("更新检查线程已停止".into());
                }
                Err(TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(50)),
            }
        }
        if let Some(receiver) = &self.update_download {
            match receiver.try_recv() {
                Ok(Ok(installer)) => {
                    self.update_download = None;
                    match launch_installer_handoff(&installer) {
                        Ok(()) => {
                            // 安装脚本会等待桌面进程退出；必须先关闭托盘的“关闭即隐藏”拦截，
                            // 否则 Close 请求会被 CancelClose 截下，更新安装永远等不到进程结束。
                            self.shell.begin_exit();
                            self.update_status = Some("更新安装程序已启动，应用即将关闭".into());
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        Err(error) => {
                            self.update_status = Some(format!("无法启动更新安装程序：{error}"));
                        }
                    }
                }
                Ok(Err(error)) => {
                    self.update_download = None;
                    self.update_status = Some(format!("更新下载失败：{error}"));
                }
                Err(TryRecvError::Disconnected) => {
                    self.update_download = None;
                    self.update_status = Some("更新下载线程已停止".into());
                }
                Err(TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(50)),
            }
        }
    }

    pub(crate) fn handle_update_action(&mut self, action: SettingsModalAction) -> bool {
        match action {
            SettingsModalAction::CheckUpdate => {
                self.begin_update_check();
                true
            }
            SettingsModalAction::InstallUpdate => {
                self.begin_update_download();
                true
            }
            _ => false,
        }
    }
}

fn launch_installer_handoff(installer: &PathBuf) -> Result<(), String> {
    let executable = std::env::current_exe().map_err(|error| error.to_string())?;
    let install_dir = executable
        .parent()
        .ok_or_else(|| "程序安装目录不可用".to_owned())?;
    let helper = install_dir.join("apply-update.ps1");
    if !helper.is_file() {
        return Err("安装目录缺少 apply-update.ps1".into());
    }
    let mut command = Command::new("powershell.exe");
    command
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
        ])
        .arg(helper)
        .arg("-DesktopPid")
        .arg(std::process::id().to_string())
        .arg("-InstallerPath")
        .arg(installer)
        .arg("-InstallDir")
        .arg(install_dir)
        .arg("-AppExePath")
        .arg(executable);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command.spawn().map_err(|error| error.to_string())?;
    Ok(())
}
