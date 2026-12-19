//! Photos made smaller, Python's `f0rge_storage.images`.

use std::{
    io::{self, Cursor, Write},
    sync::Mutex,
};

use image::{
    DynamicImage, ExtendedColorType, ImageDecoder, ImageError, ImageFormat, ImageReader, Limits,
    RgbImage,
    codecs::jpeg::JpegEncoder,
    error::{DecodingError, ImageFormatHint, LimitError, LimitErrorKind},
    imageops::FilterType,
    metadata::Orientation,
};
use libheif_rs::{
    ColorSpace, DecodingOptions, FileTypeResult, HeifContext, LibHeif, RgbChroma, check_file_type,
};

use crate::{application::ports::ImageProcessor, domain::error::Error};

pub const DEFAULT_LONGEST_EDGE: u32 = 2048;
const QUALITY: u8 = 85;
const MIB: u64 = 1024 * 1024;
const MAX_INPUT: usize = 64 * MIB as usize;
const MAX_EDGE: u32 = 16_384;
const MAX_JPEG: usize = 16 * MIB as usize;
const JPEG_SCRATCH: u64 = 2 * MIB;
const HEIF_BLOCK: u64 = 64 * MIB;
pub(super) const TIFF_SCRATCH: u64 = 32 * MIB;
const DEFAULT_BUDGET: DecodeBudget = DecodeBudget {
    max_pixels: 16 * MIB,
    bytes: 224 * MIB,
};
static DECODE_SLOT: Mutex<()> = Mutex::new(());

#[derive(Clone, Copy)]
pub(super) struct DecodeBudget {
    max_pixels: u64,
    bytes: u64,
}

impl DecodeBudget {
    pub(super) fn pixels(self, width: u32, height: u32) -> Result<u64, ImageError> {
        let pixels = pixel_count(width, height);
        if width == 0
            || height == 0
            || width > MAX_EDGE
            || height > MAX_EDGE
            || pixels > self.max_pixels
        {
            return Err(ImageError::Limits(LimitError::from_kind(
                LimitErrorKind::DimensionError,
            )));
        }
        Ok(pixels)
    }

    pub(super) fn remaining(self, reserved: u64) -> Result<u64, ImageError> {
        self.bytes.checked_sub(reserved).ok_or_else(limit_memory)
    }

    fn image_limits(bytes: u64) -> Limits {
        let mut limits = Limits::default();
        limits.max_image_width = Some(MAX_EDGE);
        limits.max_image_height = Some(MAX_EDGE);
        limits.max_alloc = Some(bytes);
        limits
    }
}

pub(super) fn limit_memory() -> ImageError {
    ImageError::Limits(LimitError::from_kind(LimitErrorKind::InsufficientMemory))
}

fn pixel_count(width: u32, height: u32) -> u64 {
    u64::from(width) * u64::from(height)
}

pub struct JpegImageProcessor;

impl ImageProcessor for JpegImageProcessor {
    fn prepare_upload(&self, image: &[u8]) -> crate::domain::error::Result<Vec<u8>> {
        resize_image(image, DEFAULT_LONGEST_EDGE).map_err(Error::internal)
    }
}

/// The photo upright as a JPEG, no side longer than `longest_edge`. Never enlarges. Reads
/// JPEG, PNG, WebP, GIF, BMP, TIFF, portable anymap, AVIF and the HEIC photos iPhones take.
pub fn resize_image(bytes: &[u8], longest_edge: u32) -> Result<Vec<u8>, ImageError> {
    if bytes.len() > MAX_INPUT || !(1..=DEFAULT_LONGEST_EDGE).contains(&longest_edge) {
        return Err(limit_memory());
    }
    // Shared by uploads and derived copies. Hold one slot through resize and encoding.
    with_decode_slot(&DECODE_SLOT, || {
        decode_image(bytes, longest_edge, DEFAULT_BUDGET)
    })
}

fn with_decode_slot<T>(slot: &Mutex<()>, decode: impl FnOnce() -> T) -> T {
    let _permit = slot
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    decode()
}

