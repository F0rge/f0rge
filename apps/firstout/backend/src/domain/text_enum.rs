//! String enums: one declaration gives the value list, parsing, JSON and the OpenAPI schema.

/// Implemented by `text_enum!` only.
pub trait TextEnum: Copy + PartialEq + Sized + 'static {
    const ALL: &'static [Self];
    const NAME: &'static str;
    /// Python's `Literal[...]`, not an `Enum` class: a 422 and the OpenAPI document differ.
    const IS_LITERAL: bool;

    fn as_str(self) -> &'static str;

    fn parse(value: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|item| item.as_str() == value)
    }
}

/// Declare an enum whose stored and JSON form is text.
///
/// ```ignore
/// text_enum! {
///     pub enum LocationType { Warehouse = "warehouse", Showroom = "showroom" }
/// }
/// ```
///
/// Write `pub enum Lifecycle: Literal { .. }` when the Python has `Literal[...]` there and not
/// an `Enum` class.
#[macro_export]
macro_rules! text_enum {
    (@is_literal) => { false };
    (@is_literal Literal) => { true };
    ($(#[$meta:meta])* $vis:vis enum $name:ident $(: $literal:ident)? {
        $($(#[$item_meta:meta])* $variant:ident = $text:literal),+ $(,)?
    }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        $vis enum $name { $($(#[$item_meta])* $variant),+ }

        impl $crate::domain::text_enum::TextEnum for $name {
            const ALL: &'static [Self] = &[$(Self::$variant),+];
            const NAME: &'static str = stringify!($name);
            const IS_LITERAL: bool = $crate::text_enum!(@is_literal $($literal)?);

            fn as_str(self) -> &'static str {
                match self { $(Self::$variant => $text),+ }
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str($crate::domain::text_enum::TextEnum::as_str(*self))
            }
        }

        impl serde::Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str($crate::domain::text_enum::TextEnum::as_str(*self))
            }
        }

        impl utoipa::PartialSchema for $name {
            fn schema() -> utoipa::openapi::RefOr<utoipa::openapi::schema::Schema> {
                utoipa::openapi::ObjectBuilder::new()
                    .schema_type(utoipa::openapi::schema::Type::String)
                    .enum_values(Some([$($text),+]))
                    .into()
            }
        }

        impl utoipa::ToSchema for $name {}
    };
}
