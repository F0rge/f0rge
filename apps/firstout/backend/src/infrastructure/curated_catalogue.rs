//! Bounded ZIP and JPEG decoding for an owner-supplied catalogue.

use std::{collections::HashSet, io::Cursor};

use flate2::{Decompress, FlushDecompress, Status};
use image::{ImageFormat, ImageReader};
use sha2::{Digest, Sha256};

use crate::domain::{
    curated_catalogue::{
        CuratedCatalogueManifest, MAX_ARCHIVE_BYTES, MAX_CATALOGUE_SKUS, ReviewedCatalogue,
    },
    error::{Error, Result},
    identity::hex,
};

const MAX_UNPACKED_BYTES: usize = 64 * 1024 * 1024;
const MAX_IMAGE_BYTES: usize = 2 * 1024 * 1024;
const MAX_MANIFEST_BYTES: usize = 256 * 1024;
const MAX_RATIO: usize = 64;

const END: &[u8] = b"PK\x05\x06";
const END64: &[u8] = b"PK\x06\x06";
const LOCATOR64: &[u8] = b"PK\x06\x07";
const CENTRAL: &[u8] = b"PK\x01\x02";
const LOCAL: &[u8] = b"PK\x03\x04";

fn unreadable() -> Error {
    Error::validation("The catalogue archive or its image data is unreadable")
}

fn unsupported() -> Error {
    Error::validation("The ZIP contains an unsupported or oversized entry")
}

pub fn digest(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

pub fn validate_jpeg(data: &[u8]) -> Result<()> {
    let reader = || ImageReader::with_format(Cursor::new(data), ImageFormat::Jpeg);
    let (width, height) = reader().into_dimensions().map_err(|_| unreadable())?;
    if u64::from(width) * u64::from(height) > 16_000_000 {
        return Err(Error::validation(
            "JPG photos must have no more than 16 megapixels",
        ));
    }
    reader().decode().map_err(|_| unreadable())?;
    Ok(())
}

pub fn read_catalogue_archive(
    bytes: &[u8],
    manifest_from_bytes: impl FnOnce(&[u8]) -> Result<CuratedCatalogueManifest>,
) -> Result<ReviewedCatalogue> {
    if bytes.is_empty() || bytes.len() > MAX_ARCHIVE_BYTES {
        return Err(Error::validation(
            "Upload a catalogue ZIP smaller than 40 MiB",
        ));
    }
    let entries = directory(bytes)?;
    let names: HashSet<_> = entries.iter().map(|entry| entry.name).collect();
    if names.len() != entries.len() || entries.len() > 1 + 3 * MAX_CATALOGUE_SKUS {
        return Err(Error::validation(
            "The archive has duplicate filenames or too many entries",
        ));
    }
    let manifest_entry = entries
        .iter()
        .find(|entry| entry.name == b"manifest.json")
        .ok_or_else(|| Error::validation("The archive needs a manifest.json file"))?;
    let mut total = 0;
    for entry in &entries {
        let limit = if entry.name == b"manifest.json" {
            MAX_MANIFEST_BYTES
        } else {
            MAX_IMAGE_BYTES
        };
        if !matches!(entry.method, 0 | 8)
            || entry.flags & 1 != 0
            || entry.size == 0
            || entry.size > limit
            || entry.size > entry.compressed_size.saturating_mul(MAX_RATIO)
            || entry.name.contains(&b'/')
            || entry.name.contains(&b'\\')
        {
            return Err(unsupported());
        }
        total += entry.size;
    }
    if total > MAX_UNPACKED_BYTES {
        return Err(Error::validation("The unpacked catalogue exceeds 64 MiB"));
    }
    let manifest = manifest_from_bytes(&manifest_entry.read(bytes)?)?;
    let photos: Vec<_> = manifest.skus.iter().flat_map(|row| row.photos()).collect();
    let photo_names: HashSet<_> = photos
        .iter()
        .map(|photo| photo.filename.as_bytes())
        .collect();
    if photo_names.len() != photos.len()
        || names.len() != photo_names.len() + 1
        || !photo_names.is_subset(&names)
    {
        return Err(Error::validation(
            "Archive files must match the photos in the manifest",
        ));
    }

    let mut images = Vec::with_capacity(photos.len());
    for photo in photos {
        let entry = entries
            .iter()
            .find(|entry| entry.name == photo.filename.as_bytes())
            .ok_or_else(unreadable)?;
        let data = entry.read(bytes)?;
        validate_jpeg(&data)?;
        if digest(&data) != photo.sha256 {
            return Err(Error::validation(format!(
                "Photo checksum differs from the manifest: {}",
                photo.filename
            )));
        }
        images.push((photo.filename.clone(), data));
    }
    Ok(ReviewedCatalogue { manifest, images })
}

struct Entry<'a> {
    name: &'a [u8],
    flags: u16,
    method: u16,
    crc: u32,
    compressed_size: usize,
    size: usize,
    start: usize,
    end: usize,
}

