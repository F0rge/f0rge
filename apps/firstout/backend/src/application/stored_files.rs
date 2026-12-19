//! Small copies of stored photos. Runs after the database work is done, so a slow bucket never
//! holds a connection.

use uuid::Uuid;

use super::ports::{BoundedFile, ImageJob, Storage};
use crate::domain::{
    error::Result,
    stored_files::{ImageSize, MAX_PHOTO_INPUT_BYTES, MAX_PHOTO_JPEG_BYTES, copy_path},
};

pub enum Copy {
    Made(Vec<u8>),
    /// The original is gone.
    Missing,
    /// The original is there and is not a readable image.
    Unreadable,
}

/// The copy made earlier. `None` also when an interrupted write left half of one.
pub fn existing_copy(
    storage: &dyn Storage,
    tenant: Uuid,
    storage_key: &str,
    size: ImageSize,
) -> Result<Option<Vec<u8>>> {
    let reference = storage.reference(tenant, &copy_path(storage_key, size))?;
    match storage.read_bounded(tenant, &reference, MAX_PHOTO_JPEG_BYTES)? {
        BoundedFile::Bytes(bytes) if bytes.ends_with(b"\xff\xd9") => Ok(Some(bytes)),
        _ => Ok(None),
    }
}

/// Makes the copy and stores it for the next request. Failing to store it is only logged.
pub fn make_copy(
    storage: &dyn Storage,
    decoder: Box<dyn ImageJob>,
    tenant: Uuid,
    storage_key: &str,
    size: ImageSize,
) -> Result<Copy> {
    let original = match storage.read_bounded(tenant, storage_key, MAX_PHOTO_INPUT_BYTES)? {
        BoundedFile::Missing => return Ok(Copy::Missing),
        BoundedFile::TooLarge => return Ok(Copy::Unreadable),
        BoundedFile::Bytes(bytes) => bytes,
    };
    let resized = decoder.resize(&original, size.longest_edge());
    drop(original);
    // A slow cache write must not hold the decoder while another cold copy can be made.
    drop(decoder);
    let small = match resized {
        Ok(small) => small,
        Err(cause) => {
            tracing::warn!(error = %cause, "could not resize stored photo");
            return Ok(Copy::Unreadable);
        }
    };
    let saved = storage
        .reference(tenant, &copy_path(storage_key, size))
        .and_then(|reference| storage.overwrite(tenant, &reference, &small));
    if let Err(cause) = saved {
        tracing::warn!(error = %cause, storage_key, "could not store the small copy");
    }
    Ok(Copy::Made(small))
}
