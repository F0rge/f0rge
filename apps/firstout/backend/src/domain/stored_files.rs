//! Names for files in storage.

use sha2::{Digest, Sha256};

use super::identity::hex;
use crate::text_enum;

text_enum! {
    /// Small copies of a stored photo.
    pub enum ImageSize: Literal { Thumb = "thumb", Card = "card" }
}

pub const UPLOAD_LONGEST_EDGE: u32 = 2048;
pub const MAX_PHOTO_INPUT_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_PHOTO_JPEG_BYTES: usize = 16 * 1024 * 1024;

impl ImageSize {
    /// In pixels.
    pub fn longest_edge(self) -> u32 {
        match self {
            Self::Thumb => 160,
            Self::Card => 640,
        }
    }
}

/// Identifies stored files by their keys alone. A key names its bytes for good: a new way to
/// write a photo must use a new key.
pub fn keys_digest(storage_keys: &[&str]) -> String {
    hex(&Sha256::digest(storage_keys.join("\n")))
}

/// Identifies a file by its bytes.
pub fn content_digest(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// Where the small copy of a photo lives, relative to the business's folder.
pub fn copy_path(storage_key: &str, size: ImageSize) -> String {
    format!(
        "derived/{}-{}.jpg",
        keys_digest(&[storage_key]),
        size.longest_edge()
    )
}

pub fn media_type_for_storage_key(storage_key: &str) -> &'static str {
    let key = storage_key.to_lowercase();
    if key.ends_with(".png") {
        "image/png"
    } else if key.ends_with(".jpg") || key.ends_with(".jpeg") {
        "image/jpeg"
    } else {
        "application/pdf"
    }
}
