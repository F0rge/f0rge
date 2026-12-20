//! Tax invoices.

use actix_web::{get, patch, post};
use chrono::NaiveDate;
use rust_decimal::Decimal;
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    bills::BinaryDownload,
    extract::{Json, PageQuery, Path, Query},
    input::{Fault, Patch, ge, gt, le, max_length, min_length},
    reply::{Reply, created, ok, pdf},
    session::Staff,
};
use crate::{
    application::{settings, tax_invoices},
    domain::{
        page::Page,
        payments::PaymentMethod,
        permissions::Require,
        sale_line_pricing::SalePricePreview,
        tax_invoices::{
            InvoiceChange, InvoiceListItem, InvoiceRequest, InvoiceResponse, InvoiceSummary,
            PaidAlready, RequestedLine, has_unit_or_sku, tidy_note,
        },
    },
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(list_invoices)
        .service(create_invoice)
        .service(preview_invoice_prices)
        .service(invoice_summary)
        .service(get_invoice)
        .service(update_invoice)
        .service(archive_invoice)
        .service(restore_invoice)
        .service(get_invoice_pdf);
}

const NOTE_MAX_LENGTH: usize = 2000;

input! {
    #[derive(Debug)]
    pub struct InvoiceLineCreate {
        pub description: String, [min_length(1)];
        pub qty: i64, [gt(0)];
        pub unit_ex_vat: Option<Decimal> = None, [gt(0)];
        pub sku_id: Option<Uuid> = None;
        /// Percent off the line, priced like the till; needs till.discount.
        pub discount_percent: Decimal = Decimal::ZERO, [ge(0), le(100)];
    }
    check unit_or_sku
}

fn unit_or_sku(line: &InvoiceLineCreate) -> Result<(), Fault> {
    if has_unit_or_sku(line.unit_ex_vat, line.sku_id) {
        return Ok(());
    }
    Err(Fault::value_error(
        "Each line must have unit_ex_vat or sku_id",
    ))
}

impl From<InvoiceLineCreate> for RequestedLine {
    fn from(line: InvoiceLineCreate) -> Self {
        Self {
            description: line.description,
            qty: line.qty,
            unit_ex_vat: line.unit_ex_vat,
            sku_id: line.sku_id,
            discount_percent: line.discount_percent,
        }
    }
}

input! {
    /// Already paid: one payment of the full total, recorded with the invoice.
    #[derive(Debug)]
    pub struct InvoicePaymentCreate {
        pub tender: PaymentMethod;
        pub reference: Option<String> = None, [max_length(200)];
        pub paid_on: NaiveDate;
    }
}

input! {
    /// An invoice created by staff in the back office.
    #[derive(Debug)]
    pub struct ManualInvoiceCreate {
        pub customer_id: Uuid;
        pub issue_date: NaiveDate;
        pub lines: Vec<InvoiceLineCreate>, [min_length(1)];
        pub credit_override: bool = false;
        pub credit_override_reason: Option<String> = None;
        pub note_printed: Option<String> = None, [max_length(NOTE_MAX_LENGTH)];
        pub note_internal: Option<String> = None, [max_length(NOTE_MAX_LENGTH)];
        /// Defaults to the issue date plus the customer's payment terms.
        pub due_date: Option<NaiveDate> = None;
        pub sales_staff_id: Option<Uuid> = None;
        /// None issues the invoice on account (unpaid, on the customer's statement).
        pub payment: Option<InvoicePaymentCreate> = None;
    }
    check manual_invoice
}

fn manual_invoice(body: &ManualInvoiceCreate) -> Result<(), Fault> {
    if body.due_date.is_some_and(|due| due < body.issue_date) {
        return Err(Fault::value_error(
            "Due date cannot be before the issue date",
        ));
    }
    let paid_on = body.payment.as_ref().map(|payment| payment.paid_on);
    if paid_on.is_some_and(|paid_on| paid_on < body.issue_date) {
        return Err(Fault::value_error(
            "Paid on cannot be before the issue date",
        ));
    }
    catalogue_priced(&body.lines)
}

/// Staff price product lines through `discount_percent`, which needs till.discount; a typed
/// unit would bypass that.
fn catalogue_priced(lines: &[InvoiceLineCreate]) -> Result<(), Fault> {
    if lines
        .iter()
        .any(|line| line.sku_id.is_some() && line.unit_ex_vat.is_some())
    {
        return Err(Fault::value_error(
            "Product lines are priced from the catalogue: send discount_percent, not unit_ex_vat",
        ));
    }
    Ok(())
}

impl From<ManualInvoiceCreate> for (InvoiceRequest, Option<PaidAlready>) {
    fn from(body: ManualInvoiceCreate) -> Self {
        let lines = body.lines.into_iter().map(RequestedLine::from).collect();
        let request = InvoiceRequest {
            due_date: body.due_date,
            credit_override: body.credit_override,
            credit_override_reason: body.credit_override_reason,
            note_printed: tidy_note(body.note_printed.as_deref()),
            note_internal: tidy_note(body.note_internal.as_deref()),
            sales_staff_id: body.sales_staff_id,
            ..InvoiceRequest::new(body.customer_id, body.issue_date, lines)
        };
        let paid = body.payment.map(|payment| PaidAlready {
            tender: payment.tender,
            reference: tidy_note(payment.reference.as_deref()),
            paid_on: payment.paid_on,
        });
        (request, paid)
    }
}

input! {
    /// Price an invoice cart exactly as creating it would, without saving.
    #[derive(Debug)]
    pub struct InvoicePreviewRequest {
        pub customer_id: Uuid;
        pub lines: Vec<InvoiceLineCreate>, [min_length(1)];
    }
    check preview_request
}

