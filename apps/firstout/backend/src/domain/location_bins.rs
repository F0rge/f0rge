//! Bins inside a location: row, bay and level.

use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use super::{
    error::{Error, Result},
    text::strip,
    time::Timestamp,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = LocationBinResponse)]
pub struct LocationBin {
    pub id: Uuid,
    pub location_id: Uuid,
    pub code: String,
    pub row_code: String,
    pub bay: i32,
    pub level: i32,
    pub is_default: bool,
    pub is_archived: bool,
    pub archived_at: Option<Timestamp>,
}

/// What a PATCH may change. `None` leaves the field alone.
#[derive(Debug, Clone, Copy, Default)]
pub struct BinChange {
    pub is_archived: Option<bool>,
    pub is_default: Option<bool>,
}

pub fn grid_bin_code(row_code: &str, bay: i32, level: i32) -> String {
    format!("{row_code}-{bay:02}-{level}")
}

pub fn normalize_row_code(raw: &str) -> Result<String> {
    let value = strip(raw).to_uppercase();
    if value.is_empty() || value.chars().count() > 8 {
        return Err(Error::validation("row_code must be 1–8 characters"));
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_pad_the_bay_only() {
        assert_eq!(grid_bin_code("A", 1, 2), "A-01-2");
        assert_eq!(grid_bin_code("A", 120, 12), "A-120-12");
    }

    #[test]
    fn row_codes_are_trimmed_and_upper_case() {
        assert_eq!(normalize_row_code(" ab ").unwrap(), "AB");
        assert!(normalize_row_code("  ").is_err());
        // Capitals can be longer than what was typed.
        assert!(normalize_row_code("ßßßßß").is_err());
    }
}
