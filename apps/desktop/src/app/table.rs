use crate::{Desktop, TableResultView, TableThumbnail};
use eframe::egui;
use image::{DynamicImage, ImageBuffer, Luma, RgbImage, RgbaImage};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
    sync::mpsc::{self, TryRecvError},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};
use tianruo_core::{Generation, ImageInput, OcrCompletion, PixelFormat};
use tianruo_table_recognition::{TableDocument, export_xlsx, recognize_tables_with_cancel};

impl Desktop {
    pub(crate) fn toggle_table_mode(&mut self) {
        self.table_mode = !self.table_mode;
        self.toast.show(if self.table_mode {
            "表格拖入模式已开启，请拖入 PNG/JPEG 图片"
        } else {
            "已退出表格拖入模式"
        });
    }

    pub(crate) fn pick_table_image(&mut self) {
        self.table_mode = true;
        match tianruo_windows_platform::pick_image_file(None) {
            Ok(Some(path)) => self.drop_table_image(&path),
            Ok(None) => {}
            Err(error) => self.table_error = Some(format!("无法选择图片：{error}")),
        }
    }

    pub(crate) fn retry_table_image(&mut self) {
        if let Some(path) = self.table_retry_path.clone() {
            self.drop_table_image(&path);
        }
    }

    pub(crate) fn drop_table_image(&mut self, path: &Path) {
        self.table_mode = true;
        if matches!(self.phase, crate::state::EnginePhase::Failed(_)) {
            self.table_error = Some("OCR 引擎尚未就绪，无法识别表格".into());
            return;
        }
        if let Err(error) = validate_table_image(path) {
            self.table_retry_path = None;
            self.table_error = Some(error);
            return;
        }
        self.begin_request();
        let Some(generation) = self.pending else {
            self.table_error = Some("无法启动表格识别请求".into());
            return;
        };
        self.table_request = Some(generation);
        self.table_pending_path = Some(path.to_owned());
        self.table_retry_path = Some(path.to_owned());
        self.table_error = None;
        self.retry_path = Some(path.to_owned());
        if matches!(
            self.phase,
            crate::state::EnginePhase::Loading | crate::state::EnginePhase::Reloading
        ) {
            self.queued_drop = Some(path.to_owned());
            return;
        }
        self.decode_image(path);
    }

    pub(crate) fn receive_table(&mut self, completion: OcrCompletion) {
        if self.table_request != Some(completion.generation) {
            return;
        }
        self.pending = None;
        self.table_request = None;
        self.recognizing = false;
        self.progress_percent = None;
        self.retry_path = None;
        let source = self.table_pending_path.take();
        let Some(source) = source else {
            self.retry_image = None;
            self.table_error = Some("表格识别输入已失效，请重新选择图片".into());
            return;
        };
        let result = match completion.result {
            Ok(result) => result,
            Err(error) => {
                self.retry_image = None;
                self.table_error = Some(format!("表格文字识别失败：{error}"));
                return;
            }
        };
        let Some(image) = self.retry_image.take() else {
            self.table_error = Some("表格图片已释放，请重新选择图片".into());
            return;
        };
        let blocks = result.blocks;
        let generation = completion.generation;
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let (sender, receiver) = mpsc::channel();
        match thread::Builder::new()
            .name("tianruo-table-structure".into())
            .spawn(move || {
                let outcome = catch_unwind(AssertUnwindSafe(|| {
                    let image = image_from_input(image)?;
                    let document = recognize_tables_with_cancel(&image, &blocks, || {
                        worker_cancel.load(Ordering::Acquire)
                    })
                    .map_err(|error| error.to_string())?;
                    let thumbnail = image.thumbnail(800, 600).to_rgba8();
                    let thumbnail = TableThumbnail {
                        width: thumbnail.width(),
                        height: thumbnail.height(),
                        rgba: thumbnail.into_raw(),
                    };
                    Ok::<_, String>((source, document, thumbnail))
                }))
                .unwrap_or_else(|panic| Err(panic_message(panic)));
                let _ = sender.send(outcome);
            }) {
            Ok(_) => {
                self.table_worker = Some(receiver);
                self.table_worker_generation = Some(generation);
                self.table_worker_cancel = Some(cancel);
            }
            Err(error) => self.table_error = Some(format!("无法启动表格结构识别线程：{error}")),
        }
    }

