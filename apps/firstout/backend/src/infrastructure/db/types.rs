//! Diesel conversions for domain types, so row structs can hold them directly.

use std::io::Write;

use chrono::{DateTime, NaiveDateTime, Utc};
use diesel::{
    deserialize::{self, FromSql},
    pg::{Pg, PgValue},
    serialize::{self, IsNull, Output, ToSql},
    sql_types::{Numeric, Text, Timestamptz},
};
use rust_decimal::Decimal;

use crate::domain::{
    quantity::Quantity,
    text_enum::TextEnum,
    time::{Timestamp, UtcTimestamp},
};

/// Let a domain type be read from and written to a column of `$sql` type.
macro_rules! column_type {
    ($rust:ty, $sql:ty) => {
        const _: () = {
            #[derive(diesel::expression::AsExpression, diesel::deserialize::FromSqlRow)]
            #[diesel(foreign_derive)]
            #[diesel(sql_type = $sql)]
            #[allow(dead_code)] // Diesel reads the field's type only.
            struct Proxy($rust);
        };
    };
}

/// Store `text_enum!` types in text columns.
macro_rules! text_columns {
    ($($name:ty),+ $(,)?) => {$(
        column_type!($name, Text);

        impl FromSql<Text, Pg> for $name {
            fn from_sql(value: PgValue<'_>) -> deserialize::Result<Self> {
                let text = <String as FromSql<Text, Pg>>::from_sql(value)?;
                <$name as TextEnum>::parse(&text)
                    .ok_or_else(|| format!("unknown {} {text:?}", <$name>::NAME).into())
            }
        }

        impl ToSql<Text, Pg> for $name {
            fn to_sql<'b>(&'b self, out: &mut Output<'b, '_, Pg>) -> serialize::Result {
                out.write_all(self.as_str().as_bytes())?;
                Ok(IsNull::No)
            }
        }
    )+};
}

// One line per enum, sorted. Add yours here.
text_columns! {
    crate::domain::accounts::AccountType,
    crate::domain::accounts::TaxTreatment,
    crate::domain::bills::BillApproval,
    crate::domain::books_events::BooksDocumentType,
    crate::domain::books_events::BooksEventAction,
    crate::domain::books_periods::BooksPeriodEventAction,
    crate::domain::books_periods::BooksPeriodStatus,
    crate::domain::catalogue_lists::MaterialFamily,
    crate::domain::cost_audit::UnitCostAuditSource,
    crate::domain::customers::CustomerType,
    crate::domain::customers::PriceClassification,
    crate::domain::deliveries::DeliverySourceType,
    crate::domain::deliveries::DeliveryStatus,
    crate::domain::journals::JournalDocumentType,
    crate::domain::journals::JournalStatus,
    crate::domain::laybys::LaybyStatus,
    crate::domain::locations::LocationType,
    crate::domain::numbering::DocumentType,
    crate::domain::payments::PaymentDirection,
    crate::domain::payments::PaymentTender,
    crate::domain::picks::PickSourceType,
    crate::domain::picks::PickStatus,
    crate::domain::purchase_orders::LandingBillKind,
    crate::domain::purchase_orders::PurchaseOrderStatus,
    crate::domain::quotes::QuoteStatus,
    crate::domain::sales_orders::SalesOrderStatus,
    crate::domain::settlement::SettlementStatus,
    crate::domain::sku_overview::ArrivingStatus,
    crate::domain::stock_adjustments::StockAdjustmentReason,
    crate::domain::stock_adjustments::StockAdjustmentStatus,
    crate::domain::stock_reservations::HolderKind,
    crate::domain::stocktakes::StocktakeStatus,
    crate::domain::storefront_fulfillment::FulfillmentType,
    crate::domain::storefront_fulfillment::FulfillmentStatus,
    crate::domain::tax_invoices::InvoiceSource,
    crate::domain::tenant_signup::InvitationStatus,
    crate::domain::transfers::TransferStatus,
}

column_type!(Timestamp, diesel::sql_types::Timestamp);
column_type!(UtcTimestamp, Timestamptz);
column_type!(Quantity, Numeric);

impl FromSql<diesel::sql_types::Timestamp, Pg> for Timestamp {
    fn from_sql(value: PgValue<'_>) -> deserialize::Result<Self> {
        <NaiveDateTime as FromSql<diesel::sql_types::Timestamp, Pg>>::from_sql(value).map(Self::new)
    }
}

impl ToSql<diesel::sql_types::Timestamp, Pg> for Timestamp {
    fn to_sql<'b>(&'b self, out: &mut Output<'b, '_, Pg>) -> serialize::Result {
        <NaiveDateTime as ToSql<diesel::sql_types::Timestamp, Pg>>::to_sql(self, out)
    }
}

impl FromSql<Timestamptz, Pg> for UtcTimestamp {
    fn from_sql(value: PgValue<'_>) -> deserialize::Result<Self> {
        <DateTime<Utc> as FromSql<Timestamptz, Pg>>::from_sql(value).map(Self)
    }
}

impl ToSql<Timestamptz, Pg> for UtcTimestamp {
    fn to_sql<'b>(&'b self, out: &mut Output<'b, '_, Pg>) -> serialize::Result {
        <DateTime<Utc> as ToSql<Timestamptz, Pg>>::to_sql(&self.0, out)
    }
}

impl FromSql<Numeric, Pg> for Quantity {
    fn from_sql(value: PgValue<'_>) -> deserialize::Result<Self> {
        <Decimal as FromSql<Numeric, Pg>>::from_sql(value).map(Self)
    }
}

impl ToSql<Numeric, Pg> for Quantity {
    fn to_sql<'b>(&'b self, out: &mut Output<'b, '_, Pg>) -> serialize::Result {
        <Decimal as ToSql<Numeric, Pg>>::to_sql(&self.0, out)
    }
}
