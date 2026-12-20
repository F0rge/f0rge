use actix_web::{delete, get, patch, post, put};
use chrono::NaiveDate;
use rust_decimal::Decimal;
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    extract::{Json, PageQuery, Path, Query},
    input::{Patch, ge, gt, le, max_length, min_length},
    reply::{Reply, created, no_content, ok, pdf},
    session::Staff,
};
use crate::{
    application::{quotes, sales_orders},
    domain::{
        page::Page,
        permissions::Require,
        quotes::{
            QuoteChange, QuoteDraft, QuoteLineInput, QuoteListItem, QuoteResponse, QuoteStatus,
        },
        sale_line_pricing::SalePricePreview,
        sales_orders::{ConfirmOrder, DepositPayment, SalesOrderResponse, SalesOrderTender},
    },
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(list_quotes)
        .service(create_quote)
        .service(preview_quote_prices)
        .service(get_quote)
        .service(update_quote)
        .service(replace_quote)
        .service(delete_quote)
        .service(mark_quote_sent)
        .service(cancel_quote)
        .service(accept_quote)
        .service(get_quote_pdf);
}

input! {
    pub struct QuoteLineCreate {
        pub sku_id: Uuid;
        pub qty: i32, [gt(0)];
        pub notes: Option<String> = None;
        pub unit_ex_vat: Option<Decimal> = None, [gt(0)];
        pub discount_percent: Decimal = Decimal::ZERO, [ge(0), le(100)];
    }
}

impl From<QuoteLineCreate> for QuoteLineInput {
    fn from(line: QuoteLineCreate) -> Self {
        Self {
            sku_id: line.sku_id,
            qty: line.qty,
            notes: line.notes,
            unit_ex_vat: line.unit_ex_vat,
            discount_percent: line.discount_percent,
        }
    }
}

input! {
    pub struct QuoteCreate {
        pub customer_id: Uuid;
        pub lines: Vec<QuoteLineCreate>, [min_length(1)];
        pub notes: Option<String> = None;
        pub internal_note: Option<String> = None, [max_length(2000)];
        pub valid_until: Option<NaiveDate> = None;
        pub sales_staff_id: Option<Uuid> = None;
    }
}

input! {
    pub struct QuoteUpdate {
        pub customer_id: Option<Uuid> = None;
        pub lines: Option<Vec<QuoteLineCreate>> = None, [min_length(1)];
        pub notes: Option<String> = None;
        pub internal_note: Patch<String>, [max_length(2000)];
        pub valid_until: Patch<NaiveDate>;
        pub sales_staff_id: Patch<Uuid>;
    }
}

input! {
    pub struct QuoteReplace {
        pub customer_id: Uuid;
        pub lines: Vec<QuoteLineCreate>, [min_length(1)];
        pub notes: Option<String> = None;
        pub internal_note: Option<String> = None, [max_length(2000)];
        pub valid_until: Option<NaiveDate> = None;
        pub sales_staff_id: Option<Uuid> = None;
    }
}

input! {
    pub struct QuotePreviewRequest {
        pub customer_id: Uuid;
        pub lines: Vec<QuoteLineCreate>, [min_length(1)];
        pub quote_id: Option<Uuid> = None;
    }
}

input! {
    pub struct QuoteFilter {
        pub status: Option<QuoteStatus> = None;
    }
}

type QuotePage = Page<QuoteListItem>;

#[utoipa::path(tag = "quotes", params(PageQuery, QuoteFilter), responses((status = 200, body = QuotePage)))]
#[get("/api/v1/quotes")]
async fn list_quotes(staff: Staff, page: Query<PageQuery>, filter: Query<QuoteFilter>) -> Reply {
    ok(staff
        .run(Require::STAFF, (page, filter), |tx, (page, filter)| {
            quotes::list(tx, &page.into(), filter.status)
        })
        .await?)
}

#[utoipa::path(tag = "quotes", responses((status = 201, body = QuoteResponse)))]
#[post("/api/v1/quotes")]
async fn create_quote(staff: Staff, body: Json<QuoteCreate>) -> Reply {
    created(
        staff
            .run(Require::QUOTES, body, |tx, body| {
                let user_id = tx.user_id()?;
                let id = quotes::stage_create(
                    tx,
                    QuoteDraft {
                        customer_id: body.customer_id,
                        lines: body.lines.into_iter().map(Into::into).collect(),
                        notes: body.notes,
                        internal_note: clean_note(body.internal_note),
                        valid_until: body.valid_until,
                        sales_staff_id: body.sales_staff_id,
                    },
                    user_id,
                )?;
                tx.checkpoint()?;
                quotes::get(tx, id, Some(user_id))
            })
            .await?,
    )
}

#[utoipa::path(tag = "quotes", responses((status = 200, body = SalePricePreview)))]
#[post("/api/v1/quotes/preview")]
async fn preview_quote_prices(staff: Staff, body: Json<QuotePreviewRequest>) -> Reply {
    ok(staff
        .run(Require::QUOTES, body, |tx, body| {
            let user_id = tx.user_id()?;
            let lines: Vec<_> = body.lines.into_iter().map(Into::into).collect();
            quotes::preview(tx, body.customer_id, &lines, body.quote_id, user_id)
        })
        .await?)
}

#[utoipa::path(tag = "quotes", responses((status = 200, body = QuoteResponse)))]
#[get("/api/v1/quotes/{quote_id}")]
async fn get_quote(staff: Staff, id: Path<Uuid>) -> Reply {
    ok(staff
        .run(Require::STAFF, id, |tx, id| {
            let user_id = tx.user_id()?;
            quotes::get(tx, id, Some(user_id))
        })
        .await?)
}

