//! 平台 HTTP 传输：Windows 用系统 WinHTTP 发送表单 POST，其它平台明确不可用。
//!
//! 只服务翻译接口：不跟随即时重定向、不读取用户证书、不打印请求内容；
//! 连接与读写超时由调用方传入，读取循环中响应取消标记。

use tianruo_translate::{CancelFlag, HttpResponse, HttpTransport, TransportError};

/// 响应体上限，与协议层的限制一致，避免异常服务端占满内存。
#[cfg_attr(not(windows), allow(dead_code))]
const MAX_BODY_BYTES: usize = 1024 * 1024;

/// 对端地址解析结果；只支持固定接口需要的 HTTPS/HTTP 主机与路径形式。
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Debug, PartialEq, Eq)]
struct Url<'a> {
    host: &'a str,
    port: u16,
    path: &'a str,
    secure: bool,
}

fn parse_url(url: &str) -> Option<Url<'_>> {
    let (scheme, rest) = url.split_once("://")?;
    let secure = match scheme.to_ascii_lowercase().as_str() {
        "https" => true,
        "http" => false,
        _ => return None,
    };
    let (authority, path) = match rest.find('/') {
        Some(index) => (&rest[..index], &rest[index..]),
        None => (rest, "/"),
    };
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) => (host, port.parse::<u16>().ok()?),
        None => (authority, if secure { 443 } else { 80 }),
    };
    if host.is_empty() {
        return None;
    }
    Some(Url {
        host,
        port,
        path,
        secure,
    })
}

/// WinHTTP 表单 POST 传输；无状态，可跨线程共享。
#[derive(Clone, Copy, Debug, Default)]
pub struct WinHttpTransport;

impl HttpTransport for WinHttpTransport {
    fn post_form(
        &self,
        url: &str,
        form: &[(String, String)],
        timeout_ms: u32,
        cancel: &CancelFlag,
    ) -> Result<HttpResponse, TransportError> {
        let parsed = parse_url(url).ok_or(TransportError::Protocol)?;
        let body = form
            .iter()
            .map(|(key, value)| {
                format!(
                    "{}={}",
                    tianruo_translate::form_encode(key),
                    tianruo_translate::form_encode(value)
                )
            })
            .collect::<Vec<_>>()
            .join("&");
        imp::post(&parsed, body.as_bytes(), timeout_ms, cancel)
    }
}

#[cfg(windows)]
mod imp {
    use super::{MAX_BODY_BYTES, Url};
    use tianruo_translate::{CancelFlag, HttpResponse, TransportError};
    use windows::Win32::Networking::WinHttp::{
        INTERNET_DEFAULT_HTTPS_PORT, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
        WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, WINHTTP_ADDREQ_FLAG_ADD, WINHTTP_ADDREQ_FLAG_REPLACE,
        WINHTTP_FLAG_SECURE, WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2,
        WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3, WINHTTP_OPTION_REDIRECT_POLICY,
        WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP, WINHTTP_OPTION_SECURE_PROTOCOLS,
        WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE, WinHttpAddRequestHeaders,
        WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
        WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
        WinHttpSendRequest, WinHttpSetOption, WinHttpSetTimeouts,
    };
    use windows::core::{Error, PCWSTR};

    /// Win32 错误码：请求超时、连接被取消、无法连接、域名解析失败、TLS 失败。
    const ERROR_WINHTTP_TIMEOUT: u32 = 12002;
    const ERROR_WINHTTP_OPERATION_CANCELLED: u32 = 12017;
    const ERROR_WINHTTP_NAME_NOT_RESOLVED: u32 = 12007;
    const ERROR_WINHTTP_CANNOT_CONNECT: u32 = 12029;
    const ERROR_WINHTTP_CONNECTION_ERROR: u32 = 12030;
    const ERROR_WINHTTP_SECURE_FAILURE: u32 = 12175;
    const ERROR_WINHTTP_CLIENT_AUTH_CERT_NEEDED: u32 = 12044;
    const ERROR_WINHTTP_INVALID_SERVER_RESPONSE: u32 = 12152;

    /// 句柄包装；离开作用域即关闭，保证任何提前返回都不泄漏。
    struct Handle(*mut core::ffi::c_void);

