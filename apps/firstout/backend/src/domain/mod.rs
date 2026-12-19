//! Business rules and core types. Pure: no database, HTTP, environment or clock reads.

// One line per module, sorted.
pub mod accounts;
pub mod archive_documents;
pub mod canonical_json;
pub mod clerk_profile;
pub mod cost_audit;
pub mod csv;
pub mod customers;
pub mod email;
pub mod error;
pub mod identity;
pub mod items_label;
pub mod landed_cost;
pub mod location_bins;
pub mod location_stock;
pub mod locations;
pub mod money;
pub mod numbering;
pub mod page;
pub mod party_archive;
pub mod payment_terms;
pub mod permissions;
pub mod portal;
pub mod quantity;
pub mod roles;
pub mod seller;
pub mod settlement;
pub mod shop_categories;
pub mod skus;
pub mod stock_movements;
pub mod stored_files;
pub mod team_settings;
pub mod text_enum;
pub mod time;
pub mod users;
pub mod vat;
