//! 独立调用真实框选入口，只保存原始图像，不加载 OCR 模型。
#[cfg(windows)]
mod probe {
    use std::{
        io::Write,
        path::{Path, PathBuf},
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
            mpsc,
        },
        time::Duration,
    };
    use tianruo_core::ImageInput;
    use windows::{
        Win32::{
            Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM},
            System::SystemInformation::GetSystemTime,
            UI::WindowsAndMessaging::*,
        },
        core::w,
    };

    fn quote(value: &str) -> String {
        let mut result = String::from("\"");
        for c in value.chars() {
            match c {
                '\\' => result.push_str("\\\\"),
                '"' => result.push_str("\\\""),
                c if c.is_control() => {
                    result.push_str(&format!("\\u{:04x}", c as u32));
                }
                c => result.push(c),
            }
        }
        result.push('"');
        result
    }

    fn utc() -> String {
        // SAFETY: 无参数的系统时钟调用，返回按值持有的已初始化结构。
        let t = unsafe { GetSystemTime() };
        format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds
        )
    }

    fn write_ppm(path: &Path, image: &ImageInput) -> std::io::Result<()> {
        let mut file = std::io::BufWriter::new(std::fs::File::create(path)?);
        write!(file, "P6\n{} {}\n255\n", image.width(), image.height())?;
        for row in image.bytes().chunks_exact(image.stride()) {
            for pixel in row[..image.width() as usize * 4].as_chunks::<4>().0 {
                file.write_all(&[pixel[2], pixel[1], pixel[0]])?;
            }
        }
        file.flush()
    }

    unsafe extern "system" fn owner_proc(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        // SAFETY: 参数未经更改地转交系统默认窗口过程，无 Rust 数据跨回调边界。
        unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
    }

    fn select(
        cancel: PathBuf,
        disconnect: PathBuf,
    ) -> Result<Option<ImageInput>, Box<dyn std::error::Error>> {
        tianruo_windows_platform::set_per_monitor_v2_dpi_awareness()?;
        // SAFETY: 类名静态存活；窗口仅在本线程创建销毁，无回调数据或借用指针。
        let owner = unsafe {
            let instance = HINSTANCE::default();
            let class = WNDCLASSW {
                hInstance: instance,
                lpfnWndProc: Some(owner_proc),
                lpszClassName: w!("TianruoSelectionProbeOwner"),
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 {
                return Err(std::io::Error::last_os_error().into());
            }
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                class.lpszClassName,
                w!(""),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance),
                None,
            )
            .map_err(|error| std::io::Error::other(error.to_string()))?
        };
        let (tx, rx) = mpsc::channel();
        let stopped = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&stopped);
        let monitor = std::thread::spawn(move || {
            while !stop.load(Ordering::Acquire) {
                if disconnect.exists() {
                    break;
                }
                if cancel.exists() {
                    if let Err(error) = tx.send(()) {
                        eprintln!("取消通道已结束：{error}");
                    }
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        let result = tianruo_windows_platform::select_screen_region(owner.0 as isize, &rx);
        stopped.store(true, Ordering::Release);
        let joined = monitor.join();
        // SAFETY: owner 由本线程创建，选择入口返回后不再使用。
        let destroyed = unsafe { DestroyWindow(owner) };
        joined.map_err(|_| std::io::Error::other("取消监控线程异常"))?;
        destroyed.map_err(|error| std::io::Error::other(error.to_string()))?;
        Ok(result?)
    }

    pub fn run() -> Result<bool, Box<dyn std::error::Error>> {
        let args: Vec<_> = std::env::args().skip(1).collect();
        let argument = |name: &str| -> Result<PathBuf, std::io::Error> {
            args.windows(2)
                .find(|pair| pair[0] == name)
                .map(|pair| PathBuf::from(&pair[1]))
                .ok_or_else(|| std::io::Error::other(format!("缺少参数 {name}")))
        };
        let out = argument("--out-dir")?;
        std::fs::create_dir_all(&out)?;
        let started = utc();
        let selected = select(argument("--cancel-file")?, argument("--disconnect-file")?);
        let (status, width, height, stride, format, error) = match selected {
            Ok(Some(image)) => {
                let saved = std::fs::write(out.join("image.bgra"), image.bytes())
                    .and_then(|()| write_ppm(&out.join("image.ppm"), &image));
                let (status, error) = match saved {
                    Ok(()) => ("selected", String::new()),
                    Err(error) => ("error", format!("保存图像失败：{error}")),
                };
                (
                    status,
                    image.width(),
                    image.height(),
                    image.stride(),
                    "Bgra8",
                    error,
                )
            }
            Ok(None) => ("cancelled", 0, 0, 0, "", String::new()),
            Err(error) => ("error", 0, 0, 0, "", error.to_string()),
        };
        let json = format!(
            "{{\"started_utc\":{},\"ended_utc\":{},\"status\":{},\"width\":{},\"height\":{},\"stride\":{},\"format\":{},\"error\":{}}}\n",
            quote(&started),
            quote(&utc()),
            quote(status),
            width,
            height,
            stride,
            quote(format),
            quote(&error)
        );
        std::fs::write(out.join("result.json"), json)?;
        Ok(status != "error")
    }
}

fn main() -> std::process::ExitCode {
    #[cfg(windows)]
    match probe::run() {
        Ok(true) => std::process::ExitCode::SUCCESS,
        Ok(false) => std::process::ExitCode::FAILURE,
        Err(error) => {
            eprintln!("探针失败：{error}");
            std::process::ExitCode::FAILURE
        }
    }
    #[cfg(not(windows))]
    {
        eprintln!("仅 Windows 支持原生框选探针");
        std::process::ExitCode::FAILURE
    }
}