fn decode_image(
    bytes: &[u8],
    longest_edge: u32,
    budget: DecodeBudget,
) -> Result<Vec<u8>, ImageError> {
    let pixels = if bytes.len() >= 12 && check_file_type(bytes) != FileTypeResult::No {
        read_heif(bytes, budget)?
    } else {
        read_standard_image(bytes, budget)?
    };
    let mut photo = DynamicImage::ImageRgb8(pixels);
    if photo.width() > longest_edge || photo.height() > longest_edge {
        let (width, height) = fitted(photo.width(), photo.height(), longest_edge);
        // Lanczos uses a source-width, destination-height RGBA f32 intermediate.
        let intermediate = pixel_count(photo.width(), height) * 16;
        let filter_weights = u64::from(photo.width().max(photo.height())) * 4;
        budget.remaining(
            pixel_count(photo.width(), photo.height()) * 3
                + intermediate
                + pixel_count(width, height) * 3
                + filter_weights,
        )?;
        photo = photo.resize_exact(width, height, FilterType::Lanczos3);
    }
    let encoded =
        budget.remaining(pixel_count(photo.width(), photo.height()) * 3 + JPEG_SCRATCH)?;
    let mut out = JpegBuffer {
        bytes: Vec::new(),
        limit: MAX_JPEG.min(encoded as usize),
    };
    photo.write_with_encoder(JpegEncoder::new_with_quality(&mut out, QUALITY))?;
    Ok(out.bytes)
}

struct JpegBuffer {
    bytes: Vec<u8>,
    limit: usize,
}

