//! Every integration test, in one binary. `tests/test_foo.py` becomes `tests/it/foo.rs`.

mod support;

// One line per module, sorted.
mod architecture;
mod auth;
mod boot_fixtures;
mod clerk_api;
mod clerk_only_auth;
mod company_settings_wave2;
mod contract;
mod customer_portal_clerk;
mod directory_scope;
mod document_numbering;
mod document_template;
mod foundation;
mod health;
mod ledger;
mod locations;
mod mcp_actor;
mod migration_002;
mod password_reset;
mod permissions;
mod role_user_seed;
mod route_access;
mod session;
mod session_ttl;
mod settings_logo;
mod staff_administration;
mod staff_tabs;
mod tenant_auth_integration;
mod tenant_database;
mod tenant_identity_units;
mod tenant_signup;
mod tenant_staging_units;
mod tenant_storage;
mod till_hold_hours_setting;
mod users;
