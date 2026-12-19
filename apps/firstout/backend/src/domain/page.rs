//! Paged lists.

use std::borrow::Cow;

use serde::Serialize;
use utoipa::{ToSchema, openapi};

/// Which page, and the search text without surrounding blanks (`None` when empty).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageParams {
    pub limit: i64,
    pub offset: i64,
    pub q: Option<String>,
}

/// One page of a list, Python's `Page[T]`.
#[derive(Debug, Serialize)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub total: i64,
}

impl<T> Page<T> {
    pub fn map<U>(self, to_item: impl Fn(T) -> U) -> Page<U> {
        Page {
            items: self.items.into_iter().map(to_item).collect(),
            total: self.total,
        }
    }
}

impl<T: ToSchema> utoipa::PartialSchema for Page<T> {
    fn schema() -> openapi::RefOr<openapi::Schema> {
        let item = openapi::Ref::from_schema_name(T::name());
        openapi::ObjectBuilder::new()
            .property("items", openapi::ArrayBuilder::new().items(item))
            .required("items")
            .property(
                "total",
                openapi::ObjectBuilder::new().schema_type(openapi::schema::Type::Integer),
            )
            .required("total")
            .into()
    }
}

/// Pydantic names it `Page_InvoiceListItem_`.
impl<T: ToSchema> ToSchema for Page<T> {
    fn name() -> Cow<'static, str> {
        format!("Page_{}_", T::name()).into()
    }

    fn schemas(schemas: &mut Vec<(String, openapi::RefOr<openapi::Schema>)>) {
        schemas.push((T::name().into_owned(), T::schema()));
        T::schemas(schemas);
    }
}
