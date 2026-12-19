//! Photos made smaller, Python's `f0rge_storage.images`.

use std::io::Cursor;

use image::{
    DynamicImage, ImageDecoder, ImageError, ImageReader,
    codecs::jpeg::JpegEncoder,
    error::{LimitError, LimitErrorKind},
    imageops::FilterType,
};

pub const DEFAULT_LONGEST_EDGE: u32 = 2048;
const QUALITY: u8 = 85;
/// Pillow's limit against files that unpack to far more than their size.
const MAX_PIXELS: u64 = 178_956_970;

/// The photo upright as a JPEG, no side longer than `longest_edge`. Never enlarges. Reads
/// JPEG, PNG, WebP, GIF and, with the feature `heic`, the HEIC photos iPhones take; an error
/// means the bytes are not a readable image.
pub fn resize_image(bytes: &[u8], longest_edge: u32) -> Result<Vec<u8>, ImageError> {
    // libheif turns a photo upright itself, so it reports no orientation below.
    #[cfg(feature = "heic")]
    {
        static REGISTER: std::sync::Once = std::sync::Once::new();
        REGISTER.call_once(libheif_rs::integration::image::register_all_decoding_hooks);
    }
    let reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let mut decoder = reader.into_decoder()?;
    let (width, height) = decoder.dimensions();
    if u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err(ImageError::Limits(LimitError::from_kind(
            LimitErrorKind::DimensionError,
        )));
    }
    let orientation = decoder.orientation()?;
    let mut photo = DynamicImage::from_decoder(decoder)?;
    photo.apply_orientation(orientation);
    let mut photo = DynamicImage::ImageRgb8(photo.into_rgb8());
    if photo.width() > longest_edge || photo.height() > longest_edge {
        let (width, height) = fitted(photo.width(), photo.height(), longest_edge);
        photo = photo.resize_exact(width, height, FilterType::Lanczos3);
    }
    let mut out = Vec::new();
    photo.write_with_encoder(JpegEncoder::new_with_quality(&mut out, QUALITY))?;
    Ok(out)
}

/// Pillow's `thumbnail` size: the short side is the whole number that keeps the proportion best.
fn fitted(width: u32, height: u32, edge: u32) -> (u32, u32) {
    let (width, height, limit) = (f64::from(width), f64::from(height), f64::from(edge));
    let aspect = width / height;
    let closest = |exact: f64, error: &dyn Fn(f64) -> f64| {
        let (below, above) = (exact.floor(), exact.ceil());
        let best = if error(above) < error(below) {
            above
        } else {
            below
        };
        best.max(1.0) as u32
    };
    if aspect <= 1.0 {
        let short = closest(limit * aspect, &|side| (aspect - side / limit).abs());
        (short, edge)
    } else {
        let error = |side: f64| {
            if side == 0.0 {
                0.0
            } else {
                (aspect - limit / side).abs()
            }
        };
        (edge, closest(limit / aspect, &error))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        DynamicImage::new_rgba8(width, height)
            .write_to(&mut out, image::ImageFormat::Png)
            .unwrap();
        out.into_inner()
    }

    type Size = (u32, u32);
    const SIZES: [(Size, u32, Size); 12] = [
        ((400, 200), 160, (160, 80)),
        ((200, 400), 160, (80, 160)),
        ((4032, 3024), 2048, (2048, 1536)),
        ((3024, 4032), 640, (480, 640)),
        ((1000, 333), 160, (160, 53)),
        ((333, 1000), 160, (53, 160)),
        ((5000, 3), 160, (160, 1)),
        ((1999, 1501), 640, (640, 481)),
        ((777, 778), 160, (160, 160)),
        ((641, 640), 640, (640, 639)),
        ((3, 5000), 640, (1, 640)),
        ((1234, 987), 160, (160, 128)),
    ];

    /// Sizes from Pillow's `Image.thumbnail`.
    #[test]
    fn sizes_are_pillows() {
        for ((width, height), edge, expected) in SIZES {
            assert_eq!(
                fitted(width, height, edge),
                expected,
                "{width}x{height} to {edge}"
            );
        }
    }

    #[test]
    fn makes_a_whole_jpeg_and_never_enlarges() {
        let small = resize_image(&png(400, 200), 160).unwrap();
        assert!(small.starts_with(&[0xFF, 0xD8]) && small.ends_with(&[0xFF, 0xD9]));
        let size = |bytes: &[u8]| {
            let image = image::load_from_memory(bytes).unwrap();
            (image.width(), image.height())
        };
        assert_eq!(size(&small), (160, 80));
        assert_eq!(size(&resize_image(&png(40, 20), 160).unwrap()), (40, 20));
        assert!(resize_image(b"plain text", 160).is_err());
    }
}
