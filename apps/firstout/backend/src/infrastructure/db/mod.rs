//! PostgreSQL: the pool, the request transaction and one repository module per domain.

pub mod functions;
pub mod isolation;
pub mod migrations;
pub mod schema;
mod tx;
pub mod types;

// Repositories. One line per module, sorted.
pub mod accounts;
pub mod directory;
pub mod locations;
pub mod operator_commands;
pub mod portal;
pub mod roles;

pub use tx::{Db, IntegrityViolation, Isolation, OnIntegrity, StatementLog, Tx};
