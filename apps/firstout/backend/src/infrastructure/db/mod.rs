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
pub mod bills;
pub mod books_events;
pub mod books_periods;
pub mod catalogue_lists;
pub mod cost_audit;
pub mod credit_notes;
pub mod customer_portal;
pub mod customers;
pub mod deliveries;
pub mod directory;
pub mod document_sequences;
pub mod draft_documents;
pub mod journals;
pub mod laybys;
pub mod location_bins;
pub mod location_stock;
pub mod locations;
pub mod operator_commands;
pub mod payment_terms;
pub mod payments;
pub mod picks;
pub mod portal;
pub mod price_lists;
pub mod quotes;
pub mod roles;
pub mod sale_kit_stock;
pub mod sales_orders;
pub mod sales_staff;
pub mod sku_archive;
pub mod sku_bom;
pub mod sku_stock_figures;
pub mod sku_supplier_prices;
pub mod skus;
pub mod stock_adjustments;
pub mod stock_reservations;
pub mod stock_returns;
pub mod stocktakes;
pub mod storefront_fulfillment;
pub mod suppliers;
pub mod tax_invoices;
pub mod team_settings;
pub mod tenant_signup;
pub mod transfers;

pub use tx::{Db, IntegrityViolation, Isolation, OnIntegrity, StatementLog, Tx};
