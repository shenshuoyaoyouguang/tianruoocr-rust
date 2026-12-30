use image::{ImageDecoder, Pixel};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver, Sender, SyncSender, TrySendError},
    },
    thread,
};
use tianruo_core::ImageInput;

type Decoded = Result<ImageInput, String>;

struct Job {
    path: PathBuf,
    reply: Sender<Decoded>,
}

pub struct Loader {
    pending: Arc<Mutex<Option<Job>>>,
    wake: SyncSender<()>,
}

impl Loader {
    pub fn spawn(decode: impl Fn(&Path) -> Decoded + Send + 'static) -> std::io::Result<Self> {
        let pending = Arc::new(Mutex::new(None::<Job>));
        let next = Arc::clone(&pending);
        let (wake, ready) = mpsc::sync_channel(1);
        thread::Builder::new()
            .name("tianruo-image".into())
            .spawn(move || {
                while ready.recv().is_ok() {
                    let job = next.lock().unwrap().take();
                    if let Some(job) = job {
                        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            decode(&job.path)
                        }))
                        .unwrap_or_else(|_| Err("图片解码异常".into()));
                        let _ = job.reply.send(result);
                    }
                }
            })?;
        Ok(Self { pending, wake })
    }

    pub fn submit(&self, path: &Path) -> Receiver<Decoded> {
        let (reply, result) = mpsc::channel();
        *self.pending.lock().unwrap() = Some(Job {
            path: path.to_owned(),
            reply,
        });
        // A full wake channel already guarantees the worker will check the latest slot.
        if let Err(TrySendError::Disconnected(_)) = self.wake.try_send(()) {
            self.pending.lock().unwrap().take();
        }
        result
    }
}

pub fn read(path: &Path) -> Decoded {
    read_image(path).map_err(|error| error.to_string())
}

fn read_image(path: &Path) -> Result<ImageInput, Box<dyn std::error::Error>> {
    let file = std::fs::File::open(path)?;
    if file.metadata()?.len() > 128 * 1024 * 1024 {
        return Err("图片文件超过 128 MiB".into());
    }
    decode_image(std::io::BufReader::new(file))
}

fn decode_image(
    reader: impl std::io::BufRead + std::io::Seek,
) -> Result<ImageInput, Box<dyn std::error::Error>> {
    let mut decoder = image::ImageReader::new(reader)
        .with_guessed_format()?
        .into_decoder()?;
    let (width, height) = decoder.dimensions();
    check_dimensions(width, height)?;
    let orientation = decoder.orientation()?;
    let mut image = image::DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    let rgb = if image.color().has_alpha() {
        let rgba = image.into_rgba8();
        image::RgbImage::from_fn(rgba.width(), rgba.height(), |x, y| {
            let pixel = rgba.get_pixel(x, y);
            let alpha = u16::from(pixel[3]);
            pixel.to_rgb().map(|channel| {
                let blended = u16::from(channel) * alpha + 255 * (255 - alpha);
                ((blended + 127) / 255) as u8
            })
        })
    } else {
        image.into_rgb8()
    };
    Ok(ImageInput::from_rgb8(
        rgb.width(),
        rgb.height(),
        rgb.into_raw(),
    )?)
}

fn check_dimensions(width: u32, height: u32) -> Result<(), &'static str> {
    if width.max(height) > 16_384 || u64::from(width) * u64::from(height) > 36_000_000 {
        return Err("图片边长超过 16384 像素或总像素超过 3600 万");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn honors_jpeg_exif_mirroring_and_rotation() {
        use image::{ImageEncoder, codecs::jpeg::JpegEncoder};

        let source = image::GrayImage::from_fn(24, 16, |x, y| {
            image::Luma([(x / 8 * 40 + y / 8 * 160) as u8])
        });
        for (orientation, size, first, last) in [
            (1, (24, 16), 0, 240),
            (2, (24, 16), 80, 160),
            (3, (24, 16), 240, 0),
            (6, (16, 24), 160, 80),
            (8, (16, 24), 80, 160),
        ] {
            let mut data = Vec::new();
            let mut encoder = JpegEncoder::new(&mut data);
            // Little-endian TIFF with a single SHORT tag for Orientation (0x0112).
            let mut exif = b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0".to_vec();
            exif.extend_from_slice(&[orientation, 0, 0, 0, 0, 0, 0, 0]);
            encoder.set_exif_metadata(exif).unwrap();
            encoder.encode_image(&source).unwrap();
            let image = decode_image(Cursor::new(data)).unwrap();
            assert_eq!((image.width(), image.height()), size);
            assert_eq!(image.bytes()[0], first);
            assert_eq!(image.bytes().last(), Some(&last));
        }
    }

    #[test]
    fn composites_png_alpha_on_white() {
        let source =
            image::RgbaImage::from_raw(3, 1, vec![1, 2, 3, 0, 0, 100, 255, 128, 12, 34, 56, 255])
                .unwrap();
        let mut data = Cursor::new(Vec::new());
        source.write_to(&mut data, image::ImageFormat::Png).unwrap();
        data.set_position(0);
        let image = decode_image(data).unwrap();
        assert_eq!(image.bytes(), &[255, 255, 255, 127, 177, 255, 12, 34, 56]);
    }

    #[test]
    fn decodes_png_and_jpeg_and_rejects_corrupt_data() {
        for format in [image::ImageFormat::Png, image::ImageFormat::Jpeg] {
            let mut data = Cursor::new(Vec::new());
            image::RgbImage::new(3, 2)
                .write_to(&mut data, format)
                .unwrap();
            let image = decode_image(Cursor::new(data.into_inner())).unwrap();
            assert_eq!((image.width(), image.height()), (3, 2));
        }
        assert!(decode_image(Cursor::new(b"broken")).is_err());
    }

    #[test]
    fn rejects_large_file_before_decoding() {
        let path = std::env::temp_dir().join(format!("tianruo-large-{}.png", std::process::id()));
        let file = std::fs::File::create_new(&path).unwrap();
        file.set_len(128 * 1024 * 1024 + 1).unwrap();
        drop(file);
        let result = read(&path);
        std::fs::remove_file(&path).unwrap();
        assert!(result.unwrap_err().contains("128 MiB"));
    }

    #[test]
    fn rejects_oversized_png_before_pixel_conversion() {
        assert!(check_dimensions(16_384, 1).is_ok());
        assert!(check_dimensions(6_000, 6_000).is_ok());
        assert!(check_dimensions(6_001, 6_000).is_err());
        let image = image::GrayImage::new(16_385, 1);
        let mut data = std::io::Cursor::new(Vec::new());
        image.write_to(&mut data, image::ImageFormat::Png).unwrap();
        data.set_position(0);
        assert!(
            decode_image(data)
                .unwrap_err()
                .to_string()
                .contains("16384")
        );
    }
}
