//! 谷歌免密钥翻译接口（`clients5.google.com` 网页端点，非官方公开约定）。
//!
//! 只用于没有百度密钥时的可用后验；接口可能限流或变更。客户端字段与语言
//! 方向必须放在 URL 查询串中，待翻译文本放在表单的重复 `q` 字段里；响应为
//! 字符串数组（显式源语言）或 `[译文, 检测语言]` 嵌套数组（自动检测）。

use crate::{
    CancelFlag, HttpResponse, HttpTransport, Lang, TranslateError, TranslateRequest, Translated,
    Translator, TransportError,
};

/// 谷歌免密钥翻译接口地址。
pub const GOOGLE_ENDPOINT: &str = "https://clients5.google.com/translate_a/t";

/// 响应体读取上限，与百度适配器一致。
const MAX_RESPONSE_BYTES: usize = 1024 * 1024;

/// 将内部语言映射为谷歌使用的语言代码。
fn google_code(lang: Lang) -> &'static str {
    match lang {
        Lang::Zh => "zh-CN",
        Lang::En => "en",
        Lang::Ja => "ja",
        Lang::Ko => "ko",
    }
}

/// 通过注入的传输层访问谷歌免密钥端点的实现。
pub struct GoogleTranslator {
    transport: Box<dyn HttpTransport>,
}

impl GoogleTranslator {
    pub fn new(transport: Box<dyn HttpTransport>) -> Self {
        Self { transport }
    }
}

impl Translator for GoogleTranslator {
    fn translate(
        &mut self,
        request: &TranslateRequest,
        cancel: &CancelFlag,
    ) -> Result<Translated, TranslateError> {
        if request.texts.is_empty() {
            return Ok(Translated { texts: Vec::new() });
        }
        let url = format!(
            "{GOOGLE_ENDPOINT}?client=dict-chrome-ex&sl={}&tl={}",
            google_code(request.from),
            google_code(request.to)
        );
        let form = request
            .texts
            .iter()
            .map(|text| ("q".to_owned(), text.clone()))
            .collect::<Vec<_>>();
        let response = self
            .transport
            .post_form(&url, &form, crate::ATTEMPT_TIMEOUT_MS, cancel)
            .map_err(|error| match error {
                TransportError::Timeout => TranslateError::Timeout,
                TransportError::Network => TranslateError::Network,
                TransportError::Cancelled => TranslateError::Cancelled,
                TransportError::Protocol => TranslateError::Protocol,
            })?;
        interpret(response, request.texts.len())
    }
}

/// 解析谷歌响应：支持 `["译文"]` 与 `[["译文","检测语言"]]` 两种形态。
pub fn parse_response(body: &[u8]) -> Result<Vec<String>, TranslateError> {
    if body.len() > MAX_RESPONSE_BYTES {
        return Err(TranslateError::Protocol);
    }
    let value: serde_json::Value =
        serde_json::from_slice(body).map_err(|_| TranslateError::Protocol)?;
    let items = value.as_array().ok_or(TranslateError::Protocol)?;
    let mut texts = Vec::with_capacity(items.len());
    for item in items {
        match item {
            serde_json::Value::String(text) => texts.push(text.clone()),
            serde_json::Value::Array(parts) => {
                let first = parts
                    .first()
                    .and_then(serde_json::Value::as_str)
                    .ok_or(TranslateError::Protocol)?;
                texts.push(first.to_owned());
            }
            _ => return Err(TranslateError::Protocol),
        }
    }
    Ok(texts)
}

