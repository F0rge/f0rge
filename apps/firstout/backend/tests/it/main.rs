//! Every integration test, in one binary. `tests/test_foo.py` becomes `tests/it/foo.rs`.

mod support;

// One line per module, sorted.
mod architecture;
mod archive_history_safety;
mod auth;
mod bill_accounts_vat;
mod bill_corrections;
mod bill_purchase_order_link;
mod bills_lifecycle;
mod boot_fixtures;
mod clerk_api;
mod clerk_only_auth;
mod contract;
mod customer_search;
mod customers_crm;
mod directory_scope;
mod foundation;
mod health;
mod invoice_archive;
mod invoice_credit_settlement;
mod invoice_notes;
mod ledger;
mod locations;
mod mcp_actor;
mod migration_002;
mod party_archive;
mod password_reset;
mod permissions;
mod price_lists;
mod repeating_invoices;
mod role_user_seed;
mod sales_staff_commission;
mod session;
mod staff_tabs;
mod suppliers;
mod tenant_auth_integration;
mod tenant_database;
mod tenant_identity_units;
mod tenant_signup;
mod tenant_staging_units;
mod tenant_storage;
mod users;
