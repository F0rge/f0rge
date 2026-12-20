//! Photos made smaller, Python's `f0rge_storage.images`.

use std::{
    borrow::Cow,
    io::{self, Cursor, Read, Write},
    sync::Arc,
};

use flate2::{Crc, read::ZlibDecoder};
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

use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::{
    application::ports::{ImageFailure, ImageJob, ImageProcessor},
    domain::stored_files::{MAX_PHOTO_INPUT_BYTES, MAX_PHOTO_JPEG_BYTES, UPLOAD_LONGEST_EDGE},
};

const QUALITY: u8 = 85;
const MIB: u64 = 1024 * 1024;
const MAX_EDGE: u32 = 16_384;
const JPEG_SCRATCH: u64 = 2 * MIB;
const HEIF_BLOCK: u64 = 64 * MIB;
const JPEG_ROW_SCRATCH: u64 = 16 * MIB;
const PNG_INTERNAL_LIMIT: u64 = 4 * MIB;
const MAX_PNG_TEXT_CHUNKS: usize = 256;
/// The wider acceptance applies only to sequential interleaved JPEGs within the same budget.
const LEGACY_JPEG_PIXELS: u64 = 24_000_000;
pub(super) const TIFF_SCRATCH: u64 = 32 * MIB;
const DEFAULT_BUDGET: DecodeBudget = DecodeBudget {
    max_pixels: 16 * MIB,
    bytes: 224 * MIB,
};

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

pub struct JpegImageProcessor {
    slot: Arc<Semaphore>,
}

impl Default for JpegImageProcessor {
    fn default() -> Self {
        Self {
            slot: Arc::new(Semaphore::new(1)),
        }
    }
}

struct AdmittedImage {
    _permit: OwnedSemaphorePermit,
}

impl ImageProcessor for JpegImageProcessor {
    fn is_busy(&self) -> bool {
        self.slot.available_permits() == 0
    }

    fn try_start(&self) -> Option<Box<dyn ImageJob>> {
        let permit = self.slot.clone().try_acquire_owned().ok()?;
        Some(Box::new(AdmittedImage { _permit: permit }))
    }

    fn start(&self) -> futures_util::future::BoxFuture<'_, Option<Box<dyn ImageJob>>> {
        Box::pin(async {
            let permit = self.slot.clone().acquire_owned().await.ok()?;
            Some(Box::new(AdmittedImage { _permit: permit }) as Box<dyn ImageJob>)
        })
    }
}

impl ImageJob for AdmittedImage {
    fn resize_with_reserve(
        &self,
        image: &[u8],
        longest_edge: u32,
        reserved: usize,
    ) -> Result<Vec<u8>, ImageFailure> {
        resize_with_reserve(image, longest_edge, reserved).map_err(|error| {
            let category = match error {
                ImageError::Limits(_) => "limit",
                ImageError::Unsupported(_) => "unsupported",
                ImageError::IoError(_) => "io",
                ImageError::Encoding(_) => "encode",
                _ => "decode",
            };
            let format = if image.len() >= 12 && check_file_type(image) != FileTypeResult::No {
                "heif"
            } else {
                match image::guess_format(image) {
                    Ok(ImageFormat::Jpeg) => "jpeg",
                    Ok(ImageFormat::Png) => "png",
                    Ok(ImageFormat::Gif) => "gif",
                    Ok(ImageFormat::WebP) => "webp",
                    Ok(ImageFormat::Tiff) => "tiff",
                    Ok(ImageFormat::Bmp) => "bmp",
                    Ok(ImageFormat::Pnm) => "pnm",
                    _ if super::images_tiff::looks_like_tiff(image) => "tiff",
                    _ => "unknown",
                }
            };
            ImageFailure { format, category }
        })
    }
}

/// The photo upright as a JPEG, no side longer than `longest_edge`. Never enlarges.
#[cfg(test)]
fn resize_image(bytes: &[u8], longest_edge: u32) -> Result<Vec<u8>, ImageError> {
    resize_with_reserve(bytes, longest_edge, 0)
}

fn resize_with_reserve(
    bytes: &[u8],
    longest_edge: u32,
    reserved: usize,
) -> Result<Vec<u8>, ImageError> {
    if bytes.len() > MAX_PHOTO_INPUT_BYTES || !(1..=UPLOAD_LONGEST_EDGE).contains(&longest_edge) {
        return Err(limit_memory());
    }
    decode_image(
        bytes,
        longest_edge,
        DecodeBudget {
            bytes: DEFAULT_BUDGET.remaining(reserved as u64)?,
            ..DEFAULT_BUDGET
        },
    )
}

