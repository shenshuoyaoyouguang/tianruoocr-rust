//! 只导入旧版 OCR2 检测参数，支持 UTF-8、UTF-8 BOM、UTF-16 LE/BE。
//! 预览保留原值供对比；异步读取只展示最后一次请求，不写入源文件。

use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    str::FromStr,
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
};

use roxmltree::{Document, Node};
use tianruo_core::OcrOptions;
use tianruo_paddle_ocr::MAX_DETECTION_SIDE;

/// 从 OCR2 节读取的四项可选检测参数；缺失项沿用当前会话。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LegacyConfig {
    pub det_limit_side_len: Option<u32>,
    pub det_box_score_threshold: Option<f32>,
    pub det_binary_threshold: Option<f32>,
    pub det_unclip_ratio: Option<f32>,
}

impl LegacyConfig {
    /// 把旧版无限边长或超过上限的边长限制到检测器的安全上限。
    pub fn detection_limit(self) -> Option<u32> {
        // 旧版用 0 表示不缩小；新检测器始终保留安全上限。
        self.det_limit_side_len.map(|side| match side {
            1..=MAX_DETECTION_SIDE => side,
            _ => MAX_DETECTION_SIDE,
        })
    }

    /// 合并到当前会话，未提供的参数不会被默认值覆盖。
    pub fn apply_to(self, current: OcrOptions) -> OcrOptions {
        OcrOptions {
            det_limit_side_len: self.detection_limit().unwrap_or(current.det_limit_side_len),
            det_box_score_threshold: self
                .det_box_score_threshold
                .unwrap_or(current.det_box_score_threshold),
            det_binary_threshold: self
                .det_binary_threshold
                .unwrap_or(current.det_binary_threshold),
            det_unclip_ratio: self.det_unclip_ratio.unwrap_or(current.det_unclip_ratio),
        }
    }
}

const PARAMETER_KEYS: [&str; 4] = ["maxSideLen", "boxScoreThresh", "boxThresh", "unClipRatio"];

/// 对比卡的一项；旧值保留配置中的文本，缺失项为 None，应用值使用实际数值。
#[derive(Clone, Debug, PartialEq, Eq)]
// T07B 接线对比卡后可以去掉此临时标记。
#[allow(dead_code)]
pub struct ParameterComparison {
    pub key: &'static str,
    pub old_value: Option<String>,
    pub applied_value: String,
    pub adjusted_by_limit: bool,
}

/// 四项检测参数的实际应用结果；调整标记包含 0→4000 与超上限回退。
#[derive(Clone, Debug, PartialEq)]
// T07B 接线对比卡后可以去掉此临时标记。
#[allow(dead_code)]
pub struct LegacyComparison {
    pub applied: OcrOptions,
    pub parameters: [ParameterComparison; 4],
    pub adjusted_by_limit: bool,
}

#[derive(Debug, Default)]
struct ReadData {
    config: LegacyConfig,
    original_values: [Option<String>; 4],
}

#[derive(Debug)]
struct ReadError {
    status: &'static str,
    field: Option<&'static str>,
}

impl ReadError {
    fn new(status: &'static str) -> Self {
        Self {
            status,
            field: None,
        }
    }

    fn field(status: &'static str, field: &'static str) -> Self {
        Self {
            status,
            field: Some(field),
        }
    }

    fn detail(&self) -> String {
        match self.field {
            Some(field) => format!("{field}：{}", self.status),
            None => self.status.into(),
        }
    }
}

fn parameter<T: FromStr>(section: Node<'_, '_>, key: &'static str) -> Result<Option<T>, ReadError> {
    let mut entries = section
        .children()
        .filter(|node| node.has_tag_name("add") && node.attribute("key") == Some(key));
    let Some(entry) = entries.next() else {
        return Ok(None);
    };
    if entries.next().is_some() {
        return Err(ReadError::field("OCR2 中的检测参数重复", key));
    }
    let value = entry
        .attribute("value")
        .ok_or_else(|| ReadError::field("OCR2 检测参数缺少值", key))?;
    // 旧版使用用户的小数分隔符；整数字段仍拒绝小数。
    value
        .trim()
        .replacen(',', ".", 1)
        .parse()
        .map(Some)
        .map_err(|_| ReadError::field("OCR2 检测参数格式无效", key))
}

