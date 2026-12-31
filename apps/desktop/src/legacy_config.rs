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

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LegacyConfig {
    pub det_limit_side_len: Option<u32>,
    pub det_box_score_threshold: Option<f32>,
    pub det_binary_threshold: Option<f32>,
    pub det_unclip_ratio: Option<f32>,
}

impl LegacyConfig {
    pub fn detection_limit(self) -> Option<u32> {
        // Zero meant no downscaling in WinForms. Keep the new detector's safety limit.
        self.det_limit_side_len.map(|side| match side {
            1..=MAX_DETECTION_SIDE => side,
            _ => MAX_DETECTION_SIDE,
        })
    }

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

fn parameter<T: FromStr>(section: Node<'_, '_>, key: &str) -> Result<Option<T>, &'static str> {
    let mut entries = section
        .children()
        .filter(|node| node.has_tag_name("add") && node.attribute("key") == Some(key));
    let Some(entry) = entries.next() else {
        return Ok(None);
    };
    if entries.next().is_some() {
        return Err("OCR2 中的检测参数重复");
    }
    let value = entry.attribute("value").ok_or("OCR2 检测参数缺少值")?;
    // WinForms used the user's decimal separator. Integer fields still reject decimals.
    value
        .trim()
        .replacen(',', ".", 1)
        .parse()
        .map(Some)
        .map_err(|_| "OCR2 检测参数格式无效")
}

const MAX_BYTES: u64 = 1024 * 1024;
type ReadResult = Result<LegacyConfig, &'static str>;

fn read(path: &Path) -> ReadResult {
    const UNREADABLE: &str = "无法读取配置文件";
    const TOO_LARGE: &str = "旧版配置文件超过 1 MiB";
    let file = File::open(path).map_err(|_| UNREADABLE)?;
    if file.metadata().map_err(|_| UNREADABLE)?.len() > MAX_BYTES {
        return Err(TOO_LARGE);
    }
    // Bound the stream as well in case the file grows after the metadata check.
    let mut xml = String::new();
    file.take(MAX_BYTES + 1)
        .read_to_string(&mut xml)
        .map_err(|_| UNREADABLE)?;
    if xml.len() as u64 > MAX_BYTES {
        return Err(TOO_LARGE);
    }
    parse(&xml)
}

#[derive(Default)]
enum AfterRead {
    #[default]
    Discard,
    Show,
    Retry(PathBuf),
}

#[derive(Default)]
pub struct Preview {
    reading: Option<Receiver<ReadResult>>,
    after_read: AfterRead,
    pub config: Option<LegacyConfig>,
    pub status: Option<&'static str>,
}

impl Preview {
    pub fn clear(&mut self) {
        self.after_read = AfterRead::Discard;
        self.config = None;
        self.status = None;
    }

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
                let _ = tx.send(read(&path));
            }) {
            Ok(_) => {
                self.reading = Some(rx);
                self.after_read = AfterRead::Show;
            }
            Err(_) => self.status = Some("无法启动配置读取线程"),
        }
    }

    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.reading else {
            return false;
        };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return true,
            Err(TryRecvError::Disconnected) => Err("配置读取线程已停止"),
        };
        self.reading = None;
        match std::mem::take(&mut self.after_read) {
            AfterRead::Discard => {}
            AfterRead::Retry(path) => self.request(path),
            AfterRead::Show => match result {
                Ok(config) => {
                    self.config = Some(config);
                    self.status = Some("旧版 OCR2 参数已读取，请确认后应用");
                }
                Err(error) => self.status = Some(error),
            },
        }
        self.reading.is_some()
    }
}

fn parse(xml: &str) -> Result<LegacyConfig, &'static str> {
    let document = Document::parse(xml).map_err(|_| "旧版配置 XML 格式无效")?;
    let root = document.root_element();
    if !root.has_tag_name("configuration") {
        return Err("旧版配置缺少 configuration 根节点");
    }
    let mut sections = root.children().filter(|node| node.has_tag_name("OCR2"));
    let section = sections.next().ok_or("旧版配置缺少 OCR2 节")?;
    if sections.next().is_some() {
        return Err("旧版配置存在重复的 OCR2 节");
    }
    let config = LegacyConfig {
        det_limit_side_len: parameter(section, "maxSideLen")?,
        det_box_score_threshold: parameter(section, "boxScoreThresh")?,
        det_binary_threshold: parameter(section, "boxThresh")?,
        det_unclip_ratio: parameter(section, "unClipRatio")?,
    };
    if config == LegacyConfig::default() {
        return Err("OCR2 中没有可导入的检测参数");
    }
    if config.det_limit_side_len.is_some_and(|side| side > 99_999) {
        return Err("旧版 OCR2 边长必须在 0 到 99999 之间");
    }
    config
        .apply_to(OcrOptions::default())
        .validate()
        .map_err(|_| "OCR2 阈值必须在 0 到 1 之间，扩张比例必须为有限正数")?;
    Ok(config)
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
        tx.send(Ok(LegacyConfig::default())).unwrap();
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
}
