//! Payments from customers and to suppliers.

use actix_web::{get, post};
use chrono::NaiveDate;
use rust_decimal::Decimal;
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    bills::BinaryDownload,
    extract::{Json, PageQuery, Path, Query},
    input::{Fault, max_length, min_length},
    reply::{Reply, created, ok, pdf},
    session::Staff,
};
use crate::{
    application::{payments, settings},
    domain::{
        page::Page,
        payments::{
            NewPayment, PaymentDirection, PaymentFilter, PaymentMethod, PaymentOpenDocument,
            PaymentResponse, PaymentSummary, PaymentTender,
        },
        permissions::Require,
        tax_invoices::tidy_note,
    },
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(list_payments)
        .service(create_payment)
        .service(payment_summary)
        .service(list_open_payment_documents)
        .service(void_payment)
        .service(apply_money_on_account)
        .service(undo_money_on_account_application)
        .service(get_payment_pdf);
}

input! {
    #[derive(Debug)]
    pub struct PaymentListQuery {
        pub invoice_id: Option<Uuid> = None;
        pub bill_id: Option<Uuid> = None;
        pub customer_id: Option<Uuid> = None;
    }
}

input! {
    #[derive(Debug)]
    pub struct OpenDocumentsQuery {
        pub direction: PaymentDirection;
    }
}

input! {
    #[derive(Debug)]
    pub struct PaymentAllocationCreate {
        pub document_id: Uuid;
        pub amount: Decimal;
    }
}

input! {
    #[derive(Debug)]
    pub struct PaymentOnAccountApply {
        pub invoice_id: Uuid;
        pub amount: Decimal;
        pub applied_on: NaiveDate;
    }
}

input! {
    #[derive(Debug)]
    pub struct PaymentCreate {
        pub direction: PaymentDirection;
        pub invoice_id: Option<Uuid> = None;
        pub bill_id: Option<Uuid> = None;
        pub party_id: Option<Uuid> = None;
        pub allocations: Option<Vec<PaymentAllocationCreate>> = None, [max_length(100)];
        pub bank_account_id: Option<Uuid> = None;
        pub amount: Decimal;
        pub currency: String, [min_length(3), max_length(8)];
        pub fx_to_zar: Option<Decimal> = None;
        pub paid_on: NaiveDate;
        pub tender: Option<PaymentMethod> = None;
        pub reference: Option<String> = None, [max_length(200)];
    }
}

input! {
    #[derive(Debug)]
    pub struct PaymentVoid {
        pub reason: String, [min_length(1), max_length(500), reason_text];
    }
}

fn reason_text(text: String) -> Result<String, Fault> {
    tidy_note(Some(&text))
        .ok_or_else(|| Fault::value_error("Give a reason for voiding this payment"))
}

impl From<PaymentCreate> for NewPayment {
    fn from(body: PaymentCreate) -> Self {
        let allocations = body.allocations.map(|rows| {
            let rows = rows.into_iter();
            rows.map(|row| (row.document_id, row.amount)).collect()
        });
        Self {
            direction: body.direction,
            invoice_id: body.invoice_id,
            bill_id: body.bill_id,
            party_id: body.party_id,
            allocations,
            amount: body.amount,
            currency: body.currency,
            fx_to_zar: body.fx_to_zar,
            paid_on: body.paid_on,
            tender: body.tender.map(PaymentTender::from),
            reference: tidy_note(body.reference.as_deref()),
        }
    }
}

type PaymentPage = Page<PaymentResponse>;

#[utoipa::path(
    tag = "payments",
    params(PageQuery, PaymentListQuery),
    responses((status = 200, body = PaymentPage))
)]
#[get("/api/v1/payments")]
async fn list_payments(
    staff: Staff,
    page: Query<PageQuery>,
    filter: Query<PaymentListQuery>,
) -> Reply {
    ok(staff
        .run(Require::STAFF, (page, filter), |tx, (page, filter)| {
            let filter = PaymentFilter {
                invoice_id: filter.invoice_id,
                bill_id: filter.bill_id,
                customer_id: filter.customer_id,
            };
            payments::list(tx, &page.into(), filter)
        })
        .await?)
}

