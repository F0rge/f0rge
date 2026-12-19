//! Small copies of stored photos. Runs after the database work is done, so a slow bucket never
//! holds a connection.

use std::sync::{Mutex, PoisonError};

use uuid::Uuid;

use super::ports::Storage;
use crate::{
    domain::{
        error::Result,
        stored_files::{ImageSize, copy_path},
    },
    infrastructure::images,
};

/// One photo unpacks at a time: each can take a hundred megabytes.
static RESIZE: Mutex<()> = Mutex::new(());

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
    let copy = storage.read(tenant, &reference)?;
    Ok(copy.filter(|data| data.ends_with(b"\xff\xd9")))
}

/// Makes the copy and stores it for the next request. Failing to store it is only logged.
pub fn make_copy(
    storage: &dyn Storage,
    tenant: Uuid,
    storage_key: &str,
    size: ImageSize,
) -> Result<Copy> {
    let Some(original) = storage.read(tenant, storage_key)? else {
        return Ok(Copy::Missing);
    };
    let resized = {
        let _one_at_a_time = RESIZE.lock().unwrap_or_else(PoisonError::into_inner);
        images::resize_image(&original, size.longest_edge())
    };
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
