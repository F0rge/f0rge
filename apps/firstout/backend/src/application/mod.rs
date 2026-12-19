//! Use cases: plain functions that take the transaction and say what happens in it.

// One line per module, sorted.
pub mod accounts;
pub mod auth;
pub mod books_events;
pub mod books_periods;
pub mod category_accounts;
pub mod customer_credit;
pub mod customers;
pub mod draft_reprice;
pub mod journal_import;
pub mod journals;
pub mod ledger;
pub mod locations;
pub mod numbering;
pub mod operator_commands;
pub mod party_archive;
pub mod permissions;
pub mod portal_identity;
pub mod ports;
pub mod price_lists;
pub mod pricing;
pub mod record_tokens;
pub mod release;
pub mod roles;
pub mod sale_line_pricing;
pub mod sales_staff;
pub mod skus;
pub mod staff_access;
pub mod staff_tab;
pub mod startup;
pub mod stored_files;
pub mod suppliers;
pub mod suspect_price;
pub mod team_settings;
pub mod users;

/// The request transaction every use case takes. `api` knows it by this name only.
pub use crate::infrastructure::db::{Isolation, Tx};