const MAX_BYTES: u64 = 1024 * 1024;
type ReadResult = Result<ReadData, ReadError>;

fn decode(bytes: &[u8]) -> Result<String, ReadError> {
    const INVALID_ENCODING: &str = "旧版配置编码无效，请使用 UTF-8 或带 BOM 的 UTF-16";
    let invalid = || ReadError::new(INVALID_ENCODING);
    let text = if bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]) {
        let little_endian = bytes.starts_with(&[0xff, 0xfe]);
        let data = &bytes[2..];
        let (pairs, remaining) = data.as_chunks::<2>();
        if !remaining.is_empty() {
            return Err(invalid());
        }
        let units = pairs.iter().map(|pair| {
            if little_endian {
                u16::from_le_bytes([pair[0], pair[1]])
            } else {
                u16::from_be_bytes([pair[0], pair[1]])
            }
        });
        char::decode_utf16(units)
            .collect::<Result<String, _>>()
            .map_err(|_| invalid())?
    } else {
        let data = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
        std::str::from_utf8(data).map_err(|_| invalid())?.into()
    };
    if text.trim().is_empty() {
        return Err(ReadError::new("旧版配置文件为空"));
    }
    Ok(text)
}

fn read_data(path: &Path) -> ReadResult {
    const UNREADABLE: &str = "无法读取配置文件";
    const TOO_LARGE: &str = "旧版配置文件超过 1 MiB";
    let file = File::open(path).map_err(|_| ReadError::new(UNREADABLE))?;
    if file
        .metadata()
        .map_err(|_| ReadError::new(UNREADABLE))?
        .len()
        > MAX_BYTES
    {
        return Err(ReadError::new(TOO_LARGE));
    }
    // 文件在检查大小后仍可能增长，读取时也限制字节数。
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| ReadError::new(UNREADABLE))?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(ReadError::new(TOO_LARGE));
    }
    parse_data(&decode(&bytes)?)
}

#[derive(Default)]
enum AfterRead {
    #[default]
    Discard,
    Show,
    Retry(PathBuf),
}

/// 只展示最后一次读取请求的预览；`clear()` 同时清除错误、原值和待展示结果。
#[derive(Default)]
pub struct Preview {
    reading: Option<Receiver<ReadResult>>,
    after_read: AfterRead,
    pub config: Option<LegacyConfig>,
    pub status: Option<&'static str>,
    /// 包含具体 OCR2 字段名的中文原因；不回显其它节或未支持字段的内容。
    pub error: Option<String>,
    original_values: [Option<String>; 4],
}

impl Preview {
    /// 清空预览并丢弃正在读取的旧请求；不会阻塞等待线程。
    pub fn clear(&mut self) {
        self.after_read = AfterRead::Discard;
        self.config = None;
        self.status = None;
        self.error = None;
        self.original_values = Default::default();
    }

    /// 请求读取文件；已有读取时仅保留最新的替换请求。
    pub fn request(&mut self, path: PathBuf) {
        self.clear();
        self.status = Some("正在读取旧版配置…");
        if self.reading.is_some() {
            self.after_read = AfterRead::Retry(path);
            return;
        }
        let (tx, rx) = mpsc::sync_channel(1);
        match thread::Builder::new()
            .name("tianruo-legacy".into())
            .spawn(move || {
                let _ = tx.send(read_data(&path));
            }) {
            Ok(_) => {
                self.reading = Some(rx);
                self.after_read = AfterRead::Show;
            }
            Err(_) => {
                self.status = Some("无法启动配置读取线程");
                self.error = self.status.map(str::to_owned);
            }
        }
    }

