//! A generated fixture PDF must still be a regular file beneath its tenant's local root.

use std::path::{Path, PathBuf};

use uuid::Uuid;

pub(crate) fn is_local_fixture(reference: &str, team: Uuid, relative: &str) -> bool {
    let path = Path::new(reference);
    let suffix = PathBuf::from("tenants")
        .join(team.to_string())
        .join(relative);
    if !path.is_absolute() || !path.ends_with(&suffix) {
        return false;
    }
    let Some(root) = path.ancestors().nth(suffix.components().count()) else {
        return false;
    };
    match (root.canonicalize(), path.canonicalize()) {
        (Ok(root), Ok(file)) => file == root.join(suffix) && file.is_file(),
        _ => false,
    }
}
