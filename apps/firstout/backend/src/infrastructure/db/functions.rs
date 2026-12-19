//! PostgreSQL functions Diesel does not know.

use diesel::sql_types::{BigInt, Text};

diesel::define_sql_function! { fn lower(value: Text) -> Text; }
diesel::define_sql_function! { fn hashtextextended(value: Text, seed: BigInt) -> BigInt; }
diesel::define_sql_function! {
    /// Held until the transaction ends. Select it for its effect: the value is empty.
    fn pg_advisory_xact_lock(key: BigInt) -> diesel::sql_types::Nullable<Text>;
}