    /// 轮询读取结果；返回 true 表示仍有读取需要继续轮询。
    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.reading else {
            return false;
        };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return true,
            Err(TryRecvError::Disconnected) => Err(ReadError::new("配置读取线程已停止")),
        };
        self.reading = None;
        match std::mem::take(&mut self.after_read) {
            AfterRead::Discard => {}
            AfterRead::Retry(path) => self.request(path),
            AfterRead::Show => match result {
                Ok(data) => {
                    self.config = Some(data.config);
                    self.original_values = data.original_values;
                    self.error = None;
                    self.status = Some("旧版 OCR2 参数已读取，请确认后应用");
                }
                Err(error) => {
                    self.status = Some(error.status);
                    self.error = Some(error.detail());
                }
            },
        }
        self.reading.is_some()
    }

    /// 根据此刻的会话参数生成对比，缺失项保留 current 对应值。
    ///
    /// T07B 在 `poll()` 后调用 `preview.comparison(current_options)` 展示四行；
    /// 确认应用时使用返回值的 `applied`。原值为 None 代表该项未导入。
    // T07B 接线对比卡后可以去掉此临时标记。
    #[allow(dead_code)]
    pub fn comparison(&self, current: OcrOptions) -> Option<LegacyComparison> {
        let config = self.config?;
        let applied = config.apply_to(current);
        let adjusted_by_limit = config
            .det_limit_side_len
            .is_some_and(|side| Some(side) != config.detection_limit());
        let fallback_values = [
            config.det_limit_side_len.map(|value| value.to_string()),
            config
                .det_box_score_threshold
                .map(|value| value.to_string()),
            config.det_binary_threshold.map(|value| value.to_string()),
            config.det_unclip_ratio.map(|value| value.to_string()),
        ];
        let applied_values = [
            applied.det_limit_side_len.to_string(),
            applied.det_box_score_threshold.to_string(),
            applied.det_binary_threshold.to_string(),
            applied.det_unclip_ratio.to_string(),
        ];
        Some(LegacyComparison {
            applied,
            parameters: std::array::from_fn(|index| ParameterComparison {
                key: PARAMETER_KEYS[index],
                old_value: self.original_values[index]
                    .clone()
                    .or_else(|| fallback_values[index].clone()),
                applied_value: applied_values[index].clone(),
                adjusted_by_limit: index == 0 && adjusted_by_limit,
            }),
            adjusted_by_limit,
        })
    }
}

fn parse_data(xml: &str) -> ReadResult {
    let document = Document::parse(xml).map_err(|_| ReadError::new("旧版配置 XML 格式无效"))?;
    let root = document.root_element();
    if !root.has_tag_name("configuration") {
        return Err(ReadError::new("旧版配置缺少 configuration 根节点"));
    }
    let mut sections = root.children().filter(|node| node.has_tag_name("OCR2"));
    let section = sections
        .next()
        .ok_or_else(|| ReadError::new("旧版配置缺少 OCR2 节"))?;
    if sections.next().is_some() {
        return Err(ReadError::new("旧版配置存在重复的 OCR2 节"));
    }
    let config = LegacyConfig {
        det_limit_side_len: parameter(section, "maxSideLen")?,
        det_box_score_threshold: parameter(section, "boxScoreThresh")?,
        det_binary_threshold: parameter(section, "boxThresh")?,
        det_unclip_ratio: parameter(section, "unClipRatio")?,
    };
    if config == LegacyConfig::default() {
        return Err(ReadError::new("OCR2 中没有可导入的检测参数"));
    }
    if config.det_limit_side_len.is_some_and(|side| side > 99_999) {
        return Err(ReadError::field(
            "旧版 OCR2 边长必须在 0 到 99999 之间",
            "maxSideLen",
        ));
    }
    if let Err(_error) = config.apply_to(OcrOptions::default()).validate() {
        let field = if config
            .det_box_score_threshold
            .is_some_and(|value| !(0.0..=1.0).contains(&value))
        {
            "boxScoreThresh"
        } else if config
            .det_binary_threshold
            .is_some_and(|value| !(0.0..=1.0).contains(&value))
        {
            "boxThresh"
        } else {
            "unClipRatio"
        };
        return Err(ReadError::field(
            "OCR2 阈值必须在 0 到 1 之间，扩张比例必须为有限正数",
            field,
        ));
    }
    let original_values = PARAMETER_KEYS.map(|key| {
        section
            .children()
            .find(|node| node.has_tag_name("add") && node.attribute("key") == Some(key))
            .and_then(|node| node.attribute("value"))
            .map(str::to_owned)
    });
    Ok(ReadData {
        config,
        original_values,
    })
}

