//! Use cases: plain functions that take the transaction and say what happens in it.

// One line per module, sorted.
pub mod accounts;
pub mod auth;
pub mod bank_rules;
pub mod bills;
pub mod books_events;
pub mod books_periods;
pub mod catalogue_lists;
pub mod category_accounts;
pub mod clerk_webhooks;
pub mod cost_audit;
pub mod credit_notes;
pub mod customer_credit;
pub mod customers;
pub mod draft_reprice;
pub mod inventory;
pub mod journal_import;
pub mod journals;
pub mod ledger;
pub mod location_bins;
pub mod locations;
pub mod numbering;
pub mod operator_commands;
pub mod organisations;
pub mod party_archive;
pub mod payments;
pub mod permissions;
pub mod portal_identity;
pub mod ports;
pub mod price_lists;
pub mod pricing;
pub mod record_tokens;
pub mod release;
pub mod repeating_invoices;
pub mod roles;
pub mod sale_line_pricing;
pub mod sales_staff;
pub mod settings;
pub mod sku_classification;
pub mod skus;
pub mod staff_access;
pub mod staff_tab;
pub mod startup;
pub mod stock_availability;
pub mod stock_movements;
pub mod stocktakes;
pub mod stored_files;
pub mod suppliers;
pub mod suspect_price;
pub mod tax_invoice_issue;
pub mod tax_invoices;
pub mod team_settings;
pub mod tenant_signup;
pub mod users;

/// The request transaction every use case takes. `api` knows it by this name only.
pub use crate::infrastructure::db::{Isolation, Tx};
