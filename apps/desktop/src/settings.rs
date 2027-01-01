//! 设置文件的逐项回退、损坏备份与保存校验；界面呈现由 T07B 接管。

use eframe::egui;
use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
};
use tianruo_paddle_ocr::ModelSize;

const MAX_CPU_THREADS: usize = 256;
const HISTORY_LIMIT: std::ops::RangeInclusive<usize> = 1..=1000;

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub(crate) model: ModelSize,
    pub cpu_threads: usize,
    pub(crate) directory: String,
    pub auto_copy: bool,
    pub append_newline: bool,
    pub history_limit: usize,
    pub merge_lines: bool,
}

/// 某个设置字段的中文校验错误，`field` 与 settings.ini 中的键一致。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldError {
    pub field: &'static str,
    pub message: String,
}

/// 读取设置后的完整报告。损坏文件覆盖备份到同目录的 `settings.ini.bak`。
///
/// T07B 应调用 `Settings::load_report()?`，使用 `settings` 作为表单基线，
/// 并展示 `warnings`；旧的 `load()` 仍只返回设置，以兼容现有启动入口。
#[derive(Debug, Default)]
pub struct SettingsLoad {
    pub settings: Settings,
    pub warnings: Vec<String>,
    // T07B 接线前，启动入口只取 settings，备份清单仍供新入口使用。
    #[allow(dead_code)]
    pub backups: Vec<PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            model: ModelSize::Small,
            cpu_threads: 2,
            directory: String::new(),
            auto_copy: false,
            append_newline: false,
            history_limit: 20,
            merge_lines: false,
        }
    }
}

fn settings_path() -> io::Result<PathBuf> {
    #[cfg(windows)]
    let base = env::var_os("APPDATA").map(PathBuf::from);
    #[cfg(not(windows))]
    let base = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")));
    Ok(base
        .ok_or_else(|| io::Error::other("找不到用户配置目录"))?
        .join("TianruoOCR/settings.ini"))
}

fn model_size(value: &str) -> io::Result<ModelSize> {
    value.parse().map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "模型只能设置为 tiny、small 或 medium",
        )
    })
}

fn validate_threads(count: usize) -> io::Result<()> {
    if count > MAX_CPU_THREADS {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("CPU 线程数必须在 0 到 {MAX_CPU_THREADS} 之间"),
        ));
    }
    Ok(())
}

fn validate_history_limit(limit: usize) -> io::Result<()> {
    if !HISTORY_LIMIT.contains(&limit) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "历史条数必须在 1 到 1000 之间",
        ));
    }
    Ok(())
}

fn validate_directory(directory: &str) -> io::Result<()> {
    if directory.contains(['\r', '\n']) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "模型目录不能包含换行",
        ));
    }
    if directory
        .chars()
        .any(|ch| ch.is_control() || "<>\"|?*".contains(ch))
        || directory.char_indices().any(|(index, ch)| {
            ch == ':' && !(index == 1 && directory.as_bytes()[0].is_ascii_alphabetic())
        })
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "模型目录包含无效字符",
        ));
    }
    Ok(())
}

fn warning_value(value: &str) -> String {
    let mut chars = value.chars();
    let mut display: String = chars
        .by_ref()
        .take(80)
        .flat_map(char::escape_debug)
        .collect();
    if chars.next().is_some() {
        display.push('…');
    }
    display
}

fn read_value<T>(
    field: &'static str,
    value: &str,
    fallback: T,
    warnings: &mut Vec<String>,
    parse: impl FnOnce(&str) -> io::Result<T>,
) -> T {
    match parse(value) {
        Ok(parsed) => parsed,
        Err(error) => {
            warnings.push(format!(
                "{field}={} 无效：{error}；已使用默认值",
                warning_value(value)
            ));
            fallback
        }
    }
}

fn parse_number<T: std::str::FromStr>(value: &str) -> io::Result<T> {
    value
        .parse()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "格式无效"))
}

fn damaged_report(path: &Path, reason: &str) -> SettingsLoad {
    let mut report = SettingsLoad::default();
    let mut backup_name = path.as_os_str().to_os_string();
    backup_name.push(".bak");
    let backup = PathBuf::from(backup_name);
    match fs::copy(path, &backup) {
        Ok(_) => {
            report.warnings.push(format!(
                "设置文件{reason}，已备份为 {}，并使用默认设置",
                backup.display()
            ));
            report.backups.push(backup);
        }
        Err(error) => report.warnings.push(format!(
            "设置文件{reason}，备份失败：{error}；原文件未改动，已使用默认设置"
        )),
    }
    report
}

