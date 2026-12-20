//! Purchase-order, document and receipt routes.

use actix_web::{HttpResponse, get, http::header::CONTENT_DISPOSITION, patch, post};
use rust_decimal::Decimal;
use utoipa::ToSchema;
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    extract::{Form, FormFields, Json, PageQuery, Path, Query, Uploads},
    input::{FromInput, Patch, SpelledDecimal, ge, gt, max_length, min_length},
    reply::{Reply, created, ok},
    session::Staff,
    skus::TidyText,
    stored_files::BinaryDownload,
};
use crate::{
    application::purchase_orders,
    domain::{
        page::Page,
        permissions::Require,
        purchase_orders::{
            LandingBillKind, LandingUpload, LineWrite, NewPurchaseOrder, PurchaseOrderListItem,
            PurchaseOrderResponse, PurchaseOrderStatus,
        },
        sku_changes::NewSku,
    },
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(list_purchase_orders)
        .service(create_purchase_order)
        .service(update_pending_purchase_order)
        .service(create_sku_for_purchase_order_line)
        .service(get_purchase_order_pdf)
        .service(get_packing_sheet)
        .service(approve_purchase_order)
        .service(reject_purchase_order)
        .service(mark_on_water)
        .service(land_purchase_order)
        .service(get_purchase_order)
        .service(receive_purchase_order);
}

input! {
    #[derive(Debug)]
    pub struct PurchaseOrderQuery {
        pub status: Option<PurchaseOrderStatus> = None;
        pub needs_skus: bool = false;
    }
}

input! {
    #[derive(Debug)]
    pub struct PoLineCreate {
        pub sku_id: Option<Uuid> = None;
        pub supplier_code: Option<String> = None, [max_length(128)];
        pub description: Option<String> = None, [max_length(512)];
        pub notes: Option<String> = None;
        pub qty: i64, [ge(1)];
        pub factory_unit_amount: SpelledDecimal, [gt(0)];
    }
}

input! {
    #[derive(Debug)]
    pub struct PoLineWrite {
        pub id: Option<Uuid> = None;
        pub sku_id: Option<Uuid> = None;
        pub supplier_code: Option<String> = None, [max_length(128)];
        pub description: Option<String> = None, [max_length(512)];
        pub notes: Option<String> = None;
        pub qty: i64, [ge(1)];
        pub factory_unit_amount: SpelledDecimal, [gt(0)];
    }
}

impl From<PoLineCreate> for LineWrite {
    fn from(line: PoLineCreate) -> Self {
        Self {
            id: None,
            sku_id: line.sku_id,
            supplier_code: line.supplier_code,
            description: line.description,
            notes: line.notes,
            qty: line.qty,
            factory_unit_amount: line.factory_unit_amount.value,
            factory_amount_spelling: Some(line.factory_unit_amount.text),
        }
    }
}

impl From<PoLineWrite> for LineWrite {
    fn from(line: PoLineWrite) -> Self {
        Self {
            id: line.id,
            sku_id: line.sku_id,
            supplier_code: line.supplier_code,
            description: line.description,
            notes: line.notes,
            qty: line.qty,
            factory_unit_amount: line.factory_unit_amount.value,
            factory_amount_spelling: Some(line.factory_unit_amount.text),
        }
    }
}

input! {
    #[derive(Debug)]
    pub struct PurchaseOrderCreate {
        pub supplier_id: Uuid;
        pub proforma_id: Option<Uuid> = None;
        pub supplier_ref: Option<String> = None, [max_length(128)];
        pub notes: Option<String> = None;
        pub submit_for_approval: bool = false;
        pub lines: Vec<PoLineCreate>, [min_length(1)];
    }
}

impl From<PurchaseOrderCreate> for NewPurchaseOrder {
    fn from(body: PurchaseOrderCreate) -> Self {
        Self {
            supplier_id: body.supplier_id,
            proforma_id: body.proforma_id,
            supplier_ref: body.supplier_ref,
            notes: body.notes,
            submit_for_approval: body.submit_for_approval,
            lines: body.lines.into_iter().map(LineWrite::from).collect(),
        }
    }
}

