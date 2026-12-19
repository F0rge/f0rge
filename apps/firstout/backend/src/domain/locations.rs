//! Shops and warehouses, and the bins inside them.

use uuid::Uuid;

use super::time::Timestamp;
use crate::text_enum;

text_enum! {
    pub enum LocationType { Warehouse = "warehouse", Showroom = "showroom" }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Location {
    pub id: Uuid,
    pub name: String,
    pub kind: LocationType,
    pub is_archived: bool,
    pub archived_at: Option<Timestamp>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// What a PATCH may change. `None` leaves the field alone.
#[derive(Debug, Clone, Default)]
pub struct LocationChange {
    pub name: Option<String>,
    pub is_archived: Option<bool>,
}

/// The home business's locations on a new database.
pub const SEED_LOCATIONS: [(&str, LocationType); 2] = [
    ("Kramerville", LocationType::Warehouse),
    ("Bedfordview", LocationType::Showroom),
];
/// Where till staff work unless told otherwise.
pub const TILL_DEFAULT: (&str, LocationType) = SEED_LOCATIONS[1];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewBin {
    pub location_id: Uuid,
    pub code: String,
    pub row_code: String,
    pub bay: i32,
    pub level: i32,
    pub is_default: bool,
}

/// The default bin every location starts with.
pub fn floor_bin(location_id: Uuid) -> NewBin {
    NewBin {
        location_id,
        code: "FLOOR".into(),
        row_code: "F".into(),
        bay: 1,
        level: 1,
        is_default: true,
    }
}