    impl Handle {
        fn new(raw: *mut core::ffi::c_void) -> Option<Self> {
            (!raw.is_null()).then_some(Self(raw))
        }
    }

    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: 句柄由 WinHTTP 创建且只关闭一次。
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    fn classify(error: &Error, http_status_failure: bool) -> TransportError {
        let code = error.code().0 as u32;
        // HRESULT_FROM_WIN32(12002) 的低 16 位是 Win32 错误码。
        let win32 = code & 0xFFFF;
        if win32 == ERROR_WINHTTP_TIMEOUT {
            TransportError::Timeout
        } else if win32 == ERROR_WINHTTP_OPERATION_CANCELLED {
            TransportError::Cancelled
        } else if matches!(
            win32,
            ERROR_WINHTTP_NAME_NOT_RESOLVED
                | ERROR_WINHTTP_CANNOT_CONNECT
                | ERROR_WINHTTP_CONNECTION_ERROR
                | ERROR_WINHTTP_SECURE_FAILURE
                | ERROR_WINHTTP_CLIENT_AUTH_CERT_NEEDED
        ) {
            TransportError::Network
        } else if http_status_failure || win32 == ERROR_WINHTTP_INVALID_SERVER_RESPONSE {
            TransportError::Protocol
        } else {
            TransportError::Network
        }
    }