#[utoipa::path(tag = "quotes", responses((status = 200, body = QuoteResponse)))]
#[patch("/api/v1/quotes/{quote_id}")]
async fn update_quote(staff: Staff, id: Path<Uuid>, body: Json<QuoteUpdate>) -> Reply {
    ok(staff
        .run(Require::QUOTES, (id, body), |tx, (id, body)| {
            let user_id = tx.user_id()?;
            quotes::stage_update(
                tx,
                id,
                QuoteChange {
                    customer_id: body.customer_id,
                    lines: body
                        .lines
                        .map(|lines| lines.into_iter().map(Into::into).collect()),
                    notes: body.notes.map(Some),
                    internal_note: body.internal_note.into_option().map(clean_note),
                    valid_until: body.valid_until.into_option(),
                    sales_staff_id: body.sales_staff_id.into_option(),
                },
                user_id,
            )?;
            tx.checkpoint()?;
            quotes::get(tx, id, Some(user_id))
        })
        .await?)
}

#[utoipa::path(tag = "quotes", responses((status = 200, body = QuoteResponse)))]
#[put("/api/v1/quotes/{quote_id}")]
async fn replace_quote(staff: Staff, id: Path<Uuid>, body: Json<QuoteReplace>) -> Reply {
    ok(staff
        .run(Require::QUOTES, (id, body), |tx, (id, body)| {
            let user_id = tx.user_id()?;
            quotes::stage_update(
                tx,
                id,
                QuoteChange {
                    customer_id: Some(body.customer_id),
                    lines: Some(body.lines.into_iter().map(Into::into).collect()),
                    notes: Some(body.notes),
                    internal_note: Some(clean_note(body.internal_note)),
                    valid_until: Some(body.valid_until),
                    sales_staff_id: Some(body.sales_staff_id),
                },
                user_id,
            )?;
            tx.checkpoint()?;
            quotes::get(tx, id, Some(user_id))
        })
        .await?)
}

#[utoipa::path(tag = "quotes", responses((status = 204, description = "Successful Response")))]
#[delete("/api/v1/quotes/{quote_id}")]
async fn delete_quote(staff: Staff, id: Path<Uuid>) -> Reply {
    staff.run(Require::QUOTES, id, quotes::delete).await?;
    no_content()
}

#[utoipa::path(tag = "quotes", responses((status = 200, body = QuoteResponse)))]
#[post("/api/v1/quotes/{quote_id}/mark-sent")]
async fn mark_quote_sent(staff: Staff, id: Path<Uuid>) -> Reply {
    ok(staff
        .run(Require::QUOTES, id, |tx, id| {
            let user_id = tx.user_id()?;
            let resent = quotes::stage_mark_sent(tx, id)?;
            tx.checkpoint()?;
            quotes::read_marked_sent(tx, id, user_id, resent)
        })
        .await?)
}

#[utoipa::path(tag = "quotes", responses((status = 200, body = QuoteResponse)))]
#[post("/api/v1/quotes/{quote_id}/cancel")]
async fn cancel_quote(staff: Staff, id: Path<Uuid>) -> Reply {
    ok(staff
        .run(Require::QUOTES, id, |tx, id| {
            let user_id = tx.user_id()?;
            quotes::stage_cancel(tx, id)?;
            tx.checkpoint()?;
            quotes::get(tx, id, Some(user_id))
        })
        .await?)
}

#[utoipa::path(tag = "quotes", responses((status = 200, body = inline(BinaryPdf), content_type = "application/pdf")))]
#[get("/api/v1/quotes/{quote_id}/pdf")]
async fn get_quote_pdf(staff: Staff, id: Path<Uuid>) -> Reply {
    pdf(staff.run(Require::STAFF, id, quotes::pdf).await?)
}

fn clean_note(note: Option<String>) -> Option<String> {
    note.map(|note| note.trim().to_owned())
        .filter(|note| !note.is_empty())
}

input! {
    pub struct QuoteDeposit {
        pub amount: Decimal, [gt(0)];
        pub tender: SalesOrderTender;
    }
}

input! {
    pub struct QuoteAccept {
        pub location_id: Option<Uuid> = None;
        pub hold_stock: bool = false;
        pub deposit: Option<QuoteDeposit> = None;
    }
}

#[utoipa::path(tag = "quotes", responses((status = 200, body = SalesOrderResponse)))]
#[post("/api/v1/quotes/{quote_id}/accept")]
async fn accept_quote(staff: Staff, id: Path<Uuid>, body: Json<QuoteAccept>) -> Reply {
    ok(staff
        .run(Require::QUOTES, (id, body), |tx, (id, body)| {
            let user = tx.user_id()?;
            let order_id = sales_orders::stage_accept_quote(
                tx,
                id,
                ConfirmOrder {
                    location_id: body.location_id,
                    hold_stock: body.hold_stock,
                    deposit: body.deposit.map(|deposit| DepositPayment {
                        amount: deposit.amount,
                        tender: deposit.tender,
                    }),
                },
                user,
            )?;
            tx.checkpoint()?;
            sales_orders::get(tx, order_id, Some(user))
        })
        .await?)
}

/// PDF bytes on the wire, represented as a binary string in OpenAPI.
pub(super) struct BinaryPdf;

impl utoipa::PartialSchema for BinaryPdf {
    fn schema() -> utoipa::openapi::RefOr<utoipa::openapi::schema::Schema> {
        use utoipa::openapi::schema::{KnownFormat, Object, SchemaFormat, Type};

        Object::builder()
            .schema_type(Type::String)
            .format(Some(SchemaFormat::KnownFormat(KnownFormat::Binary)))
            .into()
    }
}

impl utoipa::ToSchema for BinaryPdf {}
