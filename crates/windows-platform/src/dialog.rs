//! Windows 同步文件对话框与资源管理器定位。
//!
//! 在调用线程初始化 COM STA；已有不同线程模型时沿用该模型，只为本次成功初始化
//! （含 S_FALSE）配对反初始化。调用方须在主线程调用并保证 owner HWND 在调用期间有效。
//! 取消返回 Ok(None)，其它 COM 错误带 HRESULT。COM 分配的路径和 PIDL 均成对释放。
//! 依赖 Win32_System_Com、Win32_UI_Shell、Win32_UI_Shell_Common，非 Windows 桩在库根。

use std::path::{Path, PathBuf};
use tianruo_core::OcrError;

#[derive(Clone, Copy)]
enum DialogKind {
    Image,
    LegacyConfig,
    Directory,
}

struct SaveDialogConfig {
    title: &'static str,
    filter: (&'static str, &'static str),
    default_extension: &'static str,
}

const XLSX_SAVE_CONFIG: SaveDialogConfig = SaveDialogConfig {
    title: "保存 Excel 文件",
    filter: ("Excel 工作簿 (*.xlsx)", "*.xlsx"),
    default_extension: "xlsx",
};

impl DialogKind {
    fn title(self) -> &'static str {
        match self {
            Self::Image => "选择图片",
            Self::LegacyConfig => "选择旧版 my.Config",
            Self::Directory => "选择模型目录",
        }
    }

    fn filter(self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::Image => Some(("PNG/JPEG (*.png;*.jpg;*.jpeg)", "*.png;*.jpg;*.jpeg")),
            Self::LegacyConfig => Some((
                "旧版参数 (*.Config;*.xml;*.config)",
                "*.Config;*.xml;*.config",
            )),
            Self::Directory => None,
        }
    }
}

fn is_cancelled(code: i32) -> bool {
    code == 0x8007_04C7_u32 as i32
}

fn validate_reveal_path(path: &Path) -> Result<PathBuf, OcrError> {
    if path.as_os_str().is_empty() {
        return Err(OcrError::Backend("无法定位：路径为空".into()));
    }
    let invalid_path = |error| OcrError::Backend(format!("无法定位 {}：{error}", path.display()));
    path.metadata().map_err(invalid_path)?;
    // absolute 保留 Shell 使用的普通路径格式，也保留用户选择的符号链接项目。
    std::path::absolute(path).map_err(invalid_path)
}

#[cfg(windows)]
mod native {
    use super::*;
    use std::{
        ffi::OsString,
        os::windows::ffi::{OsStrExt, OsStringExt},
    };
    use windows::{
        Win32::{
            Foundation::{HWND, RPC_E_CHANGED_MODE},
            Storage::FileSystem::{MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW},
            System::Com::{
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
                CoTaskMemFree, CoUninitialize,
            },
            UI::Shell::{
                Common::{COMDLG_FILTERSPEC, ITEMIDLIST},
                FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_OVERWRITEPROMPT, FOS_PATHMUSTEXIST,
                FOS_PICKFOLDERS, FileOpenDialog, FileSaveDialog, IFileOpenDialog, IFileSaveDialog,
                ILFindLastID, SHOpenFolderAndSelectItems, SHParseDisplayName, SIGDN_FILESYSPATH,
            },
        },
        core::{HRESULT, PCWSTR},
    };

    fn com_error(operation: &str, error: windows::core::Error) -> OcrError {
        OcrError::Backend(format!(
            "{operation}失败（HRESULT 0x{:08X}）：{error}",
            error.code().0 as u32
        ))
    }

    fn initialization_owned(status: HRESULT) -> Result<bool, OcrError> {
        if status.is_ok() {
            Ok(true)
        } else if status == RPC_E_CHANGED_MODE {
            Ok(false)
        } else {
            Err(com_error(
                "COM 初始化",
                windows::core::Error::from_hresult(status),
            ))
        }
    }

