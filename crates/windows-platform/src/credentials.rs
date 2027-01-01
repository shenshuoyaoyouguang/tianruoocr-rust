//! Windows 凭据管理器读写翻译密钥；密钥不写入设置文件、日志或界面回显。
//!
//! 使用 Generic 凭据，LocalMachine 持久化范围；非 Windows 平台明确返回不可用。

/// 翻译服务在凭据管理器中的目标名；用户可在「Windows 凭据」中查看与删除。
pub const TRANSLATE_TARGET: &str = "TianruoOCR/translate/baidu";

/// 凭据管理器不可用的统一说明。
#[cfg(not(windows))]
const UNSUPPORTED: &str = "仅 Windows 支持保存翻译密钥";

/// 保存或覆盖密钥；值以 UTF-8 字节存入凭据 Blob。
pub fn save_secret(target: &str, secret: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        imp::save(target, secret)
    }
    #[cfg(not(windows))]
    {
        let _ = (target, secret);
        Err(UNSUPPORTED.into())
    }
}

/// 读取密钥；不存在时返回 `Ok(None)`。
pub fn load_secret(target: &str) -> Result<Option<String>, String> {
    #[cfg(windows)]
    {
        imp::load(target)
    }
    #[cfg(not(windows))]
    {
        let _ = target;
        Ok(None)
    }
}

/// 删除密钥；原本不存在返回 `Ok(false)`。
pub fn delete_secret(target: &str) -> Result<bool, String> {
    #[cfg(windows)]
    {
        imp::delete(target)
    }
    #[cfg(not(windows))]
    {
        let _ = target;
        Err(UNSUPPORTED.into())
    }
}

#[cfg(windows)]
mod imp {
    use windows::Win32::Foundation::ERROR_NOT_FOUND;
    use windows::Win32::Security::Credentials::{
        CRED_FLAGS, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW,
        CredFree, CredReadW, CredWriteW,
    };
    use windows::core::{PCWSTR, PWSTR};

    /// Windows 凭据 Blob 上限（`CRED_MAX_CREDENTIAL_BLOB_SIZE`）。
    const MAX_SECRET_BYTES: usize = 2560;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn code(error: &windows::core::Error) -> String {
        format!("错误码 0x{:08X}", error.code().0 as u32)
    }

    fn is_not_found(error: &windows::core::Error) -> bool {
        error.code().0 == ERROR_NOT_FOUND.to_hresult().0
    }

    pub(super) fn save(target: &str, secret: &str) -> Result<(), String> {
        if secret.is_empty() {
            return Err("密钥不能为空".into());
        }
        if secret.len() > MAX_SECRET_BYTES {
            return Err(format!("密钥超过 {MAX_SECRET_BYTES} 字节上限"));
        }
        let mut target = wide(target);
        let mut comment = wide("天若 OCR 翻译服务密钥");
        let mut blob = secret.as_bytes().to_vec();
        let credential = CREDENTIALW {
            Flags: CRED_FLAGS(0),
            Type: CRED_TYPE_GENERIC,
            TargetName: PWSTR(target.as_mut_ptr()),
            Comment: PWSTR(comment.as_mut_ptr()),
            LastWritten: Default::default(),
            CredentialBlobSize: blob.len() as u32,
            CredentialBlob: blob.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            AttributeCount: 0,
            Attributes: std::ptr::null_mut(),
            TargetAlias: PWSTR::null(),
            UserName: PWSTR::null(),
        };
        // SAFETY: 所有指针在调用期间指向本函数持有的有效缓冲区。
        unsafe { CredWriteW(&credential, 0) }
            .map_err(|error| format!("无法保存密钥：{}", code(&error)))
    }

    pub(super) fn load(target: &str) -> Result<Option<String>, String> {
        let target = wide(target);
        let mut credential: *mut CREDENTIALW = std::ptr::null_mut();
        // SAFETY: credential 指向的缓冲区在成功后由 CredFree 释放。
        match unsafe {
            CredReadW(
                PCWSTR(target.as_ptr()),
                CRED_TYPE_GENERIC,
                None,
                &mut credential,
            )
        } {
            Ok(()) => {}
            Err(error) if is_not_found(&error) => return Ok(None),
            Err(error) => return Err(format!("无法读取密钥：{}", code(&error))),
        }
        struct Guard(*mut CREDENTIALW);
        impl Drop for Guard {
            fn drop(&mut self) {
                // SAFETY: 指针来自成功的 CredReadW，且只释放一次。
                unsafe { CredFree(self.0.cast()) };
            }
        }
        let guard = Guard(credential);
        // SAFETY: CredReadW 成功后 credential 指向有效 CREDENTIALW 及其 Blob。
        let (blob, size) = unsafe {
            let credential = &*guard.0;
            (
                credential.CredentialBlob,
                credential.CredentialBlobSize as usize,
            )
        };
        if blob.is_null() && size > 0 {
            return Err("凭据内容无效".into());
        }
        let bytes = if size == 0 {
            &[][..]
        } else {
            // SAFETY: size 由系统填写且 Blob 至少包含该长度字节。
            unsafe { std::slice::from_raw_parts(blob, size) }
        };
        let secret =
            String::from_utf8(bytes.to_vec()).map_err(|_| "凭据内容不是有效 UTF-8".to_owned())?;
        Ok(Some(secret))
    }

    pub(super) fn delete(target: &str) -> Result<bool, String> {
        let target = wide(target);
        // SAFETY: target 是本函数持有的以 NUL 结尾的宽字符串。
        match unsafe { CredDeleteW(PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, None) } {
            Ok(()) => Ok(true),
            Err(error) if is_not_found(&error) => Ok(false),
            Err(error) => Err(format!("无法删除密钥：{}", code(&error))),
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    /// 实机读写删除往返，使用带进程号与随机后缀的临时目标名，测试结束清理。
    #[test]
    fn roundtrip_save_load_delete_with_temporary_target() {
        let target = format!(
            "TianruoOCR/test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |duration| duration.as_nanos())
        );
        assert_eq!(load_secret(&target).unwrap(), None);
        assert!(!delete_secret(&target).unwrap());
        save_secret(&target, "secret-value-测试").unwrap();
        assert_eq!(
            load_secret(&target).unwrap().as_deref(),
            Some("secret-value-测试")
        );
        save_secret(&target, "replaced").unwrap();
        assert_eq!(load_secret(&target).unwrap().as_deref(), Some("replaced"));
        assert!(delete_secret(&target).unwrap());
        assert_eq!(load_secret(&target).unwrap(), None);
        assert!(save_secret(&target, "").is_err());
    }
}
