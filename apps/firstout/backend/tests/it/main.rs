//! Every integration test, in one binary. `tests/test_foo.py` becomes `tests/it/foo.rs`.

mod support;

// One line per module, sorted.
mod auth;
mod boot_fixtures;
mod clerk_only_auth;
mod directory_scope;
mod foundation;
mod health;
mod locations;
mod mcp_actor;
mod migration_002;
mod password_reset;
mod permissions;
mod role_user_seed;
mod staff_tabs;
mod tenant_auth_integration;
mod tenant_database;
mod tenant_identity_units;
mod tenant_signup;
mod tenant_staging_units;
mod tenant_storage;
mod users;