    pub(super) fn post(
        url: &Url<'_>,
        body: &[u8],
        timeout_ms: u32,
        cancel: &CancelFlag,
    ) -> Result<HttpResponse, TransportError> {
        if cancel.is_cancelled() {
            return Err(TransportError::Cancelled);
        }
        // WinHTTP 的 0 或负数表示无限等待；钳制到合法正整数区间。
        let timeout_ms = timeout_ms.clamp(1, i32::MAX as u32) as i32;
        // WinHttpOpen 按 NUL 结尾读取代理名，必须补 0。
        let mut agent = wide("TianruoOCR/translate");
        agent.push(0);
        // SAFETY: 参数均为本函数持有的有效宽字符串；返回句柄由 Handle 托管。
        let session = unsafe {
            WinHttpOpen(
                PCWSTR(agent.as_ptr()),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            )
        };
        let session = match Handle::new(session) {
            Some(handle) => handle,
            // 系统不支持自动代理选择时退回默认代理配置。
            None => {
                let session = unsafe {
                    WinHttpOpen(
                        PCWSTR(agent.as_ptr()),
                        WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
                        PCWSTR::null(),
                        PCWSTR::null(),
                        0,
                    )
                };
                Handle::new(session).ok_or(TransportError::Network)?
            }
        };
        // 至少 TLS 1.2：该选项只对会话句柄生效；旧系统不认识 TLS 1.3 位时退回仅 TLS 1.2。
        let mut protocols: u32 =
            WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2 | WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3;
        // SAFETY: session 为有效会话句柄；缓冲区在调用期间有效。
        let tls = unsafe {
            WinHttpSetOption(
                Some(session.0 as *const core::ffi::c_void),
                WINHTTP_OPTION_SECURE_PROTOCOLS,
                Some(&protocols.to_ne_bytes()),
            )
        };
        if tls.is_err() {
            protocols = WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2;
            // SAFETY: 同上；仍失败则保持系统默认协议，不中断请求。
            unsafe {
                let _ = WinHttpSetOption(
                    Some(session.0 as *const core::ffi::c_void),
                    WINHTTP_OPTION_SECURE_PROTOCOLS,
                    Some(&protocols.to_ne_bytes()),
                );
            }
        }

        let mut host = wide(url.host);
        host.push(0);
        let port = if url.port != 0 {
            url.port
        } else if url.secure {
            INTERNET_DEFAULT_HTTPS_PORT
        } else {
            80
        };
        let connection = unsafe { WinHttpConnect(session.0, PCWSTR(host.as_ptr()), port, 0) };
        let connection = Handle::new(connection).ok_or(TransportError::Network)?;

        let mut verb = wide("POST");
        verb.push(0);
        let mut path = wide(url.path);
        path.push(0);
        let mut flags = windows::Win32::Networking::WinHttp::WINHTTP_OPEN_REQUEST_FLAGS(0);
        if url.secure {
            flags |= WINHTTP_FLAG_SECURE;
        }
        let request = unsafe {
            WinHttpOpenRequest(
                connection.0,
                PCWSTR(verb.as_ptr()),
                PCWSTR(path.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                flags,
            )
        };
        let request = Handle::new(request).ok_or(TransportError::Network)?;

        // 连接超时 3 秒；发送与接收使用调用方传入的单次尝试超时。
        // SAFETY: request 为有效请求句柄；超时为正值。
        unsafe { WinHttpSetTimeouts(request.0, 3000, 3000, timeout_ms, timeout_ms) }
            .map_err(|error| classify(&error, false))?;

        // 禁止 HTTPS 降级重定向到 HTTP。
        let redirect: u32 = WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP;
        // SAFETY: 缓冲区在调用期间有效。
        unsafe {
            let _ = WinHttpSetOption(
                Some(request.0 as *const core::ffi::c_void),
                WINHTTP_OPTION_REDIRECT_POLICY,
                Some(&redirect.to_ne_bytes()),
            );
        }

        let headers = wide("Content-Type: application/x-www-form-urlencoded; charset=utf-8");
        // SAFETY: headers 是有效宽字符串切片，长度由封装换算。
        unsafe {
            WinHttpAddRequestHeaders(
                request.0,
                &headers,
                WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE,
            )
        }
        .map_err(|error| classify(&error, true))?;

        if cancel.is_cancelled() {
            return Err(TransportError::Cancelled);
        }
        // SAFETY: body 在发送期间保持有效；长度与缓冲区一致。
        let sent = unsafe {
            WinHttpSendRequest(
                request.0,
                None,
                Some(body.as_ptr().cast()),
                body.len() as u32,
                body.len() as u32,
                0,
            )
        };
        sent.map_err(|error| {
            if cancel.is_cancelled() {
                TransportError::Cancelled
            } else {
                classify(&error, false)
            }
        })?;

        if cancel.is_cancelled() {
            return Err(TransportError::Cancelled);
        }
        // SAFETY: request 有效；不接收额外上下文指针。
        let received = unsafe { WinHttpReceiveResponse(request.0, std::ptr::null_mut()) };
        received.map_err(|error| {
            if cancel.is_cancelled() {
                TransportError::Cancelled
            } else {
                classify(&error, false)
            }
        })?;

        // SAFETY: 查询数值状态码；缓冲区大小与类型匹配。
        let mut status: u32 = 0;
        let mut status_len = std::mem::size_of::<u32>() as u32;
        let status_result = unsafe {
            WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some((&mut status as *mut u32).cast()),
                &mut status_len,
                std::ptr::null_mut(),
            )
        };
        status_result.map_err(|error| classify(&error, true))?;

        let mut body_bytes = Vec::new();
        loop {
            if cancel.is_cancelled() {
                return Err(TransportError::Cancelled);
            }
            let mut available: u32 = 0;
            // SAFETY: request 有效；available 是栈上有效指针。
            let query = unsafe { WinHttpQueryDataAvailable(request.0, &mut available) };
            query.map_err(|error| {
                if cancel.is_cancelled() {
                    TransportError::Cancelled
                } else {
                    classify(&error, true)
                }
            })?;
            if available == 0 {
                break;
            }
            if body_bytes.len() + available as usize > MAX_BODY_BYTES {
                return Err(TransportError::Protocol);
            }
            let start = body_bytes.len();
            body_bytes.resize(start + available as usize, 0);
            let mut read: u32 = 0;
            // SAFETY: 目标缓冲区长度与请求读取量一致。
            let result = unsafe {
                WinHttpReadData(
                    request.0,
                    body_bytes[start..].as_mut_ptr().cast(),
                    available,
                    &mut read,
                )
            };
            result.map_err(|error| {
                if cancel.is_cancelled() {
                    TransportError::Cancelled
                } else {
                    classify(&error, true)
                }
            })?;
            body_bytes.truncate(start + read as usize);
            if read == 0 {
                break;
            }
        }

        Ok(HttpResponse {
            status: status as u16,
            body: body_bytes,
        })
    }
}

#[cfg(not(windows))]
mod imp {
    use super::Url;
    use tianruo_translate::{CancelFlag, HttpResponse, TransportError};

