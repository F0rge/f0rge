use chrono::NaiveDate;
use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::text_enum;

use super::time::Timestamp;

text_enum! {
    pub enum DeliverySourceType {
        Invoice = "invoice",
        Layby = "layby",
        SalesOrder = "sales_order",
    }
}

text_enum! {
    pub enum DeliveryStatus {
        Draft = "draft",
        Packed = "packed",
        Loaded = "loaded",
        Delivered = "delivered",
        Cancelled = "cancelled",
    }
}

#[derive(Clone, Copy)]
pub enum DeliverySource {
    Invoice(Uuid),
    Layby(Uuid),
    SalesOrder(Uuid),
}

impl DeliverySource {
    pub fn fields(self) -> (DeliverySourceType, Option<Uuid>, Option<Uuid>, Option<Uuid>) {
        match self {
            Self::Invoice(id) => (DeliverySourceType::Invoice, Some(id), None, None),
            Self::Layby(id) => (DeliverySourceType::Layby, None, Some(id), None),
            Self::SalesOrder(id) => (DeliverySourceType::SalesOrder, None, None, Some(id)),
        }
    }
}

pub struct DeliveryDraft {
    pub source: DeliverySource,
    pub location_id: Uuid,
    pub notes: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DeliveryLineResponse {
    pub id: Uuid,
    pub sku_id: Option<Uuid>,
    pub description: String,
    pub qty: i32,
}

pub struct NewDeliveryLine {
    pub sku_id: Option<Uuid>,
    pub description: String,
    pub qty: i32,
}

macro_rules! delivery_projection {
    ($name:ident, $extra:ident: $type:ty) => {
        #[derive(Debug, Serialize, ToSchema)]
        pub struct $name {
            pub id: Uuid,
            pub delivery_number: String,
            pub source_type: DeliverySourceType,
            pub invoice_id: Option<Uuid>,
            pub invoice_number: Option<String>,
            pub layby_id: Option<Uuid>,
            pub layby_number: Option<String>,
            pub sales_order_id: Option<Uuid>,
            pub so_number: Option<String>,
            pub customer_name: String,
            pub location_id: Uuid,
            pub location_name: String,
            pub status: DeliveryStatus,
            pub delivery_date: Option<NaiveDate>,
            pub carton_count: Option<i32>,
            pub loaded_at: Option<Timestamp>,
            pub tracking_number: Option<String>,
            pub carrier: Option<String>,
            pub notes: Option<String>,
            pub created_at: Timestamp,
            pub updated_at: Timestamp,
            pub $extra: $type,
        }
    };
}

delivery_projection!(DeliveryListItem, line_count: i64);
delivery_projection!(DeliveryResponse, lines: Vec<DeliveryLineResponse>);

pub struct DeliveryFilter {
    pub status: Option<DeliveryStatus>,
    pub line_sku_id: Option<Uuid>,
    pub line_description: Option<String>,
}