impl Settings {
    /// 兼容旧启动入口；需要展示逐项回退警告时请使用 `load_report()`。
    pub fn load() -> io::Result<Self> {
        let path = settings_path()?;
        Self::read(&path)
    }

    /// 读取设置并报告回退项和损坏备份；不存在的文件直接使用默认设置。
    ///
    /// 无版本号及 version=0/1 均兼容；未来版本保留已知字段并给出警告。
    /// 格式损坏或非 UTF-8 文件会先覆盖复制为同目录的 settings.ini.bak，
    /// 备份失败也会返回默认设置与警告，不修改原文件。
    // T07B 接线新启动入口后可以去掉此临时标记。
    #[allow(dead_code)]
    pub fn load_report() -> io::Result<SettingsLoad> {
        Self::read_report(&settings_path()?)
    }

    fn read(path: &Path) -> io::Result<Self> {
        Self::read_report(path).map(|report| report.settings)
    }

    fn read_report(path: &Path) -> io::Result<SettingsLoad> {
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(SettingsLoad::default());
            }
            Err(error) => return Err(error),
        };
        let content = match std::str::from_utf8(&bytes) {
            Ok(content) => content.trim_start_matches('\u{feff}'),
            Err(_) => return Ok(damaged_report(path, "编码无效")),
        };
        let defaults = Self::default();
        let mut report = SettingsLoad::default();
        let settings = &mut report.settings;
        for line in content.lines().filter(|line| !line.trim().is_empty()) {
            let Some((key, value)) = line.split_once('=') else {
                return Ok(damaged_report(path, "格式无效"));
            };
            let key = key.trim();
            if key.is_empty() || key.chars().any(char::is_control) {
                return Ok(damaged_report(path, "格式无效"));
            }
            match key {
                "version" => match value.parse::<u32>() {
                    Ok(0 | 1) => {}
                    Ok(_) => report.warnings.push(format!(
                        "version={} 高于当前支持版本，已按已知字段读取",
                        warning_value(value)
                    )),
                    Err(_) => report.warnings.push(format!(
                        "version={} 无效，已按旧格式读取",
                        warning_value(value)
                    )),
                },
                "model" => {
                    settings.model = read_value(
                        "model",
                        value,
                        defaults.model,
                        &mut report.warnings,
                        model_size,
                    )
                }
                "cpu_threads" => {
                    settings.cpu_threads = read_value(
                        "cpu_threads",
                        value,
                        defaults.cpu_threads,
                        &mut report.warnings,
                        |value| {
                            let count = parse_number(value)?;
                            validate_threads(count)?;
                            Ok(count)
                        },
                    );
                }
                "directory" => {
                    settings.directory = read_value(
                        "directory",
                        value,
                        defaults.directory.clone(),
                        &mut report.warnings,
                        |value| {
                            validate_directory(value)?;
                            Ok(value.into())
                        },
                    )
                }
                "auto_copy" => {
                    settings.auto_copy = read_value(
                        "auto_copy",
                        value,
                        defaults.auto_copy,
                        &mut report.warnings,
                        parse_number,
                    )
                }
                "append_newline" => {
                    settings.append_newline = read_value(
                        "append_newline",
                        value,
                        defaults.append_newline,
                        &mut report.warnings,
                        parse_number,
                    )
                }
                "history_limit" => {
                    settings.history_limit = read_value(
                        "history_limit",
                        value,
                        defaults.history_limit,
                        &mut report.warnings,
                        |value| {
                            let limit = parse_number(value)?;
                            validate_history_limit(limit)?;
                            Ok(limit)
                        },
                    );
                }
                "merge_lines" => {
                    settings.merge_lines = read_value(
                        "merge_lines",
                        value,
                        defaults.merge_lines,
                        &mut report.warnings,
                        parse_number,
                    )
                }
                _ => {}
            }
        }
        Ok(report)
    }

    /// 返回全部字段错误；模型使用枚举保存，非法模型文本在读取时单独回退。
    pub fn validate(&self) -> Result<(), Vec<FieldError>> {
        let mut errors = Vec::new();
        for (field, result) in [
            ("cpu_threads", validate_threads(self.cpu_threads)),
            ("history_limit", validate_history_limit(self.history_limit)),
            ("directory", validate_directory(&self.directory)),
        ] {
            if let Err(error) = result {
                errors.push(FieldError {
                    field,
                    message: error.to_string(),
                });
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }

    /// 比较表单草稿与已保存设置；恢复默认后也应与同一保存基线比较。
    // T07B 的表单接线后可以去掉此临时标记。
    #[allow(dead_code)]
    pub fn dirty(&self, saved: &Settings) -> bool {
        self != saved
    }

    fn validate_for_save(&self) -> io::Result<()> {
        self.validate().map_err(|errors| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                errors
                    .into_iter()
                    .map(|error| error.message)
                    .collect::<Vec<_>>()
                    .join("；"),
            )
        })
    }

    /// 保存到用户设置位置；T07B 正式保存时使用，非法草稿不会访问文件系统。
    // T07B 接线保存按钮后可以去掉此临时标记。
    #[allow(dead_code)]
    pub(crate) fn save_default(&self) -> io::Result<()> {
        self.validate_for_save()?;
        self.save(&settings_path()?)
    }

    /// 校验后通过临时文件与重命名保存；显式位置便于表单测试隔离用户配置。
    pub(crate) fn save(&self, path: &Path) -> io::Result<()> {
        self.validate_for_save()?;
        let parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent)?;
        let temp = path.with_extension(format!("{}.tmp", std::process::id()));
        let mut file = fs::File::create_new(&temp)?;
        let result = (|| {
            writeln!(file, "version=1")?;
            writeln!(file, "model={}", self.model)?;
            writeln!(file, "cpu_threads={}", self.cpu_threads)?;
            writeln!(file, "directory={}", self.directory)?;
            writeln!(file, "auto_copy={}", self.auto_copy)?;
            writeln!(file, "append_newline={}", self.append_newline)?;
            writeln!(file, "history_limit={}", self.history_limit)?;
            writeln!(file, "merge_lines={}", self.merge_lines)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&temp, path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        result
    }

    pub fn model(&self) -> io::Result<(ModelSize, PathBuf)> {
        let model = match env::var("TIANRUO_OCR_MODEL") {
            Ok(value) => Some(value),
            Err(env::VarError::NotPresent) => None,
            Err(_) => return Err(io::Error::other("TIANRUO_OCR_MODEL 不是有效文本")),
        };
        self.resolve(
            model.as_deref(),
            env::var_os("TIANRUO_PADDLE_MODELS").map(PathBuf::from),
        )
    }

    fn resolve(
        &self,
        model: Option<&str>,
        root: Option<PathBuf>,
    ) -> io::Result<(ModelSize, PathBuf)> {
        let size = model.map(model_size).transpose()?.unwrap_or(self.model);
        let root = match root {
            Some(path) => path,
            None if !self.directory.is_empty() => PathBuf::from(&self.directory),
            None => env::current_exe()?.with_file_name("models"),
        };
        Ok((size, root))
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, status: &mut Option<String>) {
        let before = status.as_ref().map(|_| self.clone());
        ui.horizontal(|ui| {
            ui.label("模型档位");
            for size in ModelSize::ALL {
                ui.selectable_value(&mut self.model, size, size.as_str());
            }
        });
        ui.add(
            egui::Slider::new(&mut self.cpu_threads, 0..=MAX_CPU_THREADS)
                .text("CPU 线程数（0 为自动）"),
        );
        let directory = ui.label("模型目录（留空时使用程序旁的 models 文件夹）");
        ui.text_edit_singleline(&mut self.directory)
            .labelled_by(directory.id);
        ui.label(
            "模型和线程设置重启生效。环境变量 TIANRUO_OCR_MODEL 和 TIANRUO_PADDLE_MODELS 优先。",
        );
        ui.checkbox(&mut self.auto_copy, "识别成功后自动复制");
        ui.add_enabled_ui(self.auto_copy, |ui| {
            ui.checkbox(&mut self.append_newline, "自动复制时在末尾添加换行");
        });
        ui.checkbox(&mut self.merge_lines, "识别后自动合并断行");
        ui.add(egui::Slider::new(&mut self.history_limit, HISTORY_LIMIT).text("历史条数"));
        if before.as_ref().is_some_and(|previous| previous != self) {
            *status = None;
        }
        if ui.button("保存设置").clicked() {
            *status = Some(match settings_path().and_then(|path| self.save(&path)) {
                Ok(()) => "已保存设置".into(),
                Err(error) => format!("保存设置失败：{error}"),
            });
        }
        if let Some(status) = status {
            ui.label(status.as_str());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_limit_validates_reads_and_preserves_saved_settings_on_invalid_writes() {
        let path = env::temp_dir().join(format!("tianruo-history-{}.ini", std::process::id()));
        for history_limit in [1, 1000] {
            let settings = Settings {
                history_limit,
                ..Default::default()
            };
            settings.save(&path).unwrap();
            assert_eq!(Settings::read(&path).unwrap().history_limit, history_limit);
        }
        let original = fs::read(&path).unwrap();
        for history_limit in [0, 1001] {
            let settings = Settings {
                history_limit,
                ..Default::default()
            };
            assert_eq!(
                settings.save(&path).unwrap_err().kind(),
                io::ErrorKind::InvalidData
            );
            assert_eq!(fs::read(&path).unwrap(), original);
        }
        for invalid in ["history_limit=0", "history_limit=1001"] {
            fs::write(&path, invalid).unwrap();
            let report = Settings::read_report(&path).unwrap();
            assert_eq!(
                report.settings.history_limit,
                Settings::default().history_limit
            );
            assert_eq!(report.warnings.len(), 1, "{invalid}");
            assert!(report.warnings[0].contains(invalid), "{invalid}");
        }
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn defaults_restart_and_environment_precedence() {
        let path = env::temp_dir().join(format!("tianruo-settings-{}.ini", std::process::id()));
        let mut settings = Settings::read(&path).unwrap();
        assert_eq!(settings.cpu_threads, 2);
        let (size, default_dir) = settings.resolve(None, None).unwrap();
        assert!(matches!(size, ModelSize::Small));
        assert_eq!(
            default_dir,
            env::current_exe().unwrap().with_file_name("models")
        );
        settings.model = ModelSize::Tiny;
        settings.cpu_threads = 0;
        settings.directory = "模型=本地".into();
        settings.auto_copy = true;
        settings.save(&path).unwrap();
        settings.append_newline = true;
        settings.save(&path).unwrap();
        let saved = Settings::read(&path).unwrap();
        assert_eq!(saved.cpu_threads, 0);
        assert!(saved.auto_copy && saved.append_newline);
        let (size, root) = saved.resolve(None, None).unwrap();
        assert!(matches!(size, ModelSize::Tiny));
        assert_eq!(root, PathBuf::from("模型=本地"));
        let (size, root) = saved
            .resolve(Some("medium"), Some("override".into()))
            .unwrap();
        assert!(matches!(size, ModelSize::Medium));
        assert_eq!(root, PathBuf::from("override"));
        assert!(saved.resolve(Some("bad"), None).is_err());
        assert_eq!(Settings::read(&path).unwrap().model, ModelSize::Tiny);
        let original = fs::read(&path).unwrap();
        let temp = path.with_extension(format!("{}.tmp", std::process::id()));
        fs::File::create_new(&temp).unwrap();
        settings.cpu_threads = MAX_CPU_THREADS;
        assert!(settings.save(&path).is_err());
        assert_eq!(fs::read(&path).unwrap(), original);
        fs::remove_file(temp).unwrap();
        settings.save(&path).unwrap();
        assert_eq!(Settings::read(&path).unwrap().cpu_threads, MAX_CPU_THREADS);
        fs::write(&path, "model=medium").unwrap();
        assert_eq!(Settings::read(&path).unwrap().cpu_threads, 2);
        for invalid in ["model=invalid", "cpu_threads=-1", "cpu_threads=257"] {
            fs::write(&path, invalid).unwrap();
            let report = Settings::read_report(&path).unwrap();
            assert_eq!(report.settings, Settings::default(), "{invalid}");
            assert_eq!(report.warnings.len(), 1, "{invalid}");
            assert!(report.warnings[0].contains(invalid), "{invalid}");
        }
        fs::write(&path, "broken").unwrap();
        let report = Settings::read_report(&path).unwrap();
        assert_eq!(report.settings, Settings::default());
        assert_eq!(report.warnings.len(), 1);
        assert_eq!(fs::read(&report.backups[0]).unwrap(), b"broken");
        fs::remove_file(&report.backups[0]).unwrap();
        fs::remove_file(path).unwrap();
    }

    struct TestSettings(PathBuf);

    impl TestSettings {
        fn new(label: &str) -> Self {
            static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let directory = env::temp_dir().join(format!(
                "tianruo-settings-{label}-{}-{id}",
                std::process::id()
            ));
            fs::create_dir(&directory).unwrap();
            Self(directory.join("settings.ini"))
        }

        fn backup(&self) -> PathBuf {
            self.0.with_file_name("settings.ini.bak")
        }
    }

    impl Drop for TestSettings {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
            let _ = fs::remove_file(self.backup());
            let _ = fs::remove_dir(self.backup());
            let _ = fs::remove_dir(self.0.parent().unwrap());
        }
    }

    #[test]
    fn versioned_and_legacy_settings_keep_known_values_and_ignore_unknown_keys() {
        let file = TestSettings::new("versions");
        let missing = Settings::read_report(&file.0).unwrap();
        assert_eq!(missing.settings, Settings::default());
        assert!(missing.warnings.is_empty() && missing.backups.is_empty());
        for prefix in ["", "version=0\n", "version=1\n", "\u{feff}version=1\n"] {
            fs::write(&file.0, format!(
                "{prefix}model=tiny\ncpu_threads=0\ndirectory=模型=本地\nauto_copy=true\nfuture_key=ignored\n"
            )).unwrap();
            let report = Settings::read_report(&file.0).unwrap();
            assert_eq!(report.settings.model, ModelSize::Tiny);
            assert_eq!(report.settings.cpu_threads, 0);
            assert_eq!(report.settings.directory, "模型=本地");
            assert!(report.settings.auto_copy);
            assert_eq!(report.settings.history_limit, 20);
            assert!(report.warnings.is_empty() && report.backups.is_empty());
            report.settings.save(&file.0).unwrap();
            assert!(
                fs::read_to_string(&file.0)
                    .unwrap()
                    .starts_with("version=1\n")
            );
            assert_eq!(Settings::read(&file.0).unwrap(), report.settings);
        }
    }

    #[test]
    fn invalid_values_only_reset_their_own_fields() {
        let file = TestSettings::new("fallbacks");
        for (field, value) in [
            ("cpu_threads", "abc"),
            ("cpu_threads", "999"),
            ("model", "nope"),
            ("history_limit", "0"),
            ("auto_copy", "yes"),
            ("append_newline", "1"),
            ("merge_lines", "TRUE"),
            ("directory", "bad\0path"),
            ("directory", "bad\rpath"),
            ("directory", "bad|path"),
        ] {
            fs::write(&file.0, format!(
                "model=tiny\ncpu_threads=4\ndirectory=C:\\模型=本地\nauto_copy=true\nappend_newline=true\nhistory_limit=40\nmerge_lines=true\n{field}={value}"
            )).unwrap();
            let report = Settings::read_report(&file.0).unwrap();
            let mut expected = Settings {
                model: ModelSize::Tiny,
                cpu_threads: 4,
                directory: "C:\\模型=本地".into(),
                auto_copy: true,
                append_newline: true,
                history_limit: 40,
                merge_lines: true,
            };
            let defaults = Settings::default();
            match field {
                "model" => expected.model = defaults.model,
                "cpu_threads" => expected.cpu_threads = defaults.cpu_threads,
                "directory" => expected.directory = defaults.directory,
                "auto_copy" => expected.auto_copy = defaults.auto_copy,
                "append_newline" => expected.append_newline = defaults.append_newline,
                "history_limit" => expected.history_limit = defaults.history_limit,
                "merge_lines" => expected.merge_lines = defaults.merge_lines,
                _ => unreachable!(),
            }
            assert_eq!(report.settings, expected, "{field}");
            assert_eq!(report.warnings.len(), 1, "{field}");
            assert!(report.warnings[0].contains(field));
            assert!(report.warnings[0].contains(&warning_value(value)));
            assert!(report.backups.is_empty());
        }
        fs::write(&file.0, "cpu_threads=abc\nhistory_limit=0\nmodel=nope").unwrap();
        assert_eq!(Settings::read_report(&file.0).unwrap().warnings.len(), 3);
    }

    #[test]
    fn future_or_invalid_versions_warn_without_discarding_known_values() {
        let file = TestSettings::new("future-version");
        for version in ["2", "invalid", "-1"] {
            fs::write(
                &file.0,
                format!("version={version}\nmodel=medium\ncpu_threads=8"),
            )
            .unwrap();
            let report = Settings::read_report(&file.0).unwrap();
            assert_eq!(report.settings.model, ModelSize::Medium);
            assert_eq!(report.settings.cpu_threads, 8);
            assert_eq!(report.warnings.len(), 1);
            assert!(report.warnings[0].contains(&format!("version={version}")));
            assert!(report.backups.is_empty());
        }
        let long_value = "错".repeat(100);
        fs::write(&file.0, format!("model={long_value}")).unwrap();
        let report = Settings::read_report(&file.0).unwrap();
        assert!(report.warnings[0].contains('…'));
        assert!(!report.warnings[0].contains(&long_value));
    }

    #[test]
    fn damaged_settings_preserve_bytes_in_overwritten_backup() {
        let file = TestSettings::new("backup");
        for broken in [
            b"model=tiny\nbroken".as_slice(),
            b"\xff\x00\xfe",
            b"=empty-key",
        ] {
            fs::write(&file.0, broken).unwrap();
            fs::write(file.backup(), "previous backup").unwrap();
            let report = Settings::read_report(&file.0).unwrap();
            assert_eq!(report.settings, Settings::default());
            assert_eq!(report.backups, vec![file.backup()]);
            assert_eq!(fs::read(file.backup()).unwrap(), broken);
            assert_eq!(fs::read(&file.0).unwrap(), broken);
            assert_eq!(report.warnings.len(), 1);
            assert!(report.warnings[0].contains("已备份"));
            assert_eq!(Settings::read(&file.0).unwrap(), Settings::default());
        }
    }

    #[test]
    fn damaged_settings_still_reset_when_backup_cannot_be_written() {
        let file = TestSettings::new("backup-failure");
        fs::write(&file.0, "broken").unwrap();
        fs::create_dir(file.backup()).unwrap();
        let report = Settings::read_report(&file.0).unwrap();
        assert_eq!(report.settings, Settings::default());
        assert!(report.backups.is_empty());
        assert_eq!(report.warnings.len(), 1);
        assert!(report.warnings[0].contains("备份失败"));
        assert_eq!(fs::read(&file.0).unwrap(), b"broken");
        assert!(Settings::read_report(file.0.parent().unwrap()).is_err());
    }

    #[test]
    fn validation_covers_boundaries_and_reports_every_invalid_field() {
        for cpu_threads in [0, 256] {
            assert!(
                Settings {
                    cpu_threads,
                    ..Default::default()
                }
                .validate()
                .is_ok()
            );
        }
        for history_limit in [1, 1000] {
            assert!(
                Settings {
                    history_limit,
                    ..Default::default()
                }
                .validate()
                .is_ok()
            );
        }
        for directory in ["", "C:\\models", "模型=本地", "\\\\server\\models"] {
            assert!(
                Settings {
                    directory: directory.into(),
                    ..Default::default()
                }
                .validate()
                .is_ok()
            );
        }
        for history_limit in [0, 1001] {
            let errors = Settings {
                history_limit,
                ..Default::default()
            }
            .validate()
            .unwrap_err();
            assert_eq!(errors.len(), 1);
            assert_eq!(errors[0].field, "history_limit");
        }
        for directory in [
            "bad\npath",
            "bad\rpath",
            "bad\0path",
            "bad|path",
            "bad:path",
        ] {
            let settings = Settings {
                cpu_threads: 257,
                history_limit: 0,
                directory: directory.into(),
                ..Default::default()
            };
            let errors = settings.validate().unwrap_err();
            assert_eq!(
                errors.iter().map(|error| error.field).collect::<Vec<_>>(),
                ["cpu_threads", "history_limit", "directory"]
            );
            assert!(errors.iter().all(|error| !error.message.is_empty()));
        }
        assert!(model_size("invalid").is_err());
    }

    #[test]
    fn dirty_compares_every_setting() {
        let saved = Settings::default();
        assert!(!saved.clone().dirty(&saved));
        let mut drafts = vec![saved.clone(); 7];
        drafts[0].model = ModelSize::Tiny;
        drafts[1].cpu_threads = 4;
        drafts[2].directory = "models".into();
        drafts[3].auto_copy = true;
        drafts[4].append_newline = true;
        drafts[5].history_limit = 21;
        drafts[6].merge_lines = true;
        assert!(drafts.iter().all(|draft| draft.dirty(&saved)));
    }

    #[test]
    fn invalid_directory_writes_preserve_the_previous_file() {
        let file = TestSettings::new("invalid-save");
        Settings::default().save(&file.0).unwrap();
        let original = fs::read(&file.0).unwrap();
        for directory in ["bad\npath", "bad\rpath", "bad\0path", "bad?path"] {
            let invalid = Settings {
                directory: directory.into(),
                ..Default::default()
            };
            assert_eq!(
                invalid.save(&file.0).unwrap_err().kind(),
                io::ErrorKind::InvalidData
            );
            assert_eq!(fs::read(&file.0).unwrap(), original);
            assert_eq!(
                invalid.save_default().unwrap_err().kind(),
                io::ErrorKind::InvalidData
            );
        }
    }
}