    struct ComGuard(bool);
    impl ComGuard {
        fn initialize() -> Result<Self, OcrError> {
            initialization_owned(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) })
                .map(Self)
        }
    }
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    struct TaskMemory<T>(*mut T);
    impl<T> Drop for TaskMemory<T> {
        fn drop(&mut self) {
            unsafe { CoTaskMemFree(Some(self.0.cast())) };
        }
    }

    fn wide(value: &std::ffi::OsStr) -> Vec<u16> {
        value.encode_wide().chain(Some(0)).collect()
    }

    pub(super) fn pick(
        owner: Option<isize>,
        kind: DialogKind,
    ) -> Result<Option<PathBuf>, OcrError> {
        let _com = ComGuard::initialize()?;
        let dialog: IFileOpenDialog =
            unsafe { CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) }
                .map_err(|error| com_error("创建文件对话框", error))?;
        let title = wide(kind.title().as_ref());
        let mut options = FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST;
        options |= if matches!(kind, DialogKind::Directory) {
            FOS_PICKFOLDERS
        } else {
            FOS_FILEMUSTEXIST
        };
        unsafe {
            dialog
                .SetTitle(PCWSTR(title.as_ptr()))
                .map_err(|error| com_error("设置标题", error))?;
            dialog
                .SetOptions(options)
                .map_err(|error| com_error("设置选择规则", error))?;
            if let Some((name, pattern)) = kind.filter() {
                let name = wide(name.as_ref());
                let pattern = wide(pattern.as_ref());
                dialog
                    .SetFileTypes(&[COMDLG_FILTERSPEC {
                        pszName: PCWSTR(name.as_ptr()),
                        pszSpec: PCWSTR(pattern.as_ptr()),
                    }])
                    .map_err(|error| com_error("设置文件过滤器", error))?;
            }
            if let Err(error) = dialog.Show(owner.map(|handle| HWND(handle as *mut _))) {
                return if is_cancelled(error.code().0) {
                    Ok(None)
                } else {
                    Err(com_error("显示文件对话框", error))
                };
            }
            let item = dialog
                .GetResult()
                .map_err(|error| com_error("读取选择结果", error))?;
            let path = TaskMemory(
                item.GetDisplayName(SIGDN_FILESYSPATH)
                    .map_err(|error| com_error("读取文件路径", error))?
                    .0,
            );
            if path.0.is_null() {
                return Err(OcrError::Backend("文件对话框返回空路径".into()));
            }
            let path_string = windows::core::PWSTR(path.0);
            Ok(Some(PathBuf::from(OsString::from_wide(
                path_string.as_wide(),
            ))))
        }
    }

    pub(super) fn pick_xlsx_save_file(owner: Option<isize>) -> Result<Option<PathBuf>, OcrError> {
        let _com = ComGuard::initialize()?;
        let dialog: IFileSaveDialog =
            unsafe { CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER) }
                .map_err(|error| com_error("创建保存文件对话框", error))?;
        let title = wide(XLSX_SAVE_CONFIG.title.as_ref());
        let extension = wide(XLSX_SAVE_CONFIG.default_extension.as_ref());
        let (name, pattern) = XLSX_SAVE_CONFIG.filter;
        let name = wide(name.as_ref());
        let pattern = wide(pattern.as_ref());
        unsafe {
            dialog
                .SetTitle(PCWSTR(title.as_ptr()))
                .map_err(|error| com_error("设置标题", error))?;
            dialog
                .SetOptions(FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_OVERWRITEPROMPT)
                .map_err(|error| com_error("设置保存规则", error))?;
            dialog
                .SetFileTypes(&[COMDLG_FILTERSPEC {
                    pszName: PCWSTR(name.as_ptr()),
                    pszSpec: PCWSTR(pattern.as_ptr()),
                }])
                .map_err(|error| com_error("设置文件过滤器", error))?;
            dialog
                .SetDefaultExtension(PCWSTR(extension.as_ptr()))
                .map_err(|error| com_error("设置默认扩展名", error))?;
            if let Err(error) = dialog.Show(owner.map(|handle| HWND(handle as *mut _))) {
                return if is_cancelled(error.code().0) {
                    Ok(None)
                } else {
                    Err(com_error("显示保存文件对话框", error))
                };
            }
            let item = dialog
                .GetResult()
                .map_err(|error| com_error("读取保存路径", error))?;
            let path = TaskMemory(
                item.GetDisplayName(SIGDN_FILESYSPATH)
                    .map_err(|error| com_error("读取保存路径", error))?
                    .0,
            );
            if path.0.is_null() {
                return Err(OcrError::Backend("文件对话框返回空路径".into()));
            }
            let path_string = windows::core::PWSTR(path.0);
            Ok(Some(PathBuf::from(OsString::from_wide(
                path_string.as_wide(),
            ))))
        }
    }

    fn parse_path(path: &Path) -> Result<TaskMemory<ITEMIDLIST>, OcrError> {
        let wide_path = wide(path.as_os_str());
        // 先建立守卫，即使 Shell 在失败时分配了内存也会释放。
        let mut item = TaskMemory(std::ptr::null_mut());
        unsafe { SHParseDisplayName(PCWSTR(wide_path.as_ptr()), None, &mut item.0, 0, None) }
            .map_err(|error| com_error("解析资源管理器路径", error))?;
        if item.0.is_null() {
            return Err(OcrError::Backend("资源管理器返回空项目标识".into()));
        }
        Ok(item)
    }

    pub(super) fn reveal(path: &Path) -> Result<(), OcrError> {
        let path = validate_reveal_path(path)?;
        let _com = ComGuard::initialize()?;
        let item = parse_path(&path)?;
        // 使用 Shell 项目标识，避免命令行引用对空格、逗号和非 Unicode 文件名的歧义。
        unsafe {
            if let Some(parent) = path.parent() {
                let parent = parse_path(parent)?;
                let child = ILFindLastID(item.0);
                SHOpenFolderAndSelectItems(parent.0, Some(&[child.cast_const()]), 0)
            } else {
                // 磁盘根目录没有可选中的父目录，直接打开根目录。
                SHOpenFolderAndSelectItems(item.0, None, 0)
            }
        }
        .map_err(|error| com_error("资源管理器定位", error))
    }

    pub(super) fn replace_file_atomically(temp: &Path, destination: &Path) -> Result<(), OcrError> {
        let temp = wide(temp.as_os_str());
        let destination = wide(destination.as_os_str());
        unsafe {
            MoveFileExW(
                PCWSTR(temp.as_ptr()),
                PCWSTR(destination.as_ptr()),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        }
        .map_err(|error| com_error("替换文件", error))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn com_success_including_s_false_requires_balancing() {
            assert!(initialization_owned(HRESULT(0)).unwrap());
            assert!(initialization_owned(HRESULT(1)).unwrap());
            assert!(!initialization_owned(RPC_E_CHANGED_MODE).unwrap());
            let error = initialization_owned(HRESULT(0x8000_4005_u32 as i32)).unwrap_err();
            assert!(error.to_string().contains("0x80004005"));
        }
    }
}

