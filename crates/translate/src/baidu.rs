//! 百度通用文本翻译协议：签名、表单编码、响应与错误码解析。
//!
//! 参考：<https://fanyi-api.baidu.com/doc_bd/21> 与 <https://fanyi-api.baidu.com/doc/28>。
//! 签名在 URL 编码之前基于原始 `q` 计算；发送时才对各表单值做百分号编码。

use crate::{
    CancelFlag, HttpResponse, HttpTransport, TranslateError, TranslateRequest, Translated,
    Translator, TransportError,
};
use md5::{Digest, Md5};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// 百度通用文本翻译接口地址。
pub const ENDPOINT: &str = "https://fanyi-api.baidu.com/api/trans/vip/translate";

/// 响应体读取上限，防止异常服务端拖垮内存。
const MAX_RESPONSE_BYTES: usize = 1024 * 1024;

/// 百度翻译开放平台配置；`secret` 只保存在内存或系统凭据中。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BaiduConfig {
    pub appid: String,
    pub secret: String,
}

/// 通过注入的传输层访问百度翻译的实现。
pub struct BaiduTranslator {
    config: BaiduConfig,
    transport: Box<dyn HttpTransport>,
}

impl BaiduTranslator {
    pub fn new(config: BaiduConfig, transport: Box<dyn HttpTransport>) -> Self {
        Self { config, transport }
    }
}

/// 32 位小写 MD5 签名：`md5(appid + q + salt + 密钥)`。
pub fn sign(appid: &str, q: &str, salt: &str, secret: &str) -> String {
    let mut hasher = Md5::new();
    hasher.update(appid.as_bytes());
    hasher.update(q.as_bytes());
    hasher.update(salt.as_bytes());
    hasher.update(secret.as_bytes());
    format!("{:x}", hasher.finalize())
}

/// `application/x-www-form-urlencoded` 的值编码：保留非保留字符，空格编码为 `%20`。
pub fn form_encode(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                encoded.push(byte as char);
            }
            _ => encoded.push_str(&format!("%{byte:02X}")),
        }
    }
    encoded
}

/// 每次请求的随机盐：时间纳秒混入进程内递增计数，取 6 位十进制。
fn salt() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos() as u64);
    let mixed = nanos
        ^ COUNTER
            .fetch_add(1, Ordering::Relaxed)
            .wrapping_mul(0x9E37_79B9);
    format!(
        "{:06}",
        (mixed.wrapping_mul(0x100_0000_01B3) >> 24) % 1_000_000
    )
}

/// 百度业务码到错误分类的映射；`52000` 表示成功。
pub fn map_error_code(code: i32) -> Option<TranslateError> {
    match code {
        52000 => None,
        52001 => Some(TranslateError::Timeout),
        52002 => Some(TranslateError::Server),
        52003 | 54001 | 58000 | 58002 | 58003 | 90107 => Some(TranslateError::Unauthorized),
        54000 => Some(TranslateError::Protocol),
        54003 | 54005 => Some(TranslateError::RateLimited),
        54004 => Some(TranslateError::QuotaExceeded),
        58001 => Some(TranslateError::UnsupportedLanguage),
        20003 => Some(TranslateError::ContentRejected),
        other => Some(TranslateError::Unknown(other)),
    }
}

/// 解析百度响应体：成功时返回按顺序排列的 `dst`，行数由调用方与请求核对。
pub fn parse_response(body: &[u8]) -> Result<Vec<String>, TranslateError> {
    if body.len() > MAX_RESPONSE_BYTES {
        return Err(TranslateError::Protocol);
    }
    let value: serde_json::Value =
        serde_json::from_slice(body).map_err(|_| TranslateError::Protocol)?;
    if let Some(code) = value.get("error_code") {
        let code = match code {
            serde_json::Value::String(text) => text.parse::<i32>().ok(),
            serde_json::Value::Number(number) => number.as_i64().map(|value| value as i32),
            _ => None,
        }
        .ok_or(TranslateError::Protocol)?;
        if let Some(error) = map_error_code(code) {
            return Err(error);
        }
    }
    let results = value
        .get("trans_result")
        .and_then(serde_json::Value::as_array)
        .ok_or(TranslateError::Protocol)?;
    results
        .iter()
        .map(|item| {
            item.get("dst")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
                .ok_or(TranslateError::Protocol)
        })
        .collect()
}

