//! Use cases: plain functions that take the transaction and say what happens in it.

// One line per module, sorted.
pub mod accounts;
pub mod auth;
pub mod locations;
pub mod operator_commands;
pub mod permissions;
pub mod portal_identity;
pub mod ports;
pub mod release;
pub mod roles;
pub mod staff_access;
pub mod staff_tab;
pub mod startup;
pub mod users;

/// The request transaction every use case takes. `api` knows it by this name only.
pub use crate::infrastructure::db::{Isolation, Tx};
