use crate::OcrError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PixelFormat {
    Gray8,
    Rgb8,
    Bgr8,
    Rgba8,
    Bgra8,
}

impl PixelFormat {
    pub fn bytes_per_pixel(self) -> usize {
        match self {
            Self::Gray8 => 1,
            Self::Rgb8 | Self::Bgr8 => 3,
            Self::Rgba8 | Self::Bgra8 => 4,
        }
    }
}

/// Top-down rows, including any stride padding after the last row.
#[derive(Debug)]
pub struct ImageInput {
    width: u32,
    height: u32,
    stride: usize,
    format: PixelFormat,
    bytes: Vec<u8>,
}

impl ImageInput {
    /// Takes ownership of tightly packed, top-down RGB pixels.
    pub fn from_rgb8(width: u32, height: u32, bytes: Vec<u8>) -> Result<Self, OcrError> {
        let stride = (width as usize)
            .checked_mul(3)
            .ok_or(OcrError::InvalidImage("row size overflow"))?;
        Self::new(width, height, stride, PixelFormat::Rgb8, bytes)
    }

    pub fn new(
        width: u32,
        height: u32,
        stride: usize,
        format: PixelFormat,
        bytes: Vec<u8>,
    ) -> Result<Self, OcrError> {
        if width == 0 || height == 0 {
            return Err(OcrError::InvalidImage("empty dimensions"));
        }
        let row_bytes = (width as usize)
            .checked_mul(format.bytes_per_pixel())
            .ok_or(OcrError::InvalidImage("row size overflow"))?;
        if stride < row_bytes {
            return Err(OcrError::InvalidImage("stride shorter than a pixel row"));
        }
        if stride.checked_mul(height as usize) != Some(bytes.len()) {
            return Err(OcrError::InvalidImage(
                "buffer length must equal stride × height",
            ));
        }
        Ok(Self {
            width,
            height,
            stride,
            format,
            bytes,
        })
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn stride(&self) -> usize {
        self.stride
    }

    pub fn format(&self) -> PixelFormat {
        self.format
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_rgb_checks_dimensions_and_exact_length() {
        let image = ImageInput::from_rgb8(2, 3, vec![1; 18]).unwrap();
        assert_eq!(image.format(), PixelFormat::Rgb8);
        assert_eq!(image.stride(), 6);
        for (w, h, len) in [
            (0, 1, 0),
            (1, 0, 0),
            (2, 3, 17),
            (2, 3, 19),
            (u32::MAX, u32::MAX, 0),
        ] {
            assert!(ImageInput::from_rgb8(w, h, vec![0; len]).is_err());
        }
    }

    #[test]
    fn retains_padded_rows() {
        let image =
            ImageInput::new(1, 2, 4, PixelFormat::Bgr8, vec![1, 2, 3, 0, 4, 5, 6, 0]).unwrap();
        assert_eq!(image.stride(), 4);
        assert_eq!(&image.bytes()[image.stride()..], &[4, 5, 6, 0]);
    }

    #[test]
    fn rejects_malformed_images() {
        for (width, height, stride, len) in [
            (0, 1, 4, 4),
            (1, 0, 4, 0),
            (2, 1, 7, 7),
            (1, 2, 4, 7),
            (1, 2, 4, 9),
            (1, 2, usize::MAX / 2 + 1, 0),
        ] {
            assert!(matches!(
                ImageInput::new(width, height, stride, PixelFormat::Bgra8, vec![0; len]),
                Err(OcrError::InvalidImage(_))
            ));
        }
    }
}