    pub(super) fn post(
        _url: &Url<'_>,
        _body: &[u8],
        _timeout_ms: u32,
        _cancel: &CancelFlag,
    ) -> Result<HttpResponse, TransportError> {
        // 非 Windows 没有翻译入口；取消标记先行检查，其余按网络不可用处理。
        if _cancel.is_cancelled() {
            return Err(TransportError::Cancelled);
        }
        Err(TransportError::Network)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_parsing_extracts_host_port_path_and_scheme() {
        assert_eq!(
            parse_url("https://fanyi-api.baidu.com/api/trans/vip/translate"),
            Some(Url {
                host: "fanyi-api.baidu.com",
                port: 443,
                path: "/api/trans/vip/translate",
                secure: true
            })
        );
        assert_eq!(
            parse_url("http://127.0.0.1:8080/test"),
            Some(Url {
                host: "127.0.0.1",
                port: 8080,
                path: "/test",
                secure: false
            })
        );
        assert_eq!(
            parse_url("https://example.com"),
            Some(Url {
                host: "example.com",
                port: 443,
                path: "/",
                secure: true
            })
        );
        assert_eq!(parse_url("ftp://example.com/x"), None);
        assert_eq!(parse_url("not a url"), None);
        assert_eq!(parse_url("https://:443/x"), None);
        assert_eq!(parse_url("https://host:port/x"), None);
    }

    #[test]
    fn cancelled_transport_stops_before_network() {
        let cancel = CancelFlag::default();
        cancel.cancel();
        let result = WinHttpTransport.post_form(
            "https://fanyi-api.baidu.com/api/trans/vip/translate",
            &[("q".to_owned(), "x".to_owned())],
            8000,
            &cancel,
        );
        assert_eq!(result, Err(TransportError::Cancelled));
    }

    #[test]
    fn invalid_url_is_protocol_error() {
        let result =
            WinHttpTransport.post_form("ftp://example.com", &[], 8000, &CancelFlag::default());
        assert_eq!(result, Err(TransportError::Protocol));
    }

    /// 真实网络冒烟：用无效凭据访问百度翻译，应得到合法 JSON 错误码而非崩溃。
    /// 手动执行：`cargo test -p tianruo-windows-platform live_baidu -- --ignored --nocapture`。
    #[cfg(windows)]
    #[test]
    #[ignore = "需要真实网络，手动验证 WinHTTP 传输与百度响应解析"]
    fn live_baidu_probe_reports_business_error_code() {
        let transport = WinHttpTransport;
        let response = transport
            .post_form(
                "https://fanyi-api.baidu.com/api/trans/vip/translate",
                &[
                    ("q".to_owned(), "hello".to_owned()),
                    ("from".to_owned(), "en".to_owned()),
                    ("to".to_owned(), "zh".to_owned()),
                    ("appid".to_owned(), "0000000000000000".to_owned()),
                    ("salt".to_owned(), "123456".to_owned()),
                    (
                        "sign".to_owned(),
                        "00000000000000000000000000000000".to_owned(),
                    ),
                ],
                8000,
                &CancelFlag::default(),
            )
            .expect("WinHTTP 请求应返回响应");
        assert_eq!(response.status, 200);
        let text = String::from_utf8(response.body).unwrap();
        eprintln!("live baidu response: {text}");
        assert!(text.contains("error_code"), "{text}");
    }

    /// 真实网络冒烟：通过 WinHTTP 调用谷歌免密钥端点翻译一句英文。
    /// 手动执行：`cargo test -p tianruo-windows-platform live_google -- --ignored --nocapture`。
    #[cfg(windows)]
    #[test]
    #[ignore = "需要真实网络，手动验证谷歌免密钥端点与 WinHTTP 传输"]
    fn live_google_probe_translates_text() {
        use tianruo_translate::{GoogleTranslator, Lang, TranslateRequest, Translator};
        let mut translator = GoogleTranslator::new(Box::new(WinHttpTransport));
        let request = TranslateRequest {
            from: Lang::En,
            to: Lang::Zh,
            texts: vec!["hello world".into()],
        };
        let translated = translator
            .translate(&request, &CancelFlag::default())
            .expect("谷歌免密钥端点应返回译文");
        eprintln!("live google response: {:?}", translated.texts);
        assert_eq!(translated.texts.len(), 1);
        assert!(!translated.texts[0].is_empty());
        assert_ne!(translated.texts[0], "hello world");
    }
}