fn decode_image(
    bytes: &[u8],
    longest_edge: u32,
    budget: DecodeBudget,
) -> Result<Vec<u8>, ImageError> {
    let budget = DecodeBudget {
        bytes: budget.remaining(bytes.len() as u64)?,
        ..budget
    };
    let pixels = if bytes.len() >= 12 && check_file_type(bytes) != FileTypeResult::No {
        read_heif(bytes, budget)?
    } else {
        match read_standard_image(bytes, budget) {
            Err(error @ (ImageError::Decoding(_) | ImageError::IoError(_)))
                if bytes.starts_with(b"\x89PNG\r\n\x1a\n") =>
            {
                let repaired = repaired_png(bytes, budget)?.ok_or(error)?;
                let budget = DecodeBudget {
                    bytes: budget.remaining(repaired.capacity() as u64)?,
                    ..budget
                };
                read_standard_image(&repaired, budget)?
            }
            read => read?,
        }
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
        limit: MAX_PHOTO_JPEG_BYTES.min(encoded as usize),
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

fn read_standard_image(bytes: &[u8], mut budget: DecodeBudget) -> Result<RgbImage, ImageError> {
    use super::images_tiff;

    let tiff = images_tiff::looks_like_tiff(bytes);
    if tiff && let Some(tag) = images_tiff::palette_tag(bytes)? {
        return images_tiff::read_palette(bytes, tag, budget);
    }
    let bytes = plain_pnm(bytes, budget)?;
    if let Cow::Owned(normalized) = &bytes {
        budget.bytes = budget.remaining(normalized.capacity() as u64)?;
    }
    let input = Cursor::new(bytes.as_ref());
    let mut reader = if tiff {
        // The TIFF decoder reads BigTIFF even though `image` only sniffs classic TIFF.
        ImageReader::with_format(input, ImageFormat::Tiff)
    } else {
        ImageReader::new(input).with_guessed_format()?
    };
    let mut initial_limit = budget.bytes;
    let jpeg = if reader.format() == Some(ImageFormat::Jpeg) {
        let layout = jpeg_layout(&bytes)
            .filter(|_| has_jpeg_end(&bytes))
            .ok_or_else(|| {
                ImageError::Decoding(DecodingError::new(
                    ImageFormat::Jpeg.into(),
                    "incomplete JPEG",
                ))
            })?;
        if layout.row_decode && budget.max_pixels == DEFAULT_BUDGET.max_pixels {
            budget.max_pixels = LEGACY_JPEG_PIXELS;
        }
        let pixels = budget.pixels(layout.width, layout.height)?;
        // image's JPEG adapter copies the compressed stream. Metadata can retain another
        // copy, and a buffered scan can keep two aligned i16 coefficient frames.
        let working = 2 * bytes.len() as u64 + JPEG_ROW_SCRATCH + layout.coefficient_bytes;
        budget.bytes = budget.remaining(working)?;
        // Check before the adapter copies the stream or starts raster decoding.
        budget.remaining(pixels * 4)?;
        initial_limit = budget.bytes;
        Some(layout)
    } else {
        None
    };
    if reader.format() == Some(ImageFormat::Png) {
        // PNG applies its initial limit to the inner decoder. Reserve the largest possible
        // output for this IHDR before asking it to parse the image and ancillary chunks.
        let header = bytes.get(16..25).ok_or_else(|| {
            ImageError::Decoding(DecodingError::new(
                ImageFormat::Png.into(),
                "incomplete PNG header",
            ))
        })?;
        let width = u32::from_be_bytes(header[..4].try_into().map_err(|_| limit_memory())?);
        let height = u32::from_be_bytes(header[4..8].try_into().map_err(|_| limit_memory())?);
        let components = if header[8] == 16 { 8 } else { 4 };
        // The inner PNG limit also governs compressed profiles and text. Count text
        // records separately because even a short chunk can grow a vector of structs.
        let text_overhead = png_text_chunks(&bytes)? as u64 * 512;
        let row_scratch = u64::from(width) * components * 32;
        let after_frame = budget
            .remaining(budget.pixels(width, height)? * components + text_overhead + row_scratch)?;
        initial_limit = (after_frame / 4).min(PNG_INTERNAL_LIMIT);
    }
    reader.limits(DecodeBudget::image_limits(initial_limit));
    let mut decoder = reader.into_decoder()?;
    let (width, height) = decoder.dimensions();
    if jpeg.is_some_and(|layout| (width, height) != (layout.width, layout.height)) {
        return Err(ImageError::Decoding(DecodingError::new(
            ImageFormat::Jpeg.into(),
            "inconsistent JPEG dimensions",
        )));
    }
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
        scratch.min(initial_limit)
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

fn png_text_chunks(bytes: &[u8]) -> Result<usize, ImageError> {
    let mut chunks = &bytes[8..];
    let mut text = 0;
    while let Some(header) = chunks.get(..8) {
        let (length, kind) = header.split_at(4);
        if kind == b"IEND" {
            break;
        }
        if matches!(kind, b"tEXt" | b"zTXt" | b"iTXt") {
            text += 1;
            if text > MAX_PNG_TEXT_CHUNKS {
                return Err(limit_memory());
            }
        }
        let length = u32::from_be_bytes(length.try_into().map_err(|_| limit_memory())?) as usize;
        let Some(next) = chunks.get(12..).and_then(|tail| tail.get(length..)) else {
            break;
        };
        chunks = next;
    }
    Ok(text)
}

/// A damaged PNG as Pillow reads it, for the strict decoder: the chunks before the image data as
/// they are, then the data in one sound chunk.
///
/// Pillow checks the CRC of every chunk but the image data's, where it relies on the checksum
/// inside, and stops at the end of the picture whatever follows. The decoder has the opposite
/// habit, so that checksum is checked here. It still refuses a damaged header and data that is
/// too short. `None` when there is no image data or it is corrupt.
fn repaired_png(bytes: &[u8], budget: DecodeBudget) -> Result<Option<Vec<u8>>, ImageError> {
    const FRAME: usize = 12; // Length, kind and CRC.
    let chunk = |at: usize| {
        let length = bytes.get(at..at + 4)?.try_into().ok()?;
        let kind = bytes.get(at + 4..at + 8)?;
        Some((u32::from_be_bytes(length) as usize, kind))
    };
    let mut at = 8;
    while let Some((length, kind)) = chunk(at)
        && kind != b"IDAT"
    {
        at += FRAME + length;
    }
    let Some(before) = bytes.get(..at) else {
        return Ok(None);
    };
    let size = bytes.len() + 2 * FRAME;
    budget.remaining(size as u64)?;
    let mut repaired = Vec::new();
    repaired
        .try_reserve_exact(size)
        .map_err(|_| limit_memory())?;
    repaired.extend_from_slice(before);
    repaired.extend_from_slice(b"\0\0\0\0IDAT");
    while let Some((length, kind)) = chunk(at)
        && kind == b"IDAT"
    {
        let data = &bytes[at + 8..];
        repaired.extend_from_slice(&data[..length.min(data.len())]);
        at += FRAME + length;
    }
    let (header, data) = repaired.split_at_mut(before.len() + 8);
    // Uploads are far below 4 GiB.
    header[before.len()..][..4].copy_from_slice(&(data.len() as u32).to_be_bytes());
    // Unpacks to nowhere. A picture never needs more than the budget.
    let mut unpacked = ZlibDecoder::new(&*data).take(budget.bytes);
    match io::copy(&mut unpacked, &mut io::sink()) {
        // Cut off in the checksum or before: the decoder counts the rows.
        Err(cause) if cause.kind() != io::ErrorKind::UnexpectedEof => return Ok(None),
        _ => {}
    }
    let mut crc = Crc::new();
    crc.update(b"IDAT");
    crc.update(data);
    repaired.extend_from_slice(&crc.sum().to_be_bytes());
    repaired.extend_from_slice(b"\0\0\0\0IEND\xaeB`\x82");
    Ok(Some(repaired))
}

/// The image crate skips comments in the header of plain PNM. Pillow also accepts them in
/// raster data. Binary PNM is left alone, since a byte with value 35 is a valid sample.
fn plain_pnm(bytes: &[u8], budget: DecodeBudget) -> Result<Cow<'_, [u8]>, ImageError> {
    if !matches!(bytes.get(..2), Some(b"P1" | b"P2" | b"P3")) || !bytes.contains(&b'#') {
        return Ok(Cow::Borrowed(bytes));
    }
    budget.remaining(bytes.len() as u64)?;
    let mut plain = Vec::new();
    plain
        .try_reserve_exact(bytes.len())
        .map_err(|_| limit_memory())?;
    let mut comment = false;
    for &byte in bytes {
        match byte {
            b'\r' | b'\n' => {
                comment = false;
                plain.push(byte);
            }
            b'#' => {
                comment = true;
                plain.push(b' ');
            }
            _ if !comment => plain.push(byte),
            _ => {}
        }
    }
    Ok(Cow::Owned(plain))
}

#[derive(Clone, Copy)]
struct JpegLayout {
    width: u32,
    height: u32,
    row_decode: bool,
    coefficient_bytes: u64,
}

/// Read the frame and first scan headers without touching entropy-coded data. Only a
/// baseline scan carrying every component can use the larger area for row decoding.
fn jpeg_layout(mut rest: &[u8]) -> Option<JpegLayout> {
    rest = rest.strip_prefix(b"\xff\xd8")?;
    let mut frame = None;
    while let Some(after) = rest.strip_prefix(b"\xff") {
        rest = after;
        if rest.starts_with(b"\xff") {
            continue;
        }
        let [marker, high, low, ..] = rest else {
            return None;
        };
        let length = usize::from(u16::from_be_bytes([*high, *low]));
        let payload = rest.get(3..1 + length)?;
        rest = rest.get(1 + length..)?;
        match marker {
            0xc0..=0xc2 => {
                if frame.is_some() {
                    return None;
                }
                let [precision, h1, h2, w1, w2, count, sampling @ ..] = payload else {
                    return None;
                };
                let components = usize::from(*count);
                if *precision != 8
                    || !(1..=4).contains(&components)
                    || sampling.len() != 3 * components
                {
                    return None;
                }
                let width = u32::from(u16::from_be_bytes([*w1, *w2]));
                let height = u32::from(u16::from_be_bytes([*h1, *h2]));
                let (mut max_h, mut max_v, mut sum) = (0, 0, 0);
                for component in sampling.chunks_exact(3) {
                    let h = component[1] >> 4;
                    let v = component[1] & 15;
                    if !(1..=4).contains(&h) || !(1..=4).contains(&v) {
                        return None;
                    }
                    max_h = max_h.max(h);
                    max_v = max_v.max(v);
                    sum += u64::from(h) * u64::from(v);
                }
                let blocks = u64::from(width).div_ceil(8 * u64::from(max_h))
                    * u64::from(height).div_ceil(8 * u64::from(max_v))
                    * sum;
                frame = Some((width, height, *marker == 0xc0, *count, blocks * 64 * 4));
            }
            0xda => {
                let (width, height, baseline, count, coefficients) = frame?;
                let row_decode = baseline && payload.first() == Some(&count);
                return Some(JpegLayout {
                    width,
                    height,
                    row_decode,
                    coefficient_bytes: if row_decode { 0 } else { coefficients },
                });
            }
            _ => {}
        }
    }
    None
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
    fn png_ancillary_budget_is_smaller_than_the_available_raster_budget() {
        let source = png(20, 20);
        let add_metadata = |text: &[u8]| {
            let chunk = [b"Notes\0".as_slice(), text].concat();
            let mut crc = Crc::new();
            crc.update(b"tEXt");
            crc.update(&chunk);
            [
                &source[..33],
                &(chunk.len() as u32).to_be_bytes(),
                b"tEXt",
                &chunk,
                &crc.sum().to_be_bytes(),
                &source[33..],
            ]
            .concat()
        };
        let budget = DecodeBudget {
            bytes: 64 * 1024,
            ..DEFAULT_BUDGET
        };
        assert!(read_standard_image(&add_metadata(&[b'a'; 128]), budget).is_ok());
        assert!(matches!(
            read_standard_image(&add_metadata(&[b'a'; 20 * 1024]), budget),
            Err(ImageError::Limits(_))
        ));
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
        let processor = JpegImageProcessor::default();
        let first = processor.try_start().unwrap();
        std::thread::scope(|scope| {
            let occupied = scope.spawn(|| processor.try_start().is_none());
            assert!(occupied.join().unwrap());
        });
        assert!(first.resize(b"invalid image", 160).is_err());
        drop(first);
        let second = processor.try_start().unwrap();
        assert!(second.resize(&png(128, 128), 160).is_ok());
    }

    #[test]
    fn bounded_megapixel_resize() {
        let source = png(1024, 1024);
        let output = resize_image(&source, 640).unwrap();
        let image = image::load_from_memory(&output).unwrap();
        assert_eq!((image.width(), image.height()), (640, 640));
    }

    /// What Pillow 12.3 does with the same damage, tried on Pillow: it checks the CRC of every
    /// chunk but the image data's, and what follows a complete picture may be broken.
    #[test]
    fn a_damaged_png_is_read_when_its_picture_is_whole() {
        let good = {
            let pixels = image::RgbImage::from_fn(9, 7, |x, y| {
                image::Rgb([200, (x * 20) as u8, (y * 30) as u8])
            });
            let mut out = Cursor::new(Vec::new());
            let pixels = DynamicImage::ImageRgb8(pixels);
            pixels.write_to(&mut out, ImageFormat::Png).unwrap();
            out.into_inner()
        };
        let data = good.windows(4).position(|kind| kind == b"IDAT").unwrap();
        let length = u32::from_be_bytes(good[data - 4..data].try_into().unwrap());
        let crc = data + 4 + length as usize;
        assert_eq!(&good[crc + 8..crc + 12], b"IEND");
        let changed = |at: usize, bytes: &[u8]| {
            let mut png = good.clone();
            png[at..at + bytes.len()].copy_from_slice(bytes);
            png
        };
        let whole = resize_image(&good, 160).unwrap();
        for (damage, png) in [
            ("image data CRC", changed(crc, b"\0\0\0\0")),
            ("no end chunk", good[..crc + 4].to_vec()),
            ("cut inside the CRC", good[..crc + 2].to_vec()),
            (
                "data length two too long",
                changed(data - 4, &(length + 2).to_be_bytes()),
            ),
            (
                "data length past the end",
                changed(data - 4, &1_000_000_u32.to_be_bytes()),
            ),
        ] {
            assert_eq!(resize_image(&png, 160).unwrap(), whole, "{damage}");
        }
        for (damage, png) in [
            ("header CRC", changed(29, b"\0\0\0\0")),
            (
                "half the image data",
                good[..data + 4 + length as usize / 2].to_vec(),
            ),
            (
                "data that fails its checksum as well",
                changed(crc - 4, &[1; 8]),
            ),
            ("corrupt image data", changed(data + 6, &[0xFF; 8])),
        ] {
            assert!(resize_image(&png, 160).is_err(), "{damage}");
        }
        let tight = DecodeBudget {
            bytes: 2 * good.len() as u64,
            ..DEFAULT_BUDGET
        };
        assert!(
            repaired_png(&changed(crc, b"\0\0\0\0"), tight)
                .unwrap()
                .is_some()
        );
        let tighter = DecodeBudget {
            bytes: good.len() as u64 / 2,
            ..DEFAULT_BUDGET
        };
        assert!(matches!(
            repaired_png(&good, tighter),
            Err(ImageError::Limits(_))
        ));
    }

    /// The generic sniffer knows classic TIFF only.
    #[test]
    fn a_broken_big_tiff_is_named_in_the_diagnostic() {
        let job = JpegImageProcessor::default().try_start().unwrap();
        for bytes in [b"II+\0\x08\0\0\0broken", b"II*\0\x08\0\0\0broken"] {
            assert_eq!(job.resize(bytes, 160).unwrap_err().format, "tiff");
        }
    }

    #[test]
    fn comment_heavy_plain_pnm_respects_owned_allocation() {
        let pnm = format!(
            "P3\n8 8\n255\n#{}\n{}",
            "x".repeat(4096),
            "0 0 0 ".repeat(64)
        );
        let tight = DecodeBudget {
            bytes: pnm.len() as u64 + 256,
            ..DEFAULT_BUDGET
        };
        assert!(matches!(
            read_standard_image(pnm.as_bytes(), tight),
            Err(ImageError::Limits(_))
        ));
        assert_eq!(
            read_standard_image(pnm.as_bytes(), DEFAULT_BUDGET)
                .unwrap()
                .dimensions(),
            (8, 8)
        );
    }
}
