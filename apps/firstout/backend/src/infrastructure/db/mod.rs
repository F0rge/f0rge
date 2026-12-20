//! PostgreSQL: the pool, the request transaction and one repository module per domain.

pub mod functions;
pub mod isolation;
pub mod migrations;
mod rows;
pub mod schema;
mod tx;
pub mod types;

// Repositories. One line per module, sorted.
pub mod accounts;
pub mod audit;
pub mod bills;
pub mod books_events;
pub mod books_periods;
pub mod books_reports;
pub mod catalogue_imports;
pub mod catalogue_lists;
pub mod cost_audit;
pub mod credit_notes;
pub mod curated_catalogue;
pub mod customers;
pub mod directory;
pub mod document_intake;
pub mod document_sequences;
pub mod draft_documents;
pub mod journals;
pub mod location_bins;
pub mod location_stock;
pub mod locations;
pub mod operator_commands;
pub mod payment_terms;
pub mod payments;
pub mod portal;
pub mod price_lists;
pub mod proformas;
pub mod purchase_orders;
pub mod records;
pub mod reorder;
pub mod reports;
pub mod roles;
pub mod sales_staff;
pub mod search;
pub mod sku_archive;
pub mod sku_bom;
pub mod sku_stock_figures;
pub mod sku_supplier_prices;
pub mod skus;
pub mod stock_adjustments;
pub mod stock_reservations;
pub mod stocktakes;
pub mod suppliers;
pub mod tax_invoices;
pub mod team_settings;
pub mod tenant_signup;
pub mod vat201;

pub use tx::{Db, IntegrityViolation, Isolation, OnIntegrity, StatementLog, Tx};
