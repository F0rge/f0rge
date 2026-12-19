//! Palette TIFF support using the same TIFF codec as the normal image reader.

use std::io::{self, Cursor, Read, Seek, SeekFrom};

use image::{
    DynamicImage, ImageError, ImageFormat, RgbImage, error::DecodingError, metadata::Orientation,
};
use tiff::{
    ColorType,
    decoder::{Decoder, DecodingResult, Limits},
    tags::{Tag, Type},
};

use super::images::{DecodeBudget, TIFF_SCRATCH, limit_memory};

pub(super) fn looks_like_tiff(bytes: &[u8]) -> bool {
    matches!(
        bytes.get(..4),
        Some(b"II*\0" | b"MM\0*" | b"II+\0" | b"MM\0+")
    )
}

/// Check the first directory before constructing the codec, which reads its metadata
/// before it accepts caller-provided limits. Return the inline photometric tag for a palette.
pub(super) fn palette_tag(bytes: &[u8]) -> Result<Option<usize>, ImageError> {
    let little = bytes.starts_with(b"II");
    let big = matches!(bytes.get(..4), Some(b"II+\0" | b"MM\0+"));
    let number = |start: usize, size: usize| {
        let data = bytes.get(start..start.checked_add(size)?)?;
        let mut word = [0; 8];
        if little {
            word[..size].copy_from_slice(data);
            Some(u64::from_le_bytes(word))
        } else {
            word[8 - size..].copy_from_slice(data);
            Some(u64::from_be_bytes(word))
        }
    };
    let (offset_pos, offset_size, count_size, entry_size) =
        if big { (8, 8, 8, 20) } else { (4, 4, 2, 12) };
    let offset = number(offset_pos, offset_size)
        .and_then(|offset| usize::try_from(offset).ok())
        .ok_or_else(invalid_directory)?;
    let count = number(offset, count_size).ok_or_else(invalid_directory)?;
    if count > 256 {
        return Err(limit_memory());
    }
    let entries = offset
        .checked_add(count_size)
        .ok_or_else(invalid_directory)?;
    let end = entries
        .checked_add(count as usize * entry_size)
        .ok_or_else(invalid_directory)?;
    bytes.get(entries..end).ok_or_else(invalid_directory)?;
    for tag in (entries..end).step_by(entry_size) {
        let value = tag + 4 + offset_size;
        if number(tag, 2) == Some(262)
            && number(tag + 2, 2) == Some(3)
            && number(tag + 4, offset_size) == Some(1)
            && number(value, 2) == Some(3)
        {
            return Ok(Some(value));
        }
    }
    Ok(None)
}

/// The codec already understands TIFF compression, predictors, tiles and strips. Read the
/// index plane as unsigned grayscale so it does not reject the palette photometric tag.
struct IndexReader<'a> {
    cursor: Cursor<&'a [u8]>,
    photometric: usize,
    black_is_zero: [u8; 2],
}

impl Read for IndexReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let start = self.cursor.position();
        let count = self.cursor.read(buf)?;
        for (index, byte) in self.black_is_zero.iter().enumerate() {
            if let Some(offset) = ((self.photometric + index) as u64).checked_sub(start)
                && offset < count as u64
            {
                buf[offset as usize] = *byte;
            }
        }
        Ok(count)
    }
}

impl Seek for IndexReader<'_> {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.cursor.seek(position)
    }
}

pub(super) fn read_palette(
    bytes: &[u8],
    photometric: usize,
    budget: DecodeBudget,
) -> Result<RgbImage, ImageError> {
    let little = bytes.starts_with(b"II");
    let black_is_zero = if little { [1, 0] } else { [0, 1] };
    let mut decoder = Decoder::new(IndexReader {
        cursor: Cursor::new(bytes),
        photometric,
        black_is_zero,
    })
    .map_err(tiff_error)?;
    let (width, height) = decoder.dimensions().map_err(tiff_error)?;
    let pixels = budget.pixels(width, height)?;
    let ColorType::Gray(bits @ (1 | 2 | 4 | 8)) = decoder.colortype().map_err(tiff_error)? else {
        return Err(tiff_error("unsupported palette index depth"));
    };
    let row_bytes = (u64::from(width) * u64::from(bits)).div_ceil(8);
    let indices_bytes = row_bytes * u64::from(height);
    let rgb_bytes = pixels * 3;
    let colors = 1 << bits;
    let palette_bytes = 3 * colors * size_of::<u16>();
    let scratch = budget.remaining(indices_bytes + rgb_bytes * 2 + palette_bytes as u64)?;
    let mut limits = Limits::default();
    limits.decoding_buffer_size = indices_bytes as usize;
    limits.intermediate_buffer_size = scratch.min(TIFF_SCRATCH) as usize;
    limits.ifd_value_size = palette_bytes;
    decoder = decoder.with_limits(limits);

    let orientation = decoder
        .find_tag(Tag::Orientation)
        .map_err(tiff_error)?
        .and_then(|tag| Orientation::from_exif(u8::try_from(tag.into_u16().ok()?).ok()?))
        .unwrap_or(Orientation::NoTransforms);
    // Read exactly the map's bytes. Expanding the tag into TIFF Value enums
    // uses the raster allocator's limit and can exceed the tiny index plane.
    let mut palette = [0; 3 * 256 * size_of::<u16>()];
    let mut tags = decoder.image_ifd();
    let has_map = tags.find_entry(Tag::ColorMap).is_some_and(|entry| {
        entry.field_type() == Type::SHORT && entry.count() == (3 * colors) as u64
    });
    if !has_map
        || tags
            .find_tag_bytes(Tag::ColorMap, &mut palette[..palette_bytes], 0)
            .map_err(tiff_error)?
            != Some(palette_bytes)
    {
        return Err(tiff_error("incomplete TIFF color map"));
    }
    let high_byte = usize::from(little);
    let channel = |index| palette[2 * index + high_byte];
    let DecodingResult::U8(data) = decoder.read_image().map_err(tiff_error)? else {
        return Err(tiff_error("invalid palette indices"));
    };
    if data.len() as u64 != indices_bytes {
        return Err(tiff_error("incomplete palette image"));
    }
    let mut rgb = Vec::new();
    rgb.try_reserve_exact(rgb_bytes as usize)
        .map_err(|_| limit_memory())?;
    for row in data.chunks_exact(row_bytes as usize) {
        for x in 0..width as usize {
            let bit = x * usize::from(bits);
            let shift = 8 - usize::from(bits) - bit % 8;
            let index = (usize::from(row[bit / 8]) >> shift) & (colors - 1);
            rgb.extend([
                channel(index),
                channel(index + colors),
                channel(index + 2 * colors),
            ]);
        }
    }
    let mut image = DynamicImage::ImageRgb8(
        RgbImage::from_raw(width, height, rgb).ok_or_else(|| tiff_error("invalid RGB buffer"))?,
    );
    image.apply_orientation(orientation);
    Ok(image.into_rgb8())
}

fn invalid_directory() -> ImageError {
    tiff_error("invalid TIFF directory")
}

fn tiff_error(error: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> ImageError {
    ImageError::Decoding(DecodingError::new(ImageFormat::Tiff.into(), error))
}