#[utoipa::path(tag = "payments", responses((status = 201, body = PaymentResponse)))]
#[post("/api/v1/payments")]
async fn create_payment(staff: Staff, body: Json<PaymentCreate>) -> Reply {
    created(
        staff
            .run(Require::BOOKS_MUTATE, body, |tx, body| {
                let user_id = tx.user_id()?;
                let bank_account_id = body.bank_account_id;
                let id = payments::stage_create(tx, &body.into(), bank_account_id, Some(user_id))?;
                tx.checkpoint()?;
                payments::get(tx, id)
            })
            .await?,
    )
}

#[utoipa::path(tag = "payments", responses((status = 200, body = PaymentSummary)))]
#[get("/api/v1/payments/summary")]
async fn payment_summary(staff: Staff) -> Reply {
    ok(staff
        .run(Require::STAFF, (), |tx, ()| payments::summary(tx))
        .await?)
}

#[utoipa::path(
    tag = "payments",
    params(OpenDocumentsQuery),
    responses((status = 200, body = Vec<PaymentOpenDocument>))
)]
#[get("/api/v1/payments/open-documents")]
async fn list_open_payment_documents(staff: Staff, query: Query<OpenDocumentsQuery>) -> Reply {
    ok(staff
        .run(Require::BOOKS_MUTATE, query, |tx, query| {
            payments::open_documents(tx, query.direction)
        })
        .await?)
}

#[utoipa::path(tag = "payments", responses((status = 200, body = PaymentResponse)))]
#[post("/api/v1/payments/{payment_id}/void")]
async fn void_payment(staff: Staff, id: Path<Uuid>, body: Json<PaymentVoid>) -> Reply {
    ok(staff
        .run(Require::BOOKS_MUTATE, (id, body), |tx, (id, body)| {
            let user_id = tx.user_id()?;
            payments::void(tx, id, &body.reason, Some(user_id))?;
            tx.checkpoint()?;
            payments::get(tx, id)
        })
        .await?)
}

#[utoipa::path(tag = "payments", responses((status = 200, body = PaymentResponse)))]
#[post("/api/v1/payments/{payment_id}/apply-on-account")]
async fn apply_money_on_account(
    staff: Staff,
    id: Path<Uuid>,
    body: Json<PaymentOnAccountApply>,
) -> Reply {
    ok(staff
        .run(Require::BOOKS_MUTATE, (id, body), |tx, (id, body)| {
            let user_id = tx.user_id()?;
            let (invoice_id, applied_on) = (body.invoice_id, body.applied_on);
            payments::apply_on_account(tx, id, invoice_id, body.amount, applied_on, user_id)?;
            tx.checkpoint()?;
            payments::get(tx, id)
        })
        .await?)
}

#[utoipa::path(tag = "payments", responses((status = 200, body = PaymentResponse)))]
#[post("/api/v1/payments/{payment_id}/allocations/{allocation_id}/reverse")]
async fn undo_money_on_account_application(staff: Staff, ids: Path<(Uuid, Uuid)>) -> Reply {
    ok(staff
        .run(Require::BOOKS_MUTATE, ids, |tx, (id, allocation_id)| {
            let user_id = tx.user_id()?;
            payments::reverse_application(tx, id, allocation_id, user_id)?;
            tx.checkpoint()?;
            payments::get(tx, id)
        })
        .await?)
}

#[utoipa::path(tag = "payments", responses((status = 200, body = inline(BinaryDownload), content_type = "application/pdf")))]
#[get("/api/v1/payments/{payment_id}/pdf")]
async fn get_payment_pdf(staff: Staff, id: Path<Uuid>) -> Reply {
    pdf(staff
        .run(Require::STAFF, id, |tx, id| {
            let data = payments::document_data(tx, id)?;
            settings::print_document(tx, &data, None)
        })
        .await?)
}
