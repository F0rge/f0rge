//! Use cases: plain functions that take the transaction and say what happens in it.

// One line per module, sorted.
pub mod accounts;
pub mod auth;
pub mod clerk_webhooks;
pub mod locations;
pub mod numbering;
pub mod organisations;
pub mod party_archive;
pub mod permissions;
pub mod portal_identity;
pub mod ports;
pub mod record_tokens;
pub mod roles;
pub mod settings;
pub mod skus;
pub mod staff_access;
pub mod staff_tab;
pub mod startup;
pub mod stored_files;
pub mod team_settings;
pub mod tenant_signup;
pub mod users;

/// The request transaction every use case takes. `api` knows it by this name only.
pub use crate::infrastructure::db::{Isolation, Tx};
