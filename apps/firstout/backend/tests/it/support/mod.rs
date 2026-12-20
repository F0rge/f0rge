//! Everything a test needs. Start with `TestApp::new().await`; see
//! `docs/rust-conventions.md` for the table from Python fixtures to these calls.

// Lanes start using these one by one.
#![allow(dead_code, unused_imports)]

mod app;
pub mod clerk;
mod client;
mod database;
pub mod factories;
pub mod fakes;
pub mod logs;
pub mod pdf;

pub use app::{OWNER_EMAIL, TestApp, row, state_on};
pub use client::{Client, Response};
pub use database::{APP_ROLE, TestDatabase};