input! {
    #[derive(Debug)]
    pub struct PurchaseOrderLinesUpdate {
        pub supplier_ref: Patch<String>, [max_length(128)];
        pub notes: Patch<String>;
        pub lines: Vec<PoLineWrite>, [min_length(1)];
    }
}

input! {
    #[derive(Debug)]
    pub struct PoLineSkuCreate {
        pub our_ref: String, [min_length(1), max_length(64)];
        pub our_barcode: String, [min_length(1), max_length(64)];
        pub name: String, [min_length(1)];
        pub design: String, [min_length(1)];
        pub fabric: Patch<String>, [min_length(1), max_length(255)];
        pub category: Patch<String>, [max_length(64)];
        pub category_id: Patch<Uuid>;
        pub subcategory_id: Patch<Uuid>;
        pub colour_name: Patch<TidyText>, [max_length(64)];
        pub main_material_id: Patch<Uuid>;
        pub other_material_ids: Vec<Uuid> = Vec::new() => factory, [max_length(20)];
    }
}

impl From<PoLineSkuCreate> for NewSku {
    fn from(body: PoLineSkuCreate) -> Self {
        let mut new = Self::new(body.our_ref, body.name, body.design);
        new.our_barcode = Some(body.our_barcode);
        new.catalogue.fabric = body.fabric.into_option();
        new.catalogue.category = body.category.into_option();
        new.catalogue.category_id = body.category_id.into_option();
        new.catalogue.subcategory_id = body.subcategory_id.into_option();
        new.catalogue.colour_name = body.colour_name.cleaned();
        new.catalogue.main_material_id = body.main_material_id.into_option();
        new.catalogue.other_material_ids = Some(body.other_material_ids);
        new
    }
}

input! {
    #[derive(Debug)]
    pub struct ReceiveRequest {
        pub purchase_order_id: Uuid;
        pub location_id: Uuid;
        pub bin_id: Option<Uuid> = None;
    }
}

input! {
    #[derive(Debug)]
    pub struct LandingForm {
        pub fx_to_zar: SpelledDecimal;
        pub factory_invoice_number: String;
        pub factory_amount: SpelledDecimal;
        pub factory_currency: Option<String> = None;
        pub freight_invoice_number: String;
        pub freight_amount: SpelledDecimal;
        pub freight_currency: String;
        pub clearance_invoice_number: String;
        pub clearance_amount: SpelledDecimal;
        pub clearance_currency: String;
    }
}

impl FormFields for LandingForm {
    const REQUIRED_FILES: &'static [&'static str] =
        &["factory_file", "freight_file", "clearance_file"];
    const ISSUE_ORDER: &'static [&'static str] = &[
        "fx_to_zar",
        "factory_invoice_number",
        "factory_amount",
        "factory_currency",
        "factory_file",
        "freight_invoice_number",
        "freight_amount",
        "freight_currency",
        "freight_file",
        "clearance_invoice_number",
        "clearance_amount",
        "clearance_currency",
        "clearance_file",
    ];
}

fn landing_amount(amount: &SpelledDecimal) -> crate::domain::landed_cost::LandingAmount {
    crate::domain::landed_cost::LandingAmount {
        stored: amount.value,
        exponent: amount.exponent,
    }
}

impl LandingForm {
    fn bills(self, mut uploads: Uploads) -> (SpelledDecimal, [LandingUpload; 3]) {
        let mut bill =
            |kind, invoice_number, amount: SpelledDecimal, currency, field| LandingUpload {
                kind,
                invoice_number,
                amount: landing_amount(&amount),
                currency,
                pdf: uploads.take(field).map_or_else(Vec::new, |file| file.data),
            };
        (
            self.fx_to_zar,
            [
                bill(
                    LandingBillKind::Factory,
                    self.factory_invoice_number,
                    self.factory_amount,
                    self.factory_currency,
                    "factory_file",
                ),
                bill(
                    LandingBillKind::Freight,
                    self.freight_invoice_number,
                    self.freight_amount,
                    Some(self.freight_currency),
                    "freight_file",
                ),
                bill(
                    LandingBillKind::Clearance,
                    self.clearance_invoice_number,
                    self.clearance_amount,
                    Some(self.clearance_currency),
                    "clearance_file",
                ),
            ],
        )
    }
}

