use eframe::egui;
use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
};
use tianruo_paddle_ocr::ModelSize;

const MAX_CPU_THREADS: usize = 256;
const HISTORY_LIMIT: std::ops::RangeInclusive<usize> = 1..=1000;

#[derive(Clone, PartialEq)]
pub struct Settings {
    model: ModelSize,
    pub cpu_threads: usize,
    directory: String,
    pub auto_copy: bool,
    pub append_newline: bool,
    pub history_limit: usize,
    pub merge_lines: bool,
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

impl Settings {
    pub fn load() -> io::Result<Self> {
        let path = settings_path()?;
        Self::read(&path)
    }

    fn read(path: &Path) -> io::Result<Self> {
        let content = match fs::read_to_string(path) {
            Ok(content) => content,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error),
        };
        let mut settings = Self::default();
        for line in content.lines().filter(|line| !line.is_empty()) {
            let invalid = || io::Error::new(io::ErrorKind::InvalidData, "设置文件格式无效");
            let (key, value) = line.split_once('=').ok_or_else(invalid)?;
            match key {
                "model" => settings.model = model_size(value)?,
                "cpu_threads" => {
                    settings.cpu_threads = value.parse().map_err(|_| invalid())?;
                    validate_threads(settings.cpu_threads)?;
                }
                "directory" => settings.directory = value.into(),
                "auto_copy" => settings.auto_copy = value.parse().map_err(|_| invalid())?,
                "append_newline" => {
                    settings.append_newline = value.parse().map_err(|_| invalid())?
                }
                "history_limit" => {
                    settings.history_limit = value.parse().map_err(|_| invalid())?;
                    validate_history_limit(settings.history_limit)?;
                }
                "merge_lines" => settings.merge_lines = value.parse().map_err(|_| invalid())?,
                _ => {}
            }
        }
        Ok(settings)
    }

    fn save(&self, path: &Path) -> io::Result<()> {
        validate_threads(self.cpu_threads)?;
        validate_history_limit(self.history_limit)?;
        if self.directory.contains(['\r', '\n']) {
            return Err(io::Error::other("模型目录不能包含换行"));
        }
        fs::create_dir_all(path.parent().unwrap())?;
        let temp = path.with_extension(format!("{}.tmp", std::process::id()));
        let mut file = fs::File::create_new(&temp)?;
        let result = (|| {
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
            assert!(Settings::read(&path).is_err(), "{invalid}");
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
        for invalid in [
            "model=invalid",
            "cpu_threads=-1",
            "cpu_threads=257",
            "broken",
        ] {
            fs::write(&path, invalid).unwrap();
            assert!(Settings::read(&path).is_err(), "{invalid}");
        }
        fs::remove_file(path).unwrap();
    }
}