    pub(crate) fn poll_table(&mut self, ctx: &egui::Context) {
        if let Some(worker) = &self.table_worker {
            match worker.try_recv() {
                Ok(result) => {
                    let generation = self.table_worker_generation.take();
                    self.table_worker = None;
                    self.table_worker_cancel = None;
                    if generation != Some(Generation(self.generation)) {
                        return;
                    }
                    match result {
                        Ok((source, document, thumbnail)) => {
                            let image = egui::ColorImage::from_rgba_unmultiplied(
                                [thumbnail.width as usize, thumbnail.height as usize],
                                &thumbnail.rgba,
                            );
                            let texture = ctx.load_texture(
                                "table-source-preview",
                                image,
                                egui::TextureOptions::LINEAR,
                            );
                            self.table_result = Some(TableResultView {
                                source,
                                document,
                                texture,
                            });
                            self.table_error = None;
                        }
                        Err(error) => self.table_error = Some(error),
                    }
                }
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(50))
                }
                Err(TryRecvError::Disconnected) => {
                    self.table_worker = None;
                    self.table_worker_generation = None;
                    self.table_worker_cancel = None;
                    self.table_error = Some("表格结构识别线程已停止".into());
                }
            }
        }
        let Some(export) = &self.table_export else {
            return;
        };
        match export.try_recv() {
            Ok(Ok(path)) => {
                self.table_export = None;
                self.table_export_error = None;
                self.toast.show(format!("Excel 已保存：{}", path.display()));
            }
            Ok(Err(error)) => {
                self.table_export = None;
                self.table_export_error = Some(format!("Excel 导出失败：{error}"));
            }
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(50))
            }
            Err(TryRecvError::Disconnected) => {
                self.table_export = None;
                self.table_export_error = Some("Excel 导出线程已停止".into());
            }
        }
    }

    pub(crate) fn export_table(&mut self) {
        let Some(result) = &self.table_result else {
            return;
        };
        if self.table_export.is_some() {
            return;
        }
        let path = match tianruo_windows_platform::pick_xlsx_save_file(None) {
            Ok(Some(path)) => path,
            Ok(None) => return,
            Err(error) => {
                self.table_export_error = Some(format!("无法选择 Excel 保存位置：{error}"));
                return;
            }
        };
        self.table_export_error = None;
        let document = result.document.clone();
        let (sender, receiver) = mpsc::channel();
        match thread::Builder::new()
            .name("tianruo-xlsx-export".into())
            .spawn(move || {
                let outcome = catch_unwind(AssertUnwindSafe(|| export_to_path(&document, &path)))
                    .unwrap_or_else(|panic| Err(panic_message(panic)));
                let _ = sender.send(outcome.map(|()| path));
            }) {
            Ok(_) => self.table_export = Some(receiver),
            Err(error) => {
                self.table_export_error = Some(format!("无法启动 Excel 导出线程：{error}"))
            }
        }
    }
}

fn validate_table_image(path: &Path) -> Result<(), String> {
    let reader = image::ImageReader::open(path)
        .map_err(|error| format!("无法打开表格图片：{error}"))?
        .with_guessed_format()
        .map_err(|error| format!("无法识别表格图片格式：{error}"))?;
    match reader.format() {
        Some(image::ImageFormat::Png | image::ImageFormat::Jpeg) => Ok(()),
        Some(_) => Err("表格识别仅支持 PNG 或 JPEG 图片".into()),
        None => Err("无法识别表格图片格式，请选择 PNG 或 JPEG 图片".into()),
    }
}