fn preview_request(body: &InvoicePreviewRequest) -> Result<(), Fault> {
    catalogue_priced(&body.lines)
}

input! {
    /// After issue only staff-facing fields change; the printed note is part of the document.
    ///
    /// Only the fields sent are changed.
    #[derive(Debug)]
    pub struct InvoiceUpdate {
        pub note_internal: Patch<String>, [max_length(NOTE_MAX_LENGTH)];
        pub sales_staff_id: Patch<Uuid>;
    }
    strict
}

impl From<InvoiceUpdate> for InvoiceChange {
    fn from(body: InvoiceUpdate) -> Self {
        let note = body.note_internal.into_option();
        Self {
            note_internal: note.map(|note| tidy_note(note.as_deref())),
            sales_staff_id: body.sales_staff_id.into_option(),
        }
    }
}

type InvoicePage = Page<InvoiceListItem>;

#[utoipa::path(
    tag = "invoices",
    params(PageQuery),
    responses((status = 200, body = InvoicePage))
)]
#[get("/api/v1/invoices")]
async fn list_invoices(staff: Staff, page: Query<PageQuery>) -> Reply {
    ok(staff
        .run(Require::STAFF, page, |tx, page| {
            tax_invoices::list(tx, &page.into())
        })
        .await?)
}

#[utoipa::path(tag = "invoices", responses((status = 201, body = InvoiceResponse)))]
#[post("/api/v1/invoices")]
async fn create_invoice(staff: Staff, body: Json<ManualInvoiceCreate>) -> Reply {
    created(
        staff
            .run(Require::BOOKS_MUTATE, body, |tx, body| {
                let user_id = tx.user_id()?;
                let (request, paid) = body.into();
                let id = tax_invoices::stage_create_manual(tx, &request, paid, user_id)?;
                tx.checkpoint()?;
                tax_invoices::get(tx, id, Some(user_id))
            })
            .await?,
    )
}

#[utoipa::path(tag = "invoices", responses((status = 200, body = SalePricePreview)))]
#[post("/api/v1/invoices/preview")]
async fn preview_invoice_prices(staff: Staff, body: Json<InvoicePreviewRequest>) -> Reply {
    ok(staff
        .run(Require::BOOKS_MUTATE, body, |tx, body| {
            let user_id = tx.user_id()?;
            let lines: Vec<RequestedLine> =
                body.lines.into_iter().map(RequestedLine::from).collect();
            tax_invoices::preview(tx, body.customer_id, &lines, user_id)
        })
        .await?)
}

#[utoipa::path(tag = "invoices", responses((status = 200, body = InvoiceSummary)))]
#[get("/api/v1/invoices/summary")]
async fn invoice_summary(staff: Staff) -> Reply {
    ok(staff
        .run(Require::STAFF, (), |tx, ()| tax_invoices::summary(tx))
        .await?)
}

#[utoipa::path(tag = "invoices", responses((status = 200, body = InvoiceResponse)))]
#[get("/api/v1/invoices/{invoice_id}")]
async fn get_invoice(staff: Staff, id: Path<Uuid>) -> Reply {
    ok(staff
        .run(Require::STAFF, id, |tx, id| {
            let user_id = tx.user_id()?;
            tax_invoices::get(tx, id, Some(user_id))
        })
        .await?)
}

#[utoipa::path(tag = "invoices", responses((status = 200, body = InvoiceResponse)))]
#[patch("/api/v1/invoices/{invoice_id}")]
async fn update_invoice(staff: Staff, id: Path<Uuid>, body: Json<InvoiceUpdate>) -> Reply {
    ok(staff
        .run(Require::BOOKS_MUTATE, (id, body), |tx, (id, body)| {
            let user_id = tx.user_id()?;
            tax_invoices::update(tx, id, body.into(), user_id)?;
            tx.checkpoint()?;
            tax_invoices::get(tx, id, Some(user_id))
        })
        .await?)
}

#[utoipa::path(tag = "invoices", responses((status = 200, body = InvoiceResponse)))]
#[post("/api/v1/invoices/{invoice_id}/archive")]
async fn archive_invoice(staff: Staff, id: Path<Uuid>) -> Reply {
    set_archived(staff, id, true).await
}

#[utoipa::path(tag = "invoices", responses((status = 200, body = InvoiceResponse)))]
#[post("/api/v1/invoices/{invoice_id}/restore")]
async fn restore_invoice(staff: Staff, id: Path<Uuid>) -> Reply {
    set_archived(staff, id, false).await
}

async fn set_archived(staff: Staff, id: Path<Uuid>, archived: bool) -> Reply {
    ok(staff
        .run(Require::BOOKS_MUTATE, id, move |tx, id| {
            let user_id = tx.user_id()?;
            tax_invoices::stage_set_archived(tx, id, archived, user_id)?;
            tx.checkpoint()?;
            tax_invoices::get(tx, id, Some(user_id))
        })
        .await?)
}

#[utoipa::path(tag = "invoices", responses((status = 200, body = inline(BinaryDownload), content_type = "application/pdf")))]
#[get("/api/v1/invoices/{invoice_id}/pdf")]
async fn get_invoice_pdf(staff: Staff, id: Path<Uuid>) -> Reply {
    pdf(staff
        .run(Require::STAFF, id, |tx, id| {
            let data = tax_invoices::document_data(tx, id)?;
            settings::print_document(tx, &data, None)
        })
        .await?)
}