/// 同步选择 PNG/JPEG 文件；取消返回 None，owner 在调用期间必须有效。
#[cfg(windows)]
pub fn pick_image_file(owner: Option<isize>) -> Result<Option<PathBuf>, OcrError> {
    native::pick(owner, DialogKind::Image)
}

/// 同步选择旧版 Config/XML 文件；取消返回 None，owner 在调用期间必须有效。
#[cfg(windows)]
pub fn pick_legacy_config_file(owner: Option<isize>) -> Result<Option<PathBuf>, OcrError> {
    native::pick(owner, DialogKind::LegacyConfig)
}

/// 同步选择模型目录；取消返回 None，owner 在调用期间必须有效。
#[cfg(windows)]
pub fn pick_directory(owner: Option<isize>) -> Result<Option<PathBuf>, OcrError> {
    native::pick(owner, DialogKind::Directory)
}

/// 定位已存在的文件或目录；空路径和不存在的项目在调用 Shell 前返回错误。
#[cfg(windows)]
pub fn reveal_in_explorer(path: &Path) -> Result<(), OcrError> {
    native::reveal(path)
}

/// 同步选择 .xlsx 保存路径；取消返回 None，调用方负责写入文件。
#[cfg(windows)]
pub fn pick_xlsx_save_file(owner: Option<isize>) -> Result<Option<PathBuf>, OcrError> {
    native::pick_xlsx_save_file(owner)
}

