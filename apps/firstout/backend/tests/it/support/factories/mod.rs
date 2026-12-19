//! Test data builders. One module per domain, one line per module, sorted.
//!
//! A builder has sensible defaults, `with`-style setters and an async `create(client)` that
//! goes through HTTP when a route exists, so the data passes the same rules as real data.

pub mod locations;
pub mod roles;