#[cfg(test)]
fn parse(xml: &str) -> Result<LegacyConfig, &'static str> {
    parse_data(xml)
        .map(|data| data.config)
        .map_err(|error| error.status)
}

#[cfg(test)]
fn read(path: &Path) -> Result<LegacyConfig, &'static str> {
    read_data(path)
        .map(|data| data.config)
        .map_err(|error| error.status)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_discards_edits_and_only_reads_the_latest_replacement() {
        let (tx, rx) = mpsc::sync_channel(1);
        let mut preview = Preview {
            reading: Some(rx),
            after_read: AfterRead::Show,
            ..Default::default()
        };
        assert!(preview.poll());
        preview.clear();
        tx.send(Ok(ReadData::default())).unwrap();
        assert!(!preview.poll());
        assert_eq!(preview.config, None);
        assert_eq!(preview.status, None);

        let path = std::env::temp_dir().join(format!("tianruo-legacy-{}.xml", std::process::id()));
        std::fs::write(
            &path,
            "<configuration><OCR2><add key='maxSideLen' value='800'/></OCR2></configuration>",
        )
        .unwrap();
        preview.request(path.with_extension("missing"));
        preview.request(path.with_extension("also-missing"));
        preview.request(path.clone());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while preview.poll() {
            assert!(std::time::Instant::now() < deadline);
            assert_eq!(preview.config, None);
            assert_eq!(preview.status, Some("正在读取旧版配置…"));
            thread::yield_now();
        }
        assert_eq!(preview.config.unwrap().det_limit_side_len, Some(800));
        preview.clear();
        assert_eq!(preview.config, None);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn rejects_oversized_missing_and_malformed_files() {
        let path =
            std::env::temp_dir().join(format!("tianruo-oversized-{}.xml", std::process::id()));
        File::create(&path).unwrap().set_len(MAX_BYTES + 1).unwrap();
        assert_eq!(read(&path), Err("旧版配置文件超过 1 MiB"));
        std::fs::write(&path, "<invalid>").unwrap();
        assert_eq!(read(&path), Err("旧版配置 XML 格式无效"));
        std::fs::remove_file(&path).unwrap();
        assert_eq!(read(&path), Err("无法读取配置文件"));
    }

    #[test]
    fn reads_only_ocr2_detection_parameters() {
        let xml = r#"<?xml version="1.0" encoding="utf-8"?>
            <configuration>
              <OCR><add key="maxSideLen" value="99"/></OCR>
              <OCR2>
                <add key="maxSideLen" value="4000"/>
                <add key="boxScoreThresh" value="0.65"/>
                <add key="boxThresh" value="0.3"/>
                <add key="unClipRatio" value="1.5"/>
                <add key="numThread" value="ignored"/>
              </OCR2>
              <翻译API_百度><add key="secret" value="redacted"/></翻译API_百度>
            </configuration>"#;
        assert_eq!(
            parse(xml).unwrap(),
            LegacyConfig {
                det_limit_side_len: Some(4000),
                det_box_score_threshold: Some(0.65),
                det_binary_threshold: Some(0.3),
                det_unclip_ratio: Some(1.5),
            }
        );
    }

    #[test]
    fn ignores_non_ocr2_values_without_parsing_or_importing_them() {
        let xml = r#"
            <configuration>
              <配置><add key="记录数目" value="not-a-number"/></配置>
              <其他特性><add key="secret" value="do-not-read"/></其他特性>
              <OCR2><add key="maxSideLen" value="1024"/></OCR2>
            </configuration>
        "#;
        assert_eq!(
            parse(xml).unwrap(),
            LegacyConfig {
                det_limit_side_len: Some(1024),
                ..Default::default()
            }
        );
    }

    #[test]
    fn accepts_decimal_commas_in_legacy_float_fields() {
        let xml = "<configuration><OCR2>
            <add key='boxScoreThresh' value='0,650'/>
            <add key='boxThresh' value='0,3'/>
            <add key='unClipRatio' value='1,5'/>
            </OCR2></configuration>";
        let config = parse(xml).unwrap();
        assert_eq!(config.det_box_score_threshold, Some(0.65));
        assert_eq!(config.det_binary_threshold, Some(0.3));
        assert_eq!(config.det_unclip_ratio, Some(1.5));
    }

    #[test]
    fn missing_fields_keep_session_values() {
        let current = OcrOptions {
            det_limit_side_len: 1234,
            det_box_score_threshold: 0.75,
            det_binary_threshold: 0.25,
            det_unclip_ratio: 2.0,
        };
        let config =
            parse("<configuration><OCR2><add value='0' key='boxThresh'/></OCR2></configuration>")
                .unwrap();
        assert_eq!(
            config,
            LegacyConfig {
                det_binary_threshold: Some(0.0),
                ..Default::default()
            }
        );
        assert_eq!(
            config.apply_to(current),
            OcrOptions {
                det_binary_threshold: 0.0,
                ..current
            }
        );
    }

    #[test]
    fn legacy_side_limits_preserve_the_original_for_preview_and_cap_detection() {
        for (side, expected) in [
            (0, 4000),
            (1, 1),
            (3999, 3999),
            (4000, 4000),
            (4001, 4000),
            (99999, 4000),
        ] {
            let xml = format!(
                "<configuration><OCR2><add key='maxSideLen' value='{side}'/></OCR2></configuration>"
            );
            let config = parse(&xml).unwrap();
            assert_eq!(config.det_limit_side_len, Some(side));
            assert_eq!(
                config.apply_to(OcrOptions::default()).det_limit_side_len,
                expected
            );
        }
    }

    #[test]
    fn rejects_sections_without_supported_parameters() {
        for entries in ["", "<add key='padding' value='50'/>"] {
            let xml = format!("<configuration><OCR2>{entries}</OCR2></configuration>");
            assert_eq!(parse(&xml), Err("OCR2 中没有可导入的检测参数"));
        }
    }

    #[test]
    fn rejects_invalid_import_without_echoing_values() {
        for (key, value) in [
            ("maxSideLen", "-1"),
            ("maxSideLen", "100000"),
            ("maxSideLen", "1,024"),
            ("boxScoreThresh", "1.1"),
            ("boxScoreThresh", "1,1"),
            ("boxThresh", "0,3.0"),
            ("unClipRatio", "1,5,0"),
            ("boxThresh", "-0.1"),
            ("boxThresh", "NaN"),
            ("unClipRatio", "0"),
            ("unClipRatio", "inf"),
            ("unClipRatio", "redacted"),
        ] {
            let xml = format!(
                "<configuration><OCR2><add key='padding' value='redacted'/><add key='{key}' value='{value}'/></OCR2></configuration>"
            );
            assert!(!parse(&xml).unwrap_err().contains("redacted"));
        }
        for entries in [
            "<add key='boxThresh'/>",
            "<add key='boxThresh' value='0.1'/><add key='boxThresh' value='0.2'/>",
            "<redacted>",
        ] {
            let xml = format!(
                "<configuration><OCR2><add key='maxSideLen' value='1024'/>{entries}</OCR2></configuration>"
            );
            assert!(!parse(&xml).unwrap_err().contains("redacted"));
        }
    }

    struct TestConfig(PathBuf);

    impl TestConfig {
        fn new(label: &str) -> Self {
            static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            Self(std::env::temp_dir().join(format!(
                "tianruo-legacy-{label}-{}-{id}.Config",
                std::process::id()
            )))
        }
    }

    impl Drop for TestConfig {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    fn preview_from(result: ReadResult) -> Preview {
        let (tx, rx) = mpsc::sync_channel(1);
        tx.send(result).unwrap();
        let mut preview = Preview {
            reading: Some(rx),
            after_read: AfterRead::Show,
            ..Default::default()
        };
        assert!(!preview.poll());
        preview
    }

    fn comparison_xml(side: u32) -> String {
        format!(
            "<?xml version='1.0' encoding='utf-8'?>\n<configuration><备注>中文😀</备注><OCR2>\n\
            <add key='maxSideLen' value='{side}'/>\n\
            <add key='boxScoreThresh' value=' 0,650 '/>\n\
            <add key='boxThresh' value='0.30'/>\n\
            <add key='unClipRatio' value='1,500'/>\n\
            </OCR2></configuration>"
        )
    }

    #[test]
    fn reads_utf8_bom_and_both_utf16_encodings_with_identical_parameters() {
        let file = TestConfig::new("encodings");
        let xml = comparison_xml(0);
        let expected = parse(&xml).unwrap();
        let mut utf8_bom = vec![0xef, 0xbb, 0xbf];
        utf8_bom.extend_from_slice(xml.as_bytes());
        let mut utf16_le = vec![0xff, 0xfe];
        let mut utf16_be = vec![0xfe, 0xff];
        for unit in xml.encode_utf16() {
            utf16_le.extend_from_slice(&unit.to_le_bytes());
            utf16_be.extend_from_slice(&unit.to_be_bytes());
        }
        for bytes in [xml.into_bytes(), utf8_bom, utf16_le, utf16_be] {
            std::fs::write(&file.0, bytes).unwrap();
            let data = read_data(&file.0).unwrap();
            assert_eq!(data.config, expected);
            assert_eq!(data.config.detection_limit(), Some(4000));
            let preview = preview_from(Ok(data));
            let comparison = preview.comparison(OcrOptions::default()).unwrap();
            assert_eq!(comparison.applied.det_limit_side_len, 4000);
            assert!(comparison.adjusted_by_limit);
            assert_eq!(
                comparison.parameters[1].old_value.as_deref(),
                Some(" 0,650 ")
            );
            assert_eq!(comparison.applied.det_box_score_threshold, 0.65);
            assert_eq!(comparison.applied.det_binary_threshold, 0.3);
            assert_eq!(comparison.applied.det_unclip_ratio, 1.5);
        }
    }

    #[test]
    fn rejects_invalid_encodings_truncated_utf16_and_unpaired_surrogates() {
        let file = TestConfig::new("invalid-encoding");
        for bytes in [
            &[0xff][..],
            &[0x80, 0x81],
            &[0xff, 0xfe, 0x00],
            &[0xfe, 0xff, 0x00],
            &[0xff, 0xfe, 0x00, 0xd8],
            &[0xfe, 0xff, 0xdc, 0x00],
        ] {
            std::fs::write(&file.0, bytes).unwrap();
            let preview = preview_from(read_data(&file.0));
            assert!(preview.status.unwrap().contains("编码"));
            assert!(preview.error.as_deref().unwrap().contains("编码"));
            assert!(preview.config.is_none());
            assert!(preview.comparison(OcrOptions::default()).is_none());
        }
    }

    #[test]
    fn rejects_empty_files_and_bom_only_files_with_a_clear_reason() {
        let file = TestConfig::new("empty");
        for bytes in [
            &[][..],
            &[0xef, 0xbb, 0xbf],
            &[0xff, 0xfe],
            &[0xfe, 0xff],
            b" \r\n",
        ] {
            std::fs::write(&file.0, bytes).unwrap();
            let preview = preview_from(read_data(&file.0));
            assert_eq!(preview.status, Some("旧版配置文件为空"));
            assert_eq!(preview.error.as_deref(), Some("旧版配置文件为空"));
        }
    }

    #[test]
    fn comparison_preserves_original_text_and_marks_only_capped_side_lengths() {
        for (side, applied, adjusted) in [
            (0, 4000, true),
            (1200, 1200, false),
            (4000, 4000, false),
            (4001, 4000, true),
        ] {
            let preview = preview_from(parse_data(&comparison_xml(side)));
            let comparison = preview.comparison(OcrOptions::default()).unwrap();
            assert_eq!(comparison.adjusted_by_limit, adjusted);
            assert_eq!(comparison.applied.det_limit_side_len, applied);
            assert_eq!(
                comparison.parameters,
                [
                    ParameterComparison {
                        key: "maxSideLen",
                        old_value: Some(side.to_string()),
                        applied_value: applied.to_string(),
                        adjusted_by_limit: adjusted
                    },
                    ParameterComparison {
                        key: "boxScoreThresh",
                        old_value: Some(" 0,650 ".into()),
                        applied_value: "0.65".into(),
                        adjusted_by_limit: false
                    },
                    ParameterComparison {
                        key: "boxThresh",
                        old_value: Some("0.30".into()),
                        applied_value: "0.3".into(),
                        adjusted_by_limit: false
                    },
                    ParameterComparison {
                        key: "unClipRatio",
                        old_value: Some("1,500".into()),
                        applied_value: "1.5".into(),
                        adjusted_by_limit: false
                    },
                ]
            );
        }
    }

    #[test]
    fn comparison_uses_current_session_for_missing_fields_and_supports_existing_config_assignment()
    {
        let preview = preview_from(parse_data(
            "<configuration><OCR2><add key='boxThresh' value='0.2'/></OCR2></configuration>",
        ));
        for current in [
            OcrOptions::default(),
            OcrOptions {
                det_limit_side_len: 2048,
                det_box_score_threshold: 0.8,
                det_binary_threshold: 0.4,
                det_unclip_ratio: 2.5,
            },
        ] {
            let comparison = preview.comparison(current).unwrap();
            assert_eq!(
                comparison.applied,
                OcrOptions {
                    det_binary_threshold: 0.2,
                    ..current
                }
            );
            assert_eq!(comparison.parameters[0].old_value, None);
            assert_eq!(
                comparison.parameters[0].applied_value,
                current.det_limit_side_len.to_string()
            );
            assert_eq!(comparison.parameters[1].old_value, None);
            assert_eq!(comparison.parameters[3].old_value, None);
            assert!(!comparison.adjusted_by_limit);
        }
        let preview = Preview {
            config: Some(LegacyConfig {
                det_limit_side_len: Some(0),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert_eq!(
            preview
                .comparison(OcrOptions::default())
                .unwrap()
                .parameters[0]
                .old_value
                .as_deref(),
            Some("0")
        );
    }

    #[test]
    fn preview_errors_name_the_field_and_clear_discards_errors_and_comparison() {
        for (key, value) in [
            ("boxThresh", "NaN"),
            ("unClipRatio", "inf"),
            ("maxSideLen", "100000"),
            ("boxScoreThresh", "bad"),
        ] {
            let xml = format!(
                "<configuration><secret>redacted</secret><OCR2><add key='{key}' value='{value}'/></OCR2></configuration>"
            );
            let mut preview = preview_from(parse_data(&xml));
            assert!(preview.error.as_deref().unwrap().contains(key));
            assert!(!preview.error.as_deref().unwrap().contains("redacted"));
            assert!(preview.config.is_none());
            preview.clear();
            assert!(preview.error.is_none() && preview.status.is_none());
        }
        let mut preview = preview_from(parse_data(&comparison_xml(0)));
        assert!(preview.comparison(OcrOptions::default()).is_some());
        let (tx, rx) = mpsc::sync_channel(1);
        preview.reading = Some(rx);
        preview.after_read = AfterRead::Show;
        preview.clear();
        tx.send(Err(ReadError::new("过期错误"))).unwrap();
        assert!(!preview.poll());
        assert!(preview.config.is_none() && preview.status.is_none() && preview.error.is_none());
        assert!(preview.comparison(OcrOptions::default()).is_none());
        assert_eq!(preview.original_values, [None, None, None, None]);
    }

    #[test]
    fn exact_key_case_and_duplicate_sections_remain_rejected() {
        for xml in [
            "<configuration><ocr2><add key='maxSideLen' value='0'/></ocr2></configuration>",
            "<configuration><OCR2><add key='MaxSideLen' value='0'/></OCR2></configuration>",
            "<configuration><OCR2><add key='maxSideLen' value='0'/></OCR2><OCR2/></configuration>",
        ] {
            assert!(parse(xml).is_err());
        }
    }
}
