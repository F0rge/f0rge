//! Test data builders. One module per domain, one line per module, sorted.
//!
//! A builder has sensible defaults and setters, and an async `create(client)` that goes
//! through HTTP, so the data passes the same rules as real data. Where the route belongs to
//! a later lane, a function writes the rows with `app.sql` instead and says so.

pub mod accounts;
pub mod bank;
pub mod bills;
pub mod books;
pub mod catalogue;
pub mod clerk;
pub mod concurrency;
pub mod curated_archive;
pub mod customers;
pub mod document_intake;
pub mod fulfilment;
pub mod invoices;
pub mod kits;
pub mod laybys;
pub mod ledger;
pub mod locations;
pub mod mcp;
pub mod orders;
pub mod parties;
pub mod photos;
pub mod portal;
pub mod price_lists;
pub mod purchase_orders;
pub mod purchasing;
pub mod record_workspace;
pub mod reorder;
pub mod roles;
pub mod rows;
pub mod skus;
pub mod stock;
pub mod storefront;
pub mod till;
pub mod till_baskets;
pub mod transfers;
pub mod values;
pub mod vat201;
pub mod workspace_data;
pub mod workspace_registry;
pub mod workspace_rules;