fn image_from_input(image: ImageInput) -> Result<DynamicImage, String> {
    let width = image.width();
    let height = image.height();
    let pixel_size = image.format().bytes_per_pixel();
    let row_bytes = (width as usize)
        .checked_mul(pixel_size)
        .ok_or_else(|| "图片行宽溢出".to_owned())?;
    let mut packed = Vec::with_capacity(row_bytes.saturating_mul(height as usize));
    for row in image.bytes().chunks_exact(image.stride()) {
        packed.extend_from_slice(&row[..row_bytes]);
    }
    Ok(match image.format() {
        PixelFormat::Gray8 => DynamicImage::ImageLuma8(
            ImageBuffer::<Luma<u8>, _>::from_raw(width, height, packed)
                .ok_or_else(|| "灰度图像缓冲区无效".to_owned())?,
        ),
        PixelFormat::Rgb8 => DynamicImage::ImageRgb8(
            RgbImage::from_raw(width, height, packed)
                .ok_or_else(|| "RGB 图像缓冲区无效".to_owned())?,
        ),
        PixelFormat::Rgba8 => DynamicImage::ImageRgba8(
            RgbaImage::from_raw(width, height, packed)
                .ok_or_else(|| "RGBA 图像缓冲区无效".to_owned())?,
        ),
        PixelFormat::Bgr8 => {
            let (pixels, _) = packed.as_chunks_mut::<3>();
            for pixel in pixels {
                pixel.swap(0, 2);
            }
            DynamicImage::ImageRgb8(
                RgbImage::from_raw(width, height, packed)
                    .ok_or_else(|| "BGR 图像缓冲区无效".to_owned())?,
            )
        }
        PixelFormat::Bgra8 => {
            let (pixels, _) = packed.as_chunks_mut::<4>();
            for pixel in pixels {
                pixel.swap(0, 2);
            }
            DynamicImage::ImageRgba8(
                RgbaImage::from_raw(width, height, packed)
                    .ok_or_else(|| "BGRA 图像缓冲区无效".to_owned())?,
            )
        }
    })
}

fn export_to_path(document: &TableDocument, destination: &Path) -> Result<(), String> {
    if !destination
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("xlsx"))
    {
        return Err("Excel 保存路径必须以 .xlsx 结尾".into());
    }
    let bytes = export_xlsx(document).map_err(|error| error.to_string())?;
    if bytes.len() > 128 * 1024 * 1024 {
        return Err("生成的工作簿超过 128 MiB 输出上限".into());
    }
    let parent = destination
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .ok_or_else(|| "保存路径没有父目录".to_owned())?;
    let file_name = destination
        .file_name()
        .ok_or_else(|| "保存路径没有文件名".to_owned())?
        .to_string_lossy();
    static TEMP_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let (temporary, mut file) = (0..16)
        .find_map(|_| {
            let id = TEMP_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let path = parent.join(format!(".{file_name}.{}.{}.tmp", std::process::id(), id));
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(file) => Some(Ok((path, file))),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => None,
                Err(error) => Some(Err(error)),
            }
        })
        .ok_or_else(|| "无法分配临时工作簿文件名".to_owned())?
        .map_err(|error| error.to_string())?;
    let mut temporary = TempFile {
        path: temporary,
        remove_on_drop: true,
    };
    let write_result = file.write_all(&bytes).and_then(|()| file.sync_all());
    drop(file);
    write_result.map_err(|error| error.to_string())?;
    tianruo_windows_platform::replace_file_atomically(&temporary.path, destination)
        .map_err(|error| error.to_string())?;
    temporary.remove_on_drop = false;
    Ok(())
}

struct TempFile {
    path: PathBuf,
    remove_on_drop: bool,
}

impl Drop for TempFile {
    fn drop(&mut self) {
        if self.remove_on_drop {
            let _ = fs::remove_file(&self.path);
        }
    }
}

