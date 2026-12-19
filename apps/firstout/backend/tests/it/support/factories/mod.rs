//! Test data builders. One module per domain, one line per module, sorted.
//!
//! A builder has sensible defaults and setters, and an async `create(client)` that goes
//! through HTTP, so the data passes the same rules as real data. Where the route belongs to
//! a later lane, a function writes the rows with `app.sql` instead and says so.

pub mod customers;
pub mod laybys;
pub mod ledger;
pub mod locations;
pub mod portal;
pub mod price_lists;
pub mod purchasing;
pub mod record_workspace;
pub mod roles;
pub mod skus;
pub mod stock;
pub mod till;
pub mod transfers;