#[derive(ToSchema)]
#[allow(dead_code)] // Read by the OpenAPI document.
#[schema(as = Body_land_purchase_order_api_v1_purchase_orders__po_id__land_post)]
struct LandingUploadBody {
    #[schema(schema_with = Decimal::schema_ref)]
    fx_to_zar: Decimal,
    factory_invoice_number: String,
    #[schema(schema_with = Decimal::schema_ref)]
    factory_amount: Decimal,
    factory_currency: Option<String>,
    #[schema(value_type = String, format = Binary)]
    factory_file: Vec<u8>,
    freight_invoice_number: String,
    #[schema(schema_with = Decimal::schema_ref)]
    freight_amount: Decimal,
    freight_currency: String,
    #[schema(value_type = String, format = Binary)]
    freight_file: Vec<u8>,
    clearance_invoice_number: String,
    #[schema(schema_with = Decimal::schema_ref)]
    clearance_amount: Decimal,
    clearance_currency: String,
    #[schema(value_type = String, format = Binary)]
    clearance_file: Vec<u8>,
}

type PurchaseOrderPage = Page<PurchaseOrderListItem>;

#[utoipa::path(tag = "purchase-orders", params(PurchaseOrderQuery, PageQuery), responses((status = 200, body = PurchaseOrderPage)))]
#[get("/api/v1/purchase-orders")]
async fn list_purchase_orders(
    staff: Staff,
    page: Query<PageQuery>,
    query: Query<PurchaseOrderQuery>,
) -> Reply {
    ok(staff
        .run(Require::STAFF, (page, query), |tx, (page, query)| {
            purchase_orders::list(tx, &page.into(), query.status, query.needs_skus)
        })
        .await?)
}

#[utoipa::path(tag = "purchase-orders", responses((status = 201, body = PurchaseOrderResponse)))]
#[post("/api/v1/purchase-orders")]
async fn create_purchase_order(staff: Staff, body: Json<PurchaseOrderCreate>) -> Reply {
    created(
        staff
            .run(Require::CATALOGUE_MUTATE, body, |tx, body| {
                purchase_orders::create(tx, body.into())
            })
            .await?,
    )
}

#[utoipa::path(tag = "purchase-orders", responses((status = 200, body = PurchaseOrderResponse)))]
#[patch("/api/v1/purchase-orders/{po_id}")]
async fn update_pending_purchase_order(
    staff: Staff,
    po_id: Path<Uuid>,
    body: Json<PurchaseOrderLinesUpdate>,
) -> Reply {
    ok(staff
        .run(Require::PO_LINE_EDIT, (po_id, body), |tx, (id, body)| {
            purchase_orders::update_pending(
                tx,
                id,
                body.supplier_ref.into_option(),
                body.notes.into_option(),
                body.lines.into_iter().map(LineWrite::from).collect(),
            )
        })
        .await?)
}

#[utoipa::path(tag = "purchase-orders", responses((status = 200, body = PurchaseOrderResponse)))]
#[post("/api/v1/purchase-orders/{po_id}/lines/{line_id}/sku")]
async fn create_sku_for_purchase_order_line(
    staff: Staff,
    ids: Path<(Uuid, Uuid)>,
    body: Json<PoLineSkuCreate>,
) -> Reply {
    ok(staff
        .run(
            Require::PO_LINE_EDIT,
            (ids, body),
            |tx, ((id, line_id), body)| {
                purchase_orders::create_line_sku(tx, id, line_id, body.into())
            },
        )
        .await?)
}