fn panic_message(panic: Box<dyn std::any::Any + Send>) -> String {
    panic
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| panic.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("未提供详情")
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{GrayImage, Luma};
    use tianruo_core::Point;
    use tianruo_table_recognition::recognize_tables;

    #[test]
    fn converts_padded_bgr_rows_to_rgb() {
        let image =
            ImageInput::new(1, 2, 4, PixelFormat::Bgr8, vec![3, 2, 1, 9, 6, 5, 4, 9]).unwrap();
        let decoded = image_from_input(image).unwrap().to_rgb8();
        assert_eq!(decoded.into_raw(), [1, 2, 3, 4, 5, 6]);
    }

    fn table_document() -> TableDocument {
        let mut image = GrayImage::from_pixel(31, 31, Luma([255]));
        for x in [2, 14, 28] {
            for y in 2..=28 {
                image.put_pixel(x, y, Luma([0]));
            }
        }
        for y in [2, 14, 28] {
            for x in 2..=28 {
                image.put_pixel(x, y, Luma([0]));
            }
        }
        recognize_tables(
            &DynamicImage::ImageLuma8(image),
            &[tianruo_core::TextBlock {
                text: "value".into(),
                points: [
                    Point { x: 4, y: 4 },
                    Point { x: 10, y: 4 },
                    Point { x: 10, y: 10 },
                    Point { x: 4, y: 10 },
                ],
                confidence: 0.9,
            }],
        )
        .unwrap()
    }

    #[test]
    fn export_replaces_destination_only_after_valid_workbook_is_ready() {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "tianruo-table-export-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        let destination = root.join("result.xlsx");
        fs::write(&destination, b"old workbook").unwrap();

        export_to_path(&table_document(), &destination).unwrap();
        assert_eq!(&fs::read(&destination).unwrap()[..2], b"PK");
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);

        let mut invalid = table_document();
        invalid.tables.clear();
        assert!(export_to_path(&invalid, &destination).is_err());
        assert_eq!(&fs::read(&destination).unwrap()[..2], b"PK");

        let wrong_extension = root.join("wrong.xls");
        fs::write(&wrong_extension, b"keep this file").unwrap();
        assert!(export_to_path(&table_document(), &wrong_extension).is_err());
        assert_eq!(fs::read(&wrong_extension).unwrap(), b"keep this file");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn failed_and_stale_table_jobs_keep_the_last_successful_result() {
        let ctx = egui::Context::default();
        let texture = ctx.load_texture(
            "table-test",
            egui::ColorImage::from_rgba_unmultiplied([1, 1], &[255, 255, 255, 255]),
            egui::TextureOptions::LINEAR,
        );
        let mut app = Desktop {
            generation: 4,
            table_result: Some(TableResultView {
                source: PathBuf::from("previous.png"),
                document: table_document(),
                texture,
            }),
            ..Desktop::default()
        };

        let (sender, receiver) = mpsc::channel();
        sender.send(Err("bad table".into())).unwrap();
        app.table_worker = Some(receiver);
        app.table_worker_generation = Some(Generation(4));
        app.poll_table(&ctx);
        assert_eq!(app.table_error.as_deref(), Some("bad table"));
        assert_eq!(
            app.table_result.as_ref().unwrap().source,
            PathBuf::from("previous.png")
        );

        let (sender, receiver) = mpsc::channel();
        sender
            .send(Ok((
                PathBuf::from("stale.png"),
                table_document(),
                TableThumbnail {
                    width: 1,
                    height: 1,
                    rgba: vec![255, 255, 255, 255],
                },
            )))
            .unwrap();
        app.table_worker = Some(receiver);
        app.table_worker_generation = Some(Generation(3));
        app.poll_table(&ctx);
        assert_eq!(
            app.table_result.as_ref().unwrap().source,
            PathBuf::from("previous.png")
        );
    }
}
