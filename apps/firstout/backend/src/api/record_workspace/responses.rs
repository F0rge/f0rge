//! OpenAPI models for the serialized workspace projections.

use std::collections::BTreeMap;

use rust_decimal::Decimal;
use utoipa::{
    PartialSchema, ToSchema,
    openapi::{Ref, RefOr, Schema, schema::AnyOfBuilder},
};
use uuid::Uuid;

use super::super::{
    customers::CustomerCrmResponse, locations::LocationResponse, price_lists::PriceListResponse,
    roles::RoleResponse, suppliers::SupplierResponse, users::UserResponse,
};
use crate::domain::{
    accounts::AccountResponse,
    audit::AuditEventItem,
    bills::BillListItem,
    credit_notes::CreditNoteResponse,
    deliveries::DeliveryListItem,
    journals::JournalListItem,
    laybys::LaybyListItem,
    payments::PaymentResponse,
    picks::PickResponse,
    proformas::ProformaResponse,
    purchase_orders::PurchaseOrderListItem,
    quotes::QuoteListItem,
    record_workspace::WorkspaceCounts,
    records::{PurchaseHistoryRow, SalesHistoryRow, StockByBinRow, SupplierPriceRow},
    repeating_invoices::RepeatingInvoiceResponse,
    sales_orders::SalesOrderListItem,
    skus::SkuResponse,
    stock_returns::StockReturnListItem,
    tax_invoices::InvoiceListItem,
    transfers::TransferResponse,
};

#[derive(ToSchema)]
pub struct WorkspaceStockLocation {
    pub location_id: Uuid,
    pub location_name: String,
    pub on_hand: String,
}

#[derive(ToSchema)]
pub struct WorkspaceCatalogueRow {
    pub id: Uuid,
    pub name: String,
    pub our_ref: String,
    pub category: Option<String>,
    pub subcategory: Option<String>,
    pub preferred_supplier_name: Option<String>,
    pub is_kit: bool,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub retail_inc_vat: Option<Decimal>,
    pub on_hand: String,
    pub photo_version: Option<String>,
}

#[derive(ToSchema)]
pub struct WorkspaceSkuRow {
    #[serde(flatten)]
    #[schema(inline)]
    pub sku: SkuResponse,
    pub on_hand: String,
    pub held: String,
    pub on_order: String,
    pub available: String,
    pub below_reorder_min: bool,
    pub stock_locations: Vec<WorkspaceStockLocation>,
}

#[derive(ToSchema)]
pub struct WorkspacePriceListRow {
    #[serde(flatten)]
    #[schema(inline)]
    pub price_list: PriceListResponse,
    pub item_count: usize,
}

#[derive(ToSchema)]
pub struct WorkspaceTransferRow {
    #[serde(flatten)]
    #[schema(inline)]
    pub transfer: TransferResponse,
    pub line_count: usize,
    pub total_qty: String,
    pub is_closed: bool,
}

#[derive(ToSchema)]
pub struct WorkspacePickRow {
    #[serde(flatten)]
    #[schema(inline)]
    pub pick: PickResponse,
    pub is_closed: bool,
    pub item_label: String,
}

#[derive(ToSchema)]
pub struct WorkspaceDeliveryRow {
    #[serde(flatten)]
    #[schema(inline)]
    pub delivery: DeliveryListItem,
    pub is_closed: bool,
    pub source_number: Option<String>,
}

#[derive(ToSchema)]
pub struct WorkspaceInboundOrderRow {
    #[serde(flatten)]
    #[schema(inline)]
    pub order: PurchaseOrderListItem,
    pub is_received: bool,
}

macro_rules! row_union {
    ($($model:ty),+ $(,)?) => {
        pub struct WorkspaceRow;
        impl PartialSchema for WorkspaceRow {
            fn schema() -> RefOr<Schema> {
                AnyOfBuilder::new()$(.item(Ref::from_schema_name(<$model>::name())))+.into()
            }
        }
        impl ToSchema for WorkspaceRow {
            fn schemas(schemas: &mut Vec<(String, RefOr<Schema>)>) {
                $(
                    schemas.push((<$model>::name().into_owned(), workspace_row_schema::<$model>()));
                    <$model>::schemas(schemas);
                )+
            }
        }
    };
}

fn workspace_row_schema<T: ToSchema>() -> RefOr<Schema> {
    let schema = T::schema();
    if !T::name().starts_with("Workspace") {
        return schema;
    }
    let RefOr::T(Schema::AllOf(combined)) = &schema else {
        return schema;
    };
    let [
        RefOr::T(Schema::Object(base)),
        RefOr::T(Schema::Object(extra)),
    ] = combined.items.as_slice()
    else {
        return schema;
    };
    // These are flat rows in the Python contract. Keep the existing endpoint DTO
    // properties and append the workspace-only ones.
    let mut row = base.clone();
    row.properties.extend(extra.properties.clone());
    row.required = row.properties.keys().cloned().collect();
    row.into()
}

row_union!(
    WorkspaceSkuRow,
    WorkspaceCatalogueRow,
    CustomerCrmResponse,
    SupplierResponse,
    WorkspacePriceListRow,
    LocationResponse,
    UserResponse,
    RoleResponse,
    AccountResponse,
    RepeatingInvoiceResponse,
    ProformaResponse,
    QuoteListItem,
    PaymentResponse,
    BillListItem,
    InvoiceListItem,
    WorkspaceTransferRow,
    WorkspacePickRow,
    WorkspaceDeliveryRow,
    WorkspaceInboundOrderRow,
    SalesOrderListItem,
    LaybyListItem,
    StockReturnListItem,
    CreditNoteResponse,
    JournalListItem,
    AuditEventItem,
    StockByBinRow,
    SalesHistoryRow,
    PurchaseHistoryRow,
    SupplierPriceRow,
);

#[derive(ToSchema)]
pub struct WorkspaceQueryResponse {
    #[schema(inline)]
    pub items: Vec<WorkspaceRow>,
    pub total: usize,
    pub counts: WorkspaceCounts,
    pub revisions: BTreeMap<String, String>,
    pub selection_token: Option<String>,
    pub selection_ids: Vec<Uuid>,
    pub selection_count: usize,
    pub bulk_available: bool,
}