impl Entry<'_> {
    fn read(&self, bytes: &[u8]) -> Result<Vec<u8>> {
        let local = slice(bytes, self.start, 30)?;
        if !local.starts_with(LOCAL) || u16_at(local, 8)? != self.method {
            return Err(unreadable());
        }
        let name_len = usize::from(u16_at(local, 26)?);
        if slice(bytes, self.start + 30, name_len)? != self.name {
            return Err(unreadable());
        }
        let start = self.start + 30 + name_len + usize::from(u16_at(local, 28)?);
        if start
            .checked_add(self.compressed_size)
            .is_none_or(|end| end > self.end)
        {
            return Err(unreadable());
        }
        let compressed = slice(bytes, start, self.compressed_size)?;
        let data = if self.method == 0 {
            if self.compressed_size != self.size {
                return Err(unreadable());
            }
            compressed.to_vec()
        } else {
            // The one extra byte distinguishes a stream that exceeds its declaration
            // from a legal stream that ends exactly at the declared length.
            let mut output = vec![0; self.size + 1];
            let mut decoder = Decompress::new(false);
            let status = decoder
                .decompress(compressed, &mut output, FlushDecompress::Finish)
                .map_err(|_| unreadable())?;
            if status != Status::StreamEnd || decoder.total_out() != self.size as u64 {
                return Err(unreadable());
            }
            output.truncate(self.size);
            output
        };
        if data.len() != self.size || crc32fast::hash(&data) != self.crc {
            return Err(unreadable());
        }
        Ok(data)
    }
}

fn directory(bytes: &[u8]) -> Result<Vec<Entry<'_>>> {
    if bytes.len() < 22 {
        return Err(unreadable());
    }
    let end = (bytes.len().saturating_sub(22 + u16::MAX as usize)..=bytes.len() - 22)
        .rev()
        .find(|&at| {
            bytes[at..].starts_with(END)
                && u16_at(bytes, at + 20).is_ok_and(|len| at + 22 + usize::from(len) == bytes.len())
        })
        .ok_or_else(unreadable)?;
    let (entries, central_len, central_offset, directory_end) = directory_dimensions(bytes, end)?;
    if entries > 1 + 3 * MAX_CATALOGUE_SKUS {
        return Err(Error::validation(
            "The archive has duplicate filenames or too many entries",
        ));
    }
    let central_at = directory_end
        .checked_sub(central_len)
        .ok_or_else(unreadable)?;
    let base = central_at
        .checked_sub(central_offset)
        .ok_or_else(unreadable)?;
    let mut central = slice(bytes, central_at, central_len)?;
    let mut found = Vec::with_capacity(entries);
    for _ in 0..entries {
        if !central.starts_with(CENTRAL) {
            return Err(unreadable());
        }
        let name_len = usize::from(u16_at(central, 28)?);
        let extra_len = usize::from(u16_at(central, 30)?);
        let comment_len = usize::from(u16_at(central, 32)?);
        let extra = slice(central, 46 + name_len, extra_len)?;
        let [size, compressed_size, local_start] = sizes_and_offset(central, extra)?;
        found.push(Entry {
            name: slice(central, 46, name_len)?,
            flags: u16_at(central, 8)?,
            method: u16_at(central, 10)?,
            crc: u32_at(central, 16)?,
            compressed_size,
            size,
            start: base.checked_add(local_start).ok_or_else(unreadable)?,
            end: central_at,
        });
        central = central
            .get(46 + name_len + extra_len + comment_len..)
            .ok_or_else(unreadable)?;
    }
    if !central.is_empty() {
        return Err(unreadable());
    }
    found.sort_unstable_by_key(|entry| entry.start);
    let mut following = central_at;
    for entry in found.iter_mut().rev() {
        entry.end = following;
        following = entry.start;
    }
    Ok(found)
}

