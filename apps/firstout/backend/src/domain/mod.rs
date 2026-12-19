//! Business rules and core types. Pure: no database, HTTP, environment or clock reads.

// One line per module, sorted.
pub mod accounts;
pub mod clerk_profile;
pub mod customers;
pub mod email;
pub mod error;
pub mod identity;
pub mod locations;
pub mod operator_commands;
pub mod page;
pub mod permissions;
pub mod portal;
pub mod quantity;
pub mod release;
pub mod roles;
pub mod text_enum;
pub mod time;
pub mod users;
