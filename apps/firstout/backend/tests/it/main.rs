//! Every integration test, in one binary. `tests/test_foo.py` becomes `tests/it/foo.rs`.

mod support;

// One line per module, sorted.
mod architecture;
mod auth;
mod bins;
mod boot_fixtures;
mod catalogue_lists;
mod catalogue_lists_isolation;
mod clerk_api;
mod clerk_only_auth;
mod contract;
mod directory_scope;
mod foundation;
mod fractional_inventory;
mod health;
mod inventory_bulk;
mod ledger;
mod light_lists;
mod list_pagination;
mod locations;
mod mcp_actor;
mod migration_002;
mod password_reset;
mod permissions;
mod refusals;
mod role_user_seed;
mod session;
mod staff_tabs;
mod stock_adjustments;
mod stock_bin_allocation;
mod stock_cost;
mod stock_document_concurrency;
mod stocktakes;
mod tenant_auth_integration;
mod tenant_database;
mod tenant_identity_units;
mod tenant_signup;
mod tenant_staging_units;
mod tenant_storage;
mod users;