/// 把 HTTP 状态与响应体解释为译文或分类错误。
fn interpret(response: HttpResponse, expected: usize) -> Result<Translated, TranslateError> {
    if response.status >= 500 {
        return Err(TranslateError::Server);
    }
    if response.status == 429 {
        return Err(TranslateError::RateLimited);
    }
    if response.status != 200 {
        return Err(TranslateError::Protocol);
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
    use crate::HttpResponse;
    use std::sync::{Arc, Mutex};

    type RecordedRequest = (String, Vec<(String, String)>, u32);

    struct StubTransport {
        response: Mutex<Option<Result<HttpResponse, TransportError>>>,
        last: Arc<Mutex<Option<RecordedRequest>>>,
    }

    impl StubTransport {
        fn new(result: Result<HttpResponse, TransportError>) -> Self {
            Self {
                response: Mutex::new(Some(result)),
                last: Arc::new(Mutex::new(None)),
            }
        }

        fn last(&self) -> Arc<Mutex<Option<RecordedRequest>>> {
            Arc::clone(&self.last)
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

    fn request(from: Lang, to: Lang, texts: &[&str]) -> TranslateRequest {
        TranslateRequest {
            from,
            to,
            texts: texts.iter().map(|text| (*text).to_owned()).collect(),
        }
    }

    #[test]
    fn sends_query_params_in_url_and_texts_as_repeated_q() {
        let stub = StubTransport::new(ok(r#"["Hello","world"]"#));
        let last = stub.last();
        let mut translator = GoogleTranslator::new(Box::new(stub));
        let translated = translator
            .translate(
                &request(Lang::Zh, Lang::En, &["你好", "世界"]),
                &CancelFlag::default(),
            )
            .unwrap();
        assert_eq!(translated.texts, ["Hello", "world"]);
        let recorded = last.lock().unwrap().clone().unwrap();
        assert_eq!(
            recorded.0,
            "https://clients5.google.com/translate_a/t?client=dict-chrome-ex&sl=zh-CN&tl=en"
        );
        assert_eq!(
            recorded.1,
            vec![
                ("q".to_owned(), "你好".to_owned()),
                ("q".to_owned(), "世界".to_owned())
            ]
        );
        assert_eq!(recorded.2, crate::ATTEMPT_TIMEOUT_MS);
    }

    #[test]
    fn maps_language_codes_for_all_supported_languages() {
        assert_eq!(google_code(Lang::Zh), "zh-CN");
        assert_eq!(google_code(Lang::En), "en");
        assert_eq!(google_code(Lang::Ja), "ja");
        assert_eq!(google_code(Lang::Ko), "ko");
        for (from, to) in [
            (Lang::En, Lang::Zh),
            (Lang::Ja, Lang::Ko),
            (Lang::Ko, Lang::En),
        ] {
            let transport = Box::new(StubTransport::new(ok(r#"["x"]"#)));
            let mut translator = GoogleTranslator::new(transport);
            translator
                .translate(&request(from, to, &["x"]), &CancelFlag::default())
                .unwrap();
        }
    }

    #[test]
    fn parses_flat_and_nested_response_shapes() {
        assert_eq!(
            parse_response(br#"["Hello"]"#).unwrap(),
            vec!["Hello".to_owned()]
        );
        assert_eq!(
            parse_response(br#"["Hello","world"]"#).unwrap(),
            vec!["Hello".to_owned(), "world".to_owned()]
        );
        assert_eq!(
            parse_response(br#"[["Hello","zh-CN"],["world","zh-CN"]]"#).unwrap(),
            vec!["Hello".to_owned(), "world".to_owned()]
        );
    }

    #[test]
    fn rejects_malformed_or_unexpected_responses() {
        for body in [
            b"not json".as_slice(),
            b"",
            br#"{"error":"x"}"#,
            br#"[123]"#,
            br#"[[]]"#,
        ] {
            assert!(
                parse_response(body).is_err(),
                "{}",
                String::from_utf8_lossy(body)
            );
        }
        let big = vec![b' '; MAX_RESPONSE_BYTES + 1];
        assert_eq!(parse_response(&big), Err(TranslateError::Protocol));
    }

    #[test]
    fn rejects_response_count_mismatch() {
        assert_eq!(parse_response(b"[]"), Ok(Vec::new()));
        let transport = Box::new(StubTransport::new(ok(r#"["only one"]"#)));
        let mut translator = GoogleTranslator::new(transport);
        assert_eq!(
            translator.translate(
                &request(Lang::Zh, Lang::En, &["一", "二"]),
                &CancelFlag::default()
            ),
            Err(TranslateError::Protocol)
        );
    }

    #[test]
    fn maps_http_status_and_transport_errors() {
        for (response, expected) in [
            (
                Ok(HttpResponse {
                    status: 429,
                    body: Vec::new(),
                }),
                TranslateError::RateLimited,
            ),
            (
                Ok(HttpResponse {
                    status: 500,
                    body: Vec::new(),
                }),
                TranslateError::Server,
            ),
            (
                Ok(HttpResponse {
                    status: 403,
                    body: Vec::new(),
                }),
                TranslateError::Protocol,
            ),
            (Err(TransportError::Timeout), TranslateError::Timeout),
            (Err(TransportError::Network), TranslateError::Network),
            (Err(TransportError::Cancelled), TranslateError::Cancelled),
            (Err(TransportError::Protocol), TranslateError::Protocol),
        ] {
            let transport = Box::new(StubTransport::new(response));
            let mut translator = GoogleTranslator::new(transport);
            assert_eq!(
                translator.translate(
                    &request(Lang::En, Lang::Zh, &["hello"]),
                    &CancelFlag::default()
                ),
                Err(expected)
            );
        }
    }

    #[test]
    fn empty_request_does_not_call_transport() {
        let transport = Box::new(StubTransport::new(Err(TransportError::Network)));
        let mut translator = GoogleTranslator::new(transport);
        let translated = translator
            .translate(&request(Lang::En, Lang::Zh, &[]), &CancelFlag::default())
            .unwrap();
        assert!(translated.texts.is_empty());
    }
}