#[utoipa::path(tag = "purchase-orders", responses((status = 200, body = PurchaseOrderResponse)))]
#[get("/api/v1/purchase-orders/{po_id}")]
async fn get_purchase_order(staff: Staff, po_id: Path<Uuid>) -> Reply {
    ok(staff
        .run(Require::STAFF, po_id, purchase_orders::get)
        .await?)
}

#[utoipa::path(tag = "purchase-orders", responses((status = 200, body = inline(BinaryDownload),
    content_type = "application/pdf", headers(("Content-Disposition" = String)))))]
#[get("/api/v1/purchase-orders/{po_id}/pdf")]
async fn get_purchase_order_pdf(staff: Staff, po_id: Path<Uuid>) -> Reply {
    let (filename, bytes) = staff
        .run(Require::STAFF, po_id, purchase_orders::supplier_pdf)
        .await?;
    Ok(HttpResponse::Ok()
        .content_type("application/pdf")
        .insert_header((
            CONTENT_DISPOSITION,
            format!("attachment; filename=\"{filename}\""),
        ))
        .body(bytes))
}

#[utoipa::path(tag = "purchase-orders", responses((status = 200, body = inline(BinaryDownload),
    content_type = "application/pdf")))]
#[get("/api/v1/purchase-orders/{po_id}/packing-sheet")]
async fn get_packing_sheet(staff: Staff, po_id: Path<Uuid>) -> Reply {
    let bytes = staff
        .run(Require::STAFF, po_id, purchase_orders::packing_pdf)
        .await?;
    Ok(HttpResponse::Ok()
        .content_type("application/pdf")
        .body(bytes))
}

#[utoipa::path(tag = "purchase-orders", responses((status = 200, body = PurchaseOrderResponse)))]
#[post("/api/v1/purchase-orders/{po_id}/approve")]
async fn approve_purchase_order(staff: Staff, po_id: Path<Uuid>) -> Reply {
    ok(staff
        .run(Require::OWNER, po_id, purchase_orders::approve)
        .await?)
}

#[utoipa::path(tag = "purchase-orders", responses((status = 200, body = PurchaseOrderResponse)))]
#[post("/api/v1/purchase-orders/{po_id}/reject")]
async fn reject_purchase_order(staff: Staff, po_id: Path<Uuid>) -> Reply {
    ok(staff
        .run(Require::OWNER, po_id, purchase_orders::reject)
        .await?)
}

#[utoipa::path(tag = "purchase-orders", responses((status = 200, body = PurchaseOrderResponse)))]
#[post("/api/v1/purchase-orders/{po_id}/on-water")]
async fn mark_on_water(staff: Staff, po_id: Path<Uuid>) -> Reply {
    ok(staff
        .run(
            Require::CATALOGUE_MUTATE,
            po_id,
            purchase_orders::mark_on_water,
        )
        .await?)
}

#[utoipa::path(tag = "purchase-orders", request_body(content = LandingUploadBody, content_type = "multipart/form-data"), responses((status = 200, body = PurchaseOrderResponse)))]
#[post("/api/v1/purchase-orders/{po_id}/land")]
async fn land_purchase_order(staff: Staff, po_id: Path<Uuid>, form: Form<LandingForm>) -> Reply {
    ok(staff
        .run(
            Require::CATALOGUE_MUTATE,
            (po_id, form),
            |tx, (id, (form, uploads))| {
                let (fx, bills) = form.bills(uploads);
                purchase_orders::land(tx, id, landing_amount(&fx), fx.text, &bills)
            },
        )
        .await?)
}

#[utoipa::path(tag = "receive", responses((status = 200, body = PurchaseOrderResponse)))]
#[post("/api/v1/receive")]
async fn receive_purchase_order(staff: Staff, body: Json<ReceiveRequest>) -> Reply {
    ok(staff
        .run(Require::RECEIVE, body, |tx, data| {
            purchase_orders::receive(tx, data.purchase_order_id, data.location_id, data.bin_id)
        })
        .await?)
}
