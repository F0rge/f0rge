//! Firstout's API. Layers: `api` → `application` → `domain`; `infrastructure` implements
//! the ports of `application`. See `docs/rust-conventions.md`.

pub mod api;
pub mod app;
pub mod application;
pub mod config;
pub mod domain;
pub mod infrastructure;
pub mod state;
