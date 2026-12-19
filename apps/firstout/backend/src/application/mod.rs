//! Use cases: plain functions that take the transaction and say what happens in it.

// One line per module, sorted.
pub mod accounts;
pub mod auth;
pub mod catalogue_lists;
pub mod cost_audit;
pub mod inventory;
pub mod location_bins;
pub mod locations;
pub mod numbering;
pub mod party_archive;
pub mod permissions;
pub mod portal_identity;
pub mod ports;
pub mod record_tokens;
pub mod roles;
pub mod sku_classification;
pub mod skus;
pub mod staff_access;
pub mod staff_tab;
pub mod startup;
pub mod stock_availability;
pub mod stock_movements;
pub mod stocktakes;
pub mod stored_files;
pub mod team_settings;
pub mod users;

/// The request transaction every use case takes. `api` knows it by this name only.
pub use crate::infrastructure::db::{Isolation, Tx};
