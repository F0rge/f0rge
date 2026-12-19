/// A row struct with the same fields as its domain type, and the conversion. For tables whose
/// columns are the domain type's fields one to one.
macro_rules! row {
    (
        struct $row:ident in $table:ident for $domain:ident {
            $($(#[$meta:meta])* $field:ident: $type:ty),+ $(,)?
        }
    ) => {
        #[derive(diesel::Queryable, diesel::Selectable)]
        #[diesel(table_name = $table)]
        #[diesel(check_for_backend(diesel::pg::Pg))]
        pub(super) struct $row {
            $($(#[$meta])* $field: $type),+
        }

        impl From<$row> for $domain {
            fn from(row: $row) -> Self {
                Self { $($field: row.$field),+ }
            }
        }
    };
}

pub(super) use row;