impl Write for JpegBuffer {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let size = self
            .bytes
            .len()
            .checked_add(data.len())
            .filter(|&size| size <= self.limit)
            .ok_or(io::ErrorKind::OutOfMemory)?;
        if size > self.bytes.capacity() {
            let capacity = size.next_power_of_two().min(self.limit);
            self.bytes
                .try_reserve_exact(capacity - self.bytes.len())
                .map_err(|_| io::ErrorKind::OutOfMemory)?;
        }
        self.bytes.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn read_standard_image(bytes: &[u8], budget: DecodeBudget) -> Result<RgbImage, ImageError> {
    use super::images_tiff;

    let input = Cursor::new(bytes);
    let tiff = images_tiff::looks_like_tiff(bytes);
    let mut reader = if tiff {
        if let Some(tag) = images_tiff::palette_tag(bytes)? {
            return images_tiff::read_palette(bytes, tag, budget);
        }
        // The TIFF decoder reads BigTIFF even though `image` only sniffs classic TIFF.
        ImageReader::with_format(input, ImageFormat::Tiff)
    } else {
        ImageReader::new(input).with_guessed_format()?
    };
    if reader.format() == Some(ImageFormat::Jpeg) && !has_jpeg_end(bytes) {
        let cut = DecodingError::new(ImageFormat::Jpeg.into(), "the file is cut off");
        return Err(ImageError::Decoding(cut));
    }
    reader.limits(DecodeBudget::image_limits(budget.bytes));
    let mut decoder = reader.into_decoder()?;
    let (width, height) = decoder.dimensions();
    let pixels = budget.pixels(width, height)?;
    let decoded = decoder.total_bytes();
    // Reserve the final frame before from_decoder allocates it. Leave ample space for
    // conversion and check orientation's second frame before the transform.
    let scratch = budget.remaining(decoded)?;
    budget.remaining(decoded.saturating_add(pixels * 3))?;
    let decoder_limit = if tiff {
        // image's TIFF adapter unpacks into its own frame before filling the final frame.
        // Its set_limits subtracts that internal frame before setting its strip/tile limit.
        let internal_frame = match decoder.original_color_type() {
            ExtendedColorType::Cmyk8 => pixels * 4,
            ExtendedColorType::Cmyk16 => pixels * 8,
            _ => decoded,
        };
        let strip = budget.remaining(decoded.saturating_add(internal_frame))?;
        internal_frame + strip.min(TIFF_SCRATCH)
    } else {
        scratch
    };
    decoder.set_limits(DecodeBudget::image_limits(decoder_limit))?;
    let orientation = decoder.orientation()?;
    if orientation != Orientation::NoTransforms {
        budget.remaining(decoded.saturating_mul(2))?;
    }
    let mut photo = DynamicImage::from_decoder(decoder)?;
    photo.apply_orientation(orientation);
    Ok(photo.into_rgb8())
}

/// Ask libheif for RGB even when the file's native plane is monochrome. The decoder applies
/// HEIF rotation, crop and mirror metadata. Pillow also ignores EXIF-only rotations here.
fn read_heif(bytes: &[u8], budget: DecodeBudget) -> Result<RgbImage, ImageError> {
    let lib = LibHeif::new();
    let mut context = HeifContext::new().map_err(heif_error)?;
    let mut limits = context.security_limits();
    limits.set_max_image_size_pixels(budget.max_pixels);
    limits.set_max_memory_block_size(HEIF_BLOCK.min(budget.bytes));
    limits.set_max_items(256);
    limits.set_max_number_of_tiles(256);
    limits.set_max_color_profile_size(MIB as u32);
    context.set_security_limits(&limits).map_err(heif_error)?;
    context.set_max_decoding_threads(0);
    context.read_bytes(bytes).map_err(heif_error)?;
    let handle = context.primary_image_handle().map_err(heif_error)?;
    let pixels = budget.pixels(handle.width(), handle.height())?;
    if let (Ok(width), Ok(height)) = (
        u32::try_from(handle.ispe_width()),
        u32::try_from(handle.ispe_height()),
    ) && width > 0
        && height > 0
    {
        budget.pixels(width, height)?;
    }
    // Reserve native RGB rows including alignment slack, and the packed RGB copy.
    budget.remaining(pixels * 6 + u64::from(handle.height()) * 256)?;
    let mut options = DecodingOptions::new().ok_or_else(|| heif_error("no decoding options"))?;
    options.set_convert_hdr_to_8bit(true);
    let image = lib
        .decode(&handle, ColorSpace::Rgb(RgbChroma::Rgb), Some(options))
        .map_err(heif_error)?;
    let plane = image
        .planes()
        .interleaved
        .ok_or_else(|| heif_error("missing RGB plane"))?;
    let (width, height) = (plane.width, plane.height);
    let rgb_bytes = budget.pixels(width, height)? * 3;
    let row_bytes = width as usize * 3;
    if plane.storage_bits_per_pixel != 24 || plane.stride < row_bytes {
        return Err(heif_error("invalid RGB plane layout"));
    }
    let plane_bytes = (plane.stride as u64)
        .checked_mul(u64::from(height))
        .ok_or_else(limit_memory)?;
    budget.remaining(
        plane_bytes
            .checked_add(rgb_bytes)
            .ok_or_else(limit_memory)?,
    )?;
    let mut pixels = Vec::new();
    pixels
        .try_reserve_exact(rgb_bytes as usize)
        .map_err(|_| limit_memory())?;
    for row in plane.data.chunks(plane.stride).take(height as usize) {
        pixels.extend_from_slice(
            row.get(..row_bytes)
                .ok_or_else(|| heif_error("incomplete RGB row"))?,
        );
    }
    RgbImage::from_raw(width, height, pixels).ok_or_else(|| heif_error("incomplete RGB plane"))
}

fn heif_error(error: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> ImageError {
    ImageError::Decoding(DecodingError::new(
        ImageFormatHint::Name("heif".into()),
        error,
    ))
}

/// Whether the end marker of the photo is there. Pillow refuses a JPEG without it; the decoder
/// here would fill in what is missing with grey.
fn has_jpeg_end(mut rest: &[u8]) -> bool {
    while let Some(marker) = rest.iter().position(|byte| *byte == 0xFF) {
        rest = &rest[marker + 1..];
        rest = match rest {
            [0xD9, ..] => return true,
            [0xFF, ..] => rest,
            // Without a length: image data, restarts and the start of the file.
            [0 | 1 | 0xD0..=0xD8, after @ ..] => after,
            [_, high, low, ..] => {
                let length = usize::from(u16::from_be_bytes([*high, *low]));
                rest.get(1 + length..).unwrap_or_default()
            }
            _ => return false,
        };
    }
    false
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

    /// What Pillow does with the same files cut short.
    #[test]
    fn refuses_a_photo_that_is_cut_off() {
        let noise = image::RgbImage::from_fn(70, 50, |x, y| {
            let seed = x.wrapping_mul(7919) ^ y.wrapping_mul(104_729);
            image::Rgb([seed as u8, (seed >> 3) as u8, (seed >> 5) as u8])
        });
        let noise = DynamicImage::ImageRgb8(noise);
        let written = |format: ImageFormat| {
            let mut out = Cursor::new(Vec::new());
            noise.write_to(&mut out, format).unwrap();
            out.into_inner()
        };
        let reads = |bytes: &[u8]| resize_image(bytes, 160).is_ok();
        let jpeg = written(ImageFormat::Jpeg);
        assert!(reads(&[&jpeg[..], b"junk"].concat()));
        for cut in [1, 2, 3, 60, jpeg.len() / 2, jpeg.len() - 200] {
            assert!(!reads(&jpeg[..jpeg.len() - cut]), "JPEG without {cut}");
        }
        assert!(reads(&[&jpeg[..jpeg.len() / 2], b"\xff\xd9"].concat()));
        for format in [ImageFormat::Png, ImageFormat::WebP, ImageFormat::Gif] {
            let bytes = written(format);
            assert!(reads(&bytes), "{format:?}");
            assert!(!reads(&bytes[..bytes.len() / 2]), "half a {format:?}");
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

    #[test]
    fn refuses_incomplete_heif_and_out_of_bounds_dimensions() {
        let photo = include_bytes!("../../tests/it/fixtures/heic/right.heic");
        assert!(resize_image(&photo[..photo.len() / 2], 160).is_err());
        assert!(DEFAULT_BUDGET.pixels(0, 100).is_err());
        assert!(DEFAULT_BUDGET.pixels(20_000, 20_000).is_err());
    }
    #[test]
    fn small_inputs_hit_each_preallocation_guard() {
        let tiff = include_bytes!("../../tests/it/fixtures/legacy_photos/grey.tiff");
        let palette = include_bytes!("../../tests/it/fixtures/legacy_photos/palette.tiff");
        let heic = include_bytes!("../../tests/it/fixtures/legacy_photos/grey.heif");
        let avif = include_bytes!("../../tests/it/fixtures/legacy_photos/grey.avif");
        let png = png(64, 64);
        let budget = DecodeBudget {
            max_pixels: DEFAULT_BUDGET.max_pixels,
            bytes: 256,
        };
        let allocation_error = |result| assert!(matches!(result, Err(ImageError::Limits(_))));
        for (name, bytes) in [
            ("PNG", &png[..]),
            ("TIFF", &tiff[..]),
            ("palette TIFF", &palette[..]),
        ] {
            allocation_error(read_standard_image(bytes, budget));
            read_standard_image(bytes, DEFAULT_BUDGET)
                .unwrap_or_else(|error| panic!("{name}: {error}"));
        }
        let tiff_two_frames = DecodeBudget {
            bytes: 10_000,
            ..budget
        };
        let color = DynamicImage::new_rgba8(32, 24);
        let mut output = Cursor::new(Vec::new());
        color.write_to(&mut output, ImageFormat::Tiff).unwrap();
        assert!(read_standard_image(output.get_ref(), tiff_two_frames).is_ok());
        let overlap = DecodeBudget {
            bytes: 6_000,
            ..tiff_two_frames
        };
        allocation_error(read_standard_image(output.get_ref(), overlap));

        // The tiny containers parse. The plane and packed-copy reserve refuses them
        // before codec invocation with the smaller per-test budget.
        let budget = DecodeBudget {
            max_pixels: budget.max_pixels,
            bytes: 8 * 1024,
        };
        for bytes in [&heic[..], &avif[..]] {
            allocation_error(read_heif(bytes, budget));
            assert!(read_heif(bytes, DEFAULT_BUDGET).is_ok());
            let tiny_pixels = DecodeBudget {
                max_pixels: 16,
                ..DEFAULT_BUDGET
            };
            assert!(read_heif(bytes, tiny_pixels).is_err());
        }
    }

    #[test]
    fn one_decode_slot_serializes_and_releases_after_an_error() {
        let slot = Mutex::new(());
        let photo = png(128, 128);
        let (entered, observed) = std::sync::mpsc::sync_channel(0);
        let (release, proceed) = std::sync::mpsc::sync_channel(0);
        std::thread::scope(|scope| {
            let shared = &slot;
            let first = scope.spawn(move || {
                with_decode_slot(shared, || {
                    entered.send(()).unwrap();
                    proceed.recv().unwrap();
                    decode_image(b"invalid image", 160, DEFAULT_BUDGET)
                })
            });
            observed.recv().unwrap();
            let occupied = slot.try_lock().is_err();
            release.send(()).unwrap();
            let second = with_decode_slot(&slot, || decode_image(&photo, 160, DEFAULT_BUDGET));
            assert!(occupied);
            assert!(first.join().unwrap().is_err());
            assert!(second.is_ok());
        });
    }

    #[test]
    fn bounded_megapixel_resize() {
        let source = png(1024, 1024);
        let output = resize_image(&source, 640).unwrap();
        let image = image::load_from_memory(&output).unwrap();
        assert_eq!((image.width(), image.height()), (640, 640));
    }
}