/// 原子替换目标文件。临时文件应先完整写入并关闭。
#[cfg(windows)]
pub fn replace_file_atomically(temp: &Path, destination: &Path) -> Result<(), OcrError> {
    native::replace_file_atomically(temp, destination)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_and_titles_match_the_public_contract() {
        assert_eq!(
            DialogKind::Image.filter(),
            Some(("PNG/JPEG (*.png;*.jpg;*.jpeg)", "*.png;*.jpg;*.jpeg"))
        );
        assert_eq!(
            DialogKind::LegacyConfig.filter(),
            Some((
                "旧版参数 (*.Config;*.xml;*.config)",
                "*.Config;*.xml;*.config"
            ))
        );
        assert_eq!(DialogKind::Directory.filter(), None);
        assert_eq!(DialogKind::Image.title(), "选择图片");
        assert_eq!(DialogKind::LegacyConfig.title(), "选择旧版 my.Config");
        assert_eq!(DialogKind::Directory.title(), "选择模型目录");
        assert_eq!(XLSX_SAVE_CONFIG.title, "保存 Excel 文件");
        assert_eq!(XLSX_SAVE_CONFIG.filter, ("Excel 工作簿 (*.xlsx)", "*.xlsx"));
        assert_eq!(XLSX_SAVE_CONFIG.default_extension, "xlsx");
    }

    #[test]
    fn cancellation_is_distinct_from_other_errors() {
        assert!(is_cancelled(0x8007_04C7_u32 as i32));
        assert!(!is_cancelled(0));
        assert!(!is_cancelled(0x8000_4005_u32 as i32));
    }

    #[test]
    fn reveal_rejects_empty_and_missing_paths_without_opening_shell() {
        assert!(validate_reveal_path(Path::new("")).is_err());
        let missing = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("Cargo.toml")
            .join("missing-child");
        assert!(validate_reveal_path(&missing).is_err());
        #[cfg(windows)]
        {
            assert!(reveal_in_explorer(Path::new("")).is_err());
            assert!(reveal_in_explorer(&missing).is_err());
        }
    }

    #[test]
    fn reveal_validation_accepts_existing_file_and_directory() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        assert!(validate_reveal_path(root).unwrap().is_absolute());
        assert!(
            validate_reveal_path(&root.join("Cargo.toml"))
                .unwrap()
                .is_file()
        );
    }

    #[test]
    fn platform_support_matches_the_build_target() {
        assert_eq!(crate::FILE_DIALOG_SUPPORTED, cfg!(windows));
    }

    #[cfg(not(windows))]
    #[test]
    fn all_dialog_stubs_report_windows_only() {
        for result in [
            crate::pick_image_file(None),
            crate::pick_legacy_config_file(None),
            crate::pick_directory(None),
        ] {
            assert!(result.unwrap_err().to_string().contains("仅 Windows"));
        }
        assert!(
            crate::reveal_in_explorer(Path::new("."))
                .unwrap_err()
                .to_string()
                .contains("仅 Windows")
        );
        assert!(
            crate::pick_xlsx_save_file(None)
                .unwrap_err()
                .to_string()
                .contains("仅 Windows")
        );
    }
}
