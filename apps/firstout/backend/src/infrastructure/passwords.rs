//! Password digests. Nobody signs in with them: Clerk does that. They are kept for import.

use crate::domain::error::{Error, Result};

/// A bcrypt digest in Python's `$2b$` form, cost 12.
pub fn hash_password(password: &str) -> Result<String> {
    bcrypt::hash(password, bcrypt::DEFAULT_COST).map_err(Error::internal)
}