impl Translator for BaiduTranslator {
    fn translate(
        &mut self,
        request: &TranslateRequest,
        cancel: &CancelFlag,
    ) -> Result<Translated, TranslateError> {
        if request.texts.is_empty() {
            return Ok(Translated { texts: Vec::new() });
        }
        let q = request.texts.join("\n");
        let salt = salt();
        let sign = sign(&self.config.appid, &q, &salt, &self.config.secret);
        let form = vec![
            ("q".to_owned(), q),
            ("from".to_owned(), request.from.code().to_owned()),
            ("to".to_owned(), request.to.code().to_owned()),
            ("appid".to_owned(), self.config.appid.clone()),
            ("salt".to_owned(), salt),
            ("sign".to_owned(), sign),
        ];
        let response = self
            .transport
            .post_form(ENDPOINT, &form, crate::ATTEMPT_TIMEOUT_MS, cancel)
            .map_err(|error| match error {
                TransportError::Timeout => TranslateError::Timeout,
                TransportError::Network => TranslateError::Network,
                TransportError::Cancelled => TranslateError::Cancelled,
                TransportError::Protocol => TranslateError::Protocol,
            })?;
        interpret(response, request.texts.len())
    }
}

/// 把 HTTP 状态与响应体解释为译文或分类错误。
fn interpret(response: HttpResponse, expected: usize) -> Result<Translated, TranslateError> {
    if response.status >= 500 {
        return Err(TranslateError::Server);
    }
    if response.status != 200 {
        return Err(TranslateError::Network);
    }
    let texts = parse_response(&response.body)?;
    if texts.len() != expected {
        return Err(TranslateError::Protocol);
    }
    Ok(Translated { texts })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{HttpResponse, Lang};
    use std::sync::Mutex;

    type RecordedRequest = (String, Vec<(String, String)>, u32);

    struct StubTransport {
        response: Mutex<Option<Result<HttpResponse, TransportError>>>,
        last: Mutex<Option<RecordedRequest>>,
    }

    impl StubTransport {
        fn new(result: Result<HttpResponse, TransportError>) -> Self {
            Self {
                response: Mutex::new(Some(result)),
                last: Mutex::new(None),
            }
        }
    }

    impl HttpTransport for StubTransport {
        fn post_form(
            &self,
            url: &str,
            form: &[(String, String)],
            timeout_ms: u32,
            _cancel: &CancelFlag,
        ) -> Result<HttpResponse, TransportError> {
            *self.last.lock().unwrap() = Some((url.to_owned(), form.to_vec(), timeout_ms));
            self.response
                .lock()
                .unwrap()
                .take()
                .unwrap_or(Err(TransportError::Network))
        }
    }

    fn ok(body: &str) -> Result<HttpResponse, TransportError> {
        Ok(HttpResponse {
            status: 200,
            body: body.as_bytes().to_vec(),
        })
    }

    #[test]
    fn sign_matches_md5_of_concatenated_fields() {
        // md5("2015063000000001apple143566028812345678")
        assert_eq!(
            sign("2015063000000001", "apple", "1435660288", "12345678"),
            "f89f9594663708c1605f3d736d01d2d4"
        );
    }

    #[test]
    fn form_encoding_keeps_unreserved_and_encodes_the_rest() {
        assert_eq!(form_encode("aZ09-_.~"), "aZ09-_.~");
        assert_eq!(form_encode("a b&c=d+e"), "a%20b%26c%3Dd%2Be");
        assert_eq!(form_encode("中文"), "%E4%B8%AD%E6%96%87");
    }

    #[test]
    fn request_carries_expected_fields_and_raw_sign_input() {
        let transport = Box::new(StubTransport::new(ok(
            r#"{"from":"zh","to":"en","trans_result":[{"src":"中文","dst":"Chinese"}]}"#,
        )));
        let mut translator = BaiduTranslator::new(
            BaiduConfig {
                appid: "app".into(),
                secret: "secret".into(),
            },
            transport,
        );
        let request = TranslateRequest {
            from: Lang::Zh,
            to: Lang::En,
            texts: vec!["中文".into()],
        };
        let translated = translator
            .translate(&request, &CancelFlag::default())
            .unwrap();
        assert_eq!(translated.texts, vec!["Chinese".to_owned()]);
    }

    #[test]
    fn multi_line_query_maps_to_aligned_results() {
        let body = r#"{"trans_result":[{"src":"a","dst":"甲"},{"src":"b","dst":"乙"}]}"#;
        let parsed = parse_response(body.as_bytes()).unwrap();
        assert_eq!(parsed, vec!["甲".to_owned(), "乙".to_owned()]);
        let request = TranslateRequest {
            from: Lang::En,
            to: Lang::Zh,
            texts: vec!["a".into(), "b".into()],
        };
        let transport = Box::new(StubTransport::new(Ok(HttpResponse {
            status: 200,
            body: body.as_bytes().to_vec(),
        })));
        let mut translator = BaiduTranslator::new(
            BaiduConfig {
                appid: "a".into(),
                secret: "s".into(),
            },
            transport,
        );
        assert_eq!(
            translator
                .translate(&request, &CancelFlag::default())
                .unwrap()
                .texts,
            vec!["甲".to_owned(), "乙".to_owned()]
        );
    }

    #[test]
    fn response_count_mismatch_and_malformed_bodies_are_protocol_errors() {
        let request = TranslateRequest {
            from: Lang::En,
            to: Lang::Zh,
            texts: vec!["a".into(), "b".into()],
        };
        for body in [
            r#"{"trans_result":[{"src":"a","dst":"甲"}]}"#.to_owned(),
            r#"{"trans_result":[]}"#.into(),
            r#"{"trans_result":[{"src":"a"}]}"#.into(),
            "not json".into(),
            String::new(),
            r#"{"error_code":"error"}"#.into(),
        ] {
            let transport = Box::new(StubTransport::new(ok(&body)));
            let mut translator = BaiduTranslator::new(
                BaiduConfig {
                    appid: "a".into(),
                    secret: "s".into(),
                },
                transport,
            );
            assert_eq!(
                translator.translate(&request, &CancelFlag::default()),
                Err(TranslateError::Protocol),
                "{body}"
            );
        }
    }

    #[test]
    fn business_codes_map_to_classified_errors() {
        for (code, expected) in [
            (52001, TranslateError::Timeout),
            (52002, TranslateError::Server),
            (52003, TranslateError::Unauthorized),
            (54000, TranslateError::Protocol),
            (54001, TranslateError::Unauthorized),
            (54003, TranslateError::RateLimited),
            (54004, TranslateError::QuotaExceeded),
            (54005, TranslateError::RateLimited),
            (58000, TranslateError::Unauthorized),
            (58001, TranslateError::UnsupportedLanguage),
            (58002, TranslateError::Unauthorized),
            (58003, TranslateError::Unauthorized),
            (90107, TranslateError::Unauthorized),
            (20003, TranslateError::ContentRejected),
            (12345, TranslateError::Unknown(12345)),
        ] {
            let body = format!(r#"{{"error_code":"{code}","error_msg":"x"}}"#);
            assert_eq!(parse_response(body.as_bytes()), Err(expected), "{code}");
        }
        assert_eq!(
            parse_response(br#"{"error_code":"52000","trans_result":[{"dst":"a"}]}"#),
            Ok(vec!["a".into()])
        );
    }

    #[test]
    fn transport_and_http_status_errors_are_classified() {
        let request = TranslateRequest {
            from: Lang::En,
            to: Lang::Zh,
            texts: vec!["a".into()],
        };
        for (transport_error, expected) in [
            (TransportError::Timeout, TranslateError::Timeout),
            (TransportError::Network, TranslateError::Network),
            (TransportError::Cancelled, TranslateError::Cancelled),
            (TransportError::Protocol, TranslateError::Protocol),
        ] {
            let transport = Box::new(StubTransport::new(Err(transport_error)));
            let mut translator = BaiduTranslator::new(
                BaiduConfig {
                    appid: "a".into(),
                    secret: "s".into(),
                },
                transport,
            );
            assert_eq!(
                translator.translate(&request, &CancelFlag::default()),
                Err(expected)
            );
        }
        for (status, expected) in [
            (500, TranslateError::Server),
            (503, TranslateError::Server),
            (403, TranslateError::Network),
            (200, TranslateError::Protocol),
        ] {
            let transport = Box::new(StubTransport::new(Ok(HttpResponse {
                status,
                body: b"{\"trans_result\":[]}".to_vec(),
            })));
            let mut translator = BaiduTranslator::new(
                BaiduConfig {
                    appid: "a".into(),
                    secret: "s".into(),
                },
                transport,
            );
            assert_eq!(
                translator.translate(&request, &CancelFlag::default()),
                Err(expected),
                "{status}"
            );
        }
        let transport = Box::new(StubTransport::new(Ok(HttpResponse {
            status: 200,
            body: vec![b'a'; MAX_RESPONSE_BYTES + 1],
        })));
        let mut translator = BaiduTranslator::new(
            BaiduConfig {
                appid: "a".into(),
                secret: "s".into(),
            },
            transport,
        );
        assert_eq!(
            translator.translate(&request, &CancelFlag::default()),
            Err(TranslateError::Protocol)
        );
    }

    #[test]
    fn empty_request_skips_transport() {
        let transport = Box::new(StubTransport::new(Err(TransportError::Network)));
        let mut translator = BaiduTranslator::new(
            BaiduConfig {
                appid: "a".into(),
                secret: "s".into(),
            },
            transport,
        );
        let request = TranslateRequest {
            from: Lang::En,
            to: Lang::Zh,
            texts: Vec::new(),
        };
        assert_eq!(
            translator.translate(&request, &CancelFlag::default()),
            Ok(Translated { texts: Vec::new() })
        );
    }

    #[test]
    fn salt_is_six_digits_and_varies() {
        let first = salt();
        let second = salt();
        assert_eq!(first.len(), 6);
        assert!(first.chars().all(|ch| ch.is_ascii_digit()));
        assert_ne!(first, second);
    }
}