// A small archive can carry ZIP64 metadata when a writer streams the file.
fn directory_dimensions(bytes: &[u8], end: usize) -> Result<(usize, usize, usize, usize)> {
    let footer = &bytes[end..];
    if let Some(at) = end.checked_sub(20)
        && bytes[at..].starts_with(LOCATOR64)
    {
        if u32_at(bytes, at + 4)? != 0 || u32_at(bytes, at + 16)? != 1 {
            return Err(unreadable());
        }
        let start = at.checked_sub(56).ok_or_else(unreadable)?;
        let end64 = slice(bytes, start, 56)?;
        if !end64.starts_with(END64) || u32_at(end64, 16)? != 0 || u32_at(end64, 20)? != 0 {
            return Err(unreadable());
        }
        let count = size64(end64, 32)?;
        if count != size64(end64, 24)? {
            return Err(unreadable());
        }
        return Ok((count, size64(end64, 40)?, size64(end64, 48)?, start));
    }
    let entries = usize::from(u16_at(footer, 10)?);
    if u16_at(footer, 4)? != 0
        || u16_at(footer, 6)? != 0
        || usize::from(u16_at(footer, 8)?) != entries
    {
        return Err(unreadable());
    }
    Ok((
        entries,
        u32_at(footer, 12)? as usize,
        u32_at(footer, 16)? as usize,
        end,
    ))
}

fn sizes_and_offset(central: &[u8], mut extra: &[u8]) -> Result<[usize; 3]> {
    let values = [
        u32_at(central, 24)?,
        u32_at(central, 20)?,
        u32_at(central, 42)?,
    ];
    let mut sizes = values.map(|value| value as usize);
    if !values.contains(&u32::MAX) {
        return Ok(sizes);
    }
    while !extra.is_empty() {
        let kind = u16_at(extra, 0)?;
        let len = usize::from(u16_at(extra, 2)?);
        if kind == 1 {
            let zip64 = slice(extra, 4, len)?;
            let mut cursor = 0;
            for (known, size) in values.into_iter().zip(&mut sizes) {
                if known == u32::MAX {
                    *size = size64(zip64, cursor)?;
                    cursor += 8;
                }
            }
            return Ok(sizes);
        }
        extra = extra.get(4 + len..).ok_or_else(unreadable)?;
    }
    Err(unreadable())
}

fn size64(bytes: &[u8], at: usize) -> Result<usize> {
    let bytes = slice(bytes, at, 8)?.try_into().map_err(|_| unreadable())?;
    usize::try_from(u64::from_le_bytes(bytes)).map_err(|_| unreadable())
}

fn slice(bytes: &[u8], at: usize, len: usize) -> Result<&[u8]> {
    let end = at.checked_add(len).ok_or_else(unreadable)?;
    bytes.get(at..end).ok_or_else(unreadable)
}

fn u16_at(bytes: &[u8], at: usize) -> Result<u16> {
    let bytes = slice(bytes, at, 2)?.try_into().map_err(|_| unreadable())?;
    Ok(u16::from_le_bytes(bytes))
}

fn u32_at(bytes: &[u8], at: usize) -> Result<u32> {
    let bytes = slice(bytes, at, 4)?.try_into().map_err(|_| unreadable())?;
    Ok(u32::from_le_bytes(bytes))
}
