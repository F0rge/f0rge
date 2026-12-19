//! Every integration test, in one binary. `tests/test_foo.py` becomes `tests/it/foo.rs`.

mod support;

// One line per module, sorted.
mod architecture;
mod auth;
mod boot_fixtures;
mod clerk_api;
mod clerk_only_auth;
mod contract;
mod customer_portal;
mod directory_scope;
mod foundation;
mod health;
mod laybys;
mod ledger;
mod locations;
mod mcp_actor;
mod migration_002;
mod password_reset;
mod permissions;
mod price_classification;
mod quote_conversion;
mod quotes;
mod role_user_seed;
mod sale_document_kit_stock;
mod sale_line_pricing;
mod sale_line_pricing_http;
mod sale_quantity_rule;
mod sales_orders;
mod session;
mod staff_tabs;
mod suspect_price;
mod tenant_auth_integration;
mod tenant_database;
mod tenant_identity_units;
mod tenant_signup;
mod tenant_staging_units;
mod tenant_storage;
mod users;
