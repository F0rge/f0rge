//! Supplier bills.

use actix_web::{HttpRequest, delete, get, patch, post};
use chrono::NaiveDate;
use rust_decimal::Decimal;
use utoipa::{
    PartialSchema, ToSchema,
    openapi::{
        RefOr, Schema,
        schema::{KnownFormat, Object, SchemaFormat, Type},
    },
};
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    extract::{Form, FormFields, Json, PageQuery, Path, Query},
    input::{Fault, Patch, gt, max_length, min_length},
    reply::{Reply, created, no_content, ok},
    session::Staff,
    stored_files::stored_document,
};
use crate::{
    application::{Tx, bills},
    domain::{
        accounts::{AccountOption, CODE_INVENTORY},
        bills::{
            BillApproval, BillChange, BillLineVat, BillListItem, BillResponse, BillSummary,
            NewBill, NewBillLine, require_due_after_issue,
        },
        error::Result,
        page::Page,
        permissions::Require,
    },
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(list_bills)
        .service(create_bill)
        .service(list_bill_accounts)
        .service(bill_summary)
        .service(get_bill)
        .service(update_bill)
        .service(discard_draft_bill)
        .service(submit_bill)
        .service(approve_bill)
        .service(void_bill)
        .service(archive_bill)
        .service(restore_bill)
        .service(upload_bill_attachment)
        .service(get_bill_attachment)
        .service(delete_bill_attachment);
}

input! {
    #[derive(Debug)]
    pub struct BillLineCreate {
        pub description: String, [min_length(1)];
        pub qty: i32, [gt(0)];
        pub unit_amount: Decimal, [gt(0)];
        /// Where the net is debited: 1300 Inventory, or an expense or asset account.
        pub account_code: String = CODE_INVENTORY.to_owned(), [min_length(1), max_length(16)];
        /// "standard" adds the business's VAT rate as input VAT; "none" adds no VAT.
        pub vat: BillLineVat = BillLineVat::None;
    }
}

impl From<BillLineCreate> for NewBillLine {
    fn from(line: BillLineCreate) -> Self {
        Self {
            description: line.description,
            qty: line.qty,
            unit_amount: line.unit_amount,
            account_code: line.account_code,
            vat: line.vat,
        }
    }
}

input! {
    #[derive(Debug)]
    pub struct BillCreate {
        pub supplier_id: Uuid;
        pub supplier_ref: String, [min_length(1)];
        pub issue_date: NaiveDate;
        /// Defaults to 30 days after the issue date.
        pub due_date: Option<NaiveDate> = None;
        pub currency: String, [min_length(3), max_length(8)];
        pub fx_to_zar: Option<Decimal> = None;
        pub notes: Option<String> = None, [max_length(4000)];
        /// Only an approved bill posts to the ledger; drafts are posted when approved.
        pub approval_status: BillApproval = BillApproval::Approved;
        pub purchase_order_id: Option<Uuid> = None;
        pub lines: Vec<BillLineCreate>, [min_length(1)];
    }
    check due_after_issue
}

fn due_after_issue(body: &BillCreate) -> Result<(), Fault> {
    match body.due_date {
        Some(due_date) => {
            require_due_after_issue(body.issue_date, due_date).map_err(Fault::value_error)
        }
        None => Ok(()),
    }
}

impl From<BillCreate> for NewBill {
    fn from(body: BillCreate) -> Self {
        Self {
            supplier_id: body.supplier_id,
            supplier_ref: body.supplier_ref,
            issue_date: body.issue_date,
            due_date: body.due_date,
            currency: body.currency,
            fx_to_zar: body.fx_to_zar,
            notes: body.notes,
            approval_status: body.approval_status,
            purchase_order_id: body.purchase_order_id,
            lines: body.lines.into_iter().map(NewBillLine::from).collect(),
        }
    }
}

input! {
    /// Due date and notes change on any bill; the other fields only on a bill not yet approved.
    #[derive(Debug)]
    pub struct BillUpdate {
        pub supplier_ref: Patch<String>, [min_length(1)];
        pub issue_date: Patch<NaiveDate>;
        pub due_date: Patch<NaiveDate>;
        pub currency: Patch<String>, [min_length(3), max_length(8)];
        pub fx_to_zar: Patch<Decimal>;
        pub notes: Patch<String>, [max_length(4000)];
        pub lines: Patch<Vec<BillLineCreate>>, [min_length(1)];
        /// Null unlinks.
        pub purchase_order_id: Patch<Uuid>;
    }
}

impl From<BillUpdate> for BillChange {
    fn from(body: BillUpdate) -> Self {
        let typed = |lines: Vec<BillLineCreate>| lines.into_iter().map(NewBillLine::from).collect();
        Self {
            supplier_ref: body.supplier_ref.into_option(),
            issue_date: body.issue_date.into_option(),
            due_date: body.due_date.into_option(),
            currency: body.currency.into_option(),
            fx_to_zar: body.fx_to_zar.into_option(),
            notes: body.notes.into_option(),
            lines: body.lines.into_option().map(|lines| lines.map(typed)),
            purchase_order_id: body.purchase_order_id.into_option(),
        }
    }
}

type BillPage = Page<BillListItem>;

#[utoipa::path(
    tag = "bills",
    params(PageQuery),
    responses((status = 200, body = BillPage))
)]
#[get("/api/v1/bills")]
async fn list_bills(staff: Staff, page: Query<PageQuery>) -> Reply {
    ok(staff
        .run(Require::STAFF, page, |tx, page| {
            bills::list(tx, &page.into())
        })
        .await?)
}

#[utoipa::path(tag = "bills", responses((status = 201, body = BillResponse)))]
#[post("/api/v1/bills")]
async fn create_bill(staff: Staff, body: Json<BillCreate>) -> Reply {
    created(
        staff
            .run(Require::BOOKS_MUTATE, body, |tx, body| {
                let user_id = tx.user_id()?;
                let id = bills::stage_create(tx, &body.into(), Some(user_id), None)?;
                committed_bill(tx, id)
            })
            .await?,
    )
}

#[utoipa::path(tag = "bills", responses((status = 200, body = Vec<AccountOption>)))]
#[get("/api/v1/bills/accounts")]
async fn list_bill_accounts(staff: Staff) -> Reply {
    ok(staff
        .run(Require::STAFF, (), |tx, ()| bills::line_accounts(tx))
        .await?)
}

#[utoipa::path(tag = "bills", responses((status = 200, body = BillSummary)))]
#[get("/api/v1/bills/summary")]
async fn bill_summary(staff: Staff) -> Reply {
    ok(staff
        .run(Require::STAFF, (), |tx, ()| bills::summary(tx))
        .await?)
}

#[utoipa::path(tag = "bills", responses((status = 200, body = BillResponse)))]
#[get("/api/v1/bills/{bill_id}")]
async fn get_bill(staff: Staff, id: Path<Uuid>) -> Reply {
    ok(staff.run(Require::STAFF, id, bills::get).await?)
}

#[utoipa::path(tag = "bills", responses((status = 200, body = BillResponse)))]
#[patch("/api/v1/bills/{bill_id}")]
async fn update_bill(staff: Staff, id: Path<Uuid>, body: Json<BillUpdate>) -> Reply {
    ok(staff
        .run(Require::BOOKS_MUTATE, (id, body), |tx, (id, body)| {
            let user_id = tx.user_id()?;
            bills::update(tx, id, body.into(), Some(user_id))?;
            committed_bill(tx, id)
        })
        .await?)
}

#[utoipa::path(tag = "bills", responses((status = 204)))]
#[delete("/api/v1/bills/{bill_id}")]
async fn discard_draft_bill(staff: Staff, id: Path<Uuid>) -> Reply {
    staff
        .run_steps(Require::BOOKS_MUTATE, id, |steps, id| {
            let (tenant, files) = steps.tx(|tx| {
                let user_id = tx.user_id()?;
                Ok((tx.team_id()?, bills::discard_draft(tx, id, user_id)?))
            })?;
            bills::delete_files(&*steps.state().ports().storage, tenant, &files)
        })
        .await?;
    no_content()
}

#[utoipa::path(tag = "bills", responses((status = 200, body = BillResponse)))]
#[post("/api/v1/bills/{bill_id}/submit")]
async fn submit_bill(staff: Staff, id: Path<Uuid>) -> Reply {
    change(staff, id, |tx, id, _| bills::submit(tx, id)).await
}

#[utoipa::path(tag = "bills", responses((status = 200, body = BillResponse)))]
#[post("/api/v1/bills/{bill_id}/approve")]
async fn approve_bill(staff: Staff, id: Path<Uuid>) -> Reply {
    change(staff, id, bills::approve).await
}

#[utoipa::path(tag = "bills", responses((status = 200, body = BillResponse)))]
#[post("/api/v1/bills/{bill_id}/void")]
async fn void_bill(staff: Staff, id: Path<Uuid>) -> Reply {
    change(staff, id, bills::void).await
}

#[utoipa::path(tag = "bills", responses((status = 200, body = BillResponse)))]
#[post("/api/v1/bills/{bill_id}/archive")]
async fn archive_bill(staff: Staff, id: Path<Uuid>) -> Reply {
    change(staff, id, |tx, id, user_id| {
        bills::stage_set_archived(tx, id, true, user_id)
    })
    .await
}

#[utoipa::path(tag = "bills", responses((status = 200, body = BillResponse)))]
#[post("/api/v1/bills/{bill_id}/restore")]
async fn restore_bill(staff: Staff, id: Path<Uuid>) -> Reply {
    change(staff, id, |tx, id, user_id| {
        bills::stage_set_archived(tx, id, false, user_id)
    })
    .await
}

/// A step in a bill's life by the signed-in colleague.
async fn change(
    staff: Staff,
    id: Path<Uuid>,
    step: fn(&mut Tx<'_>, Uuid, Uuid) -> Result<()>,
) -> Reply {
    ok(staff
        .run(Require::BOOKS_MUTATE, id, move |tx, id| {
            let user_id = tx.user_id()?;
            step(tx, id, user_id)?;
            committed_bill(tx, id)
        })
        .await?)
}

fn committed_bill(tx: &mut Tx<'_>, id: Uuid) -> Result<BillResponse> {
    tx.checkpoint()?;
    bills::get(tx, id)
}

// Files.

input! {
    #[derive(Debug)]
    pub struct AttachmentForm {}
}

impl FormFields for AttachmentForm {
    const REQUIRED_FILES: &'static [&'static str] = &["file"];
}

/// The form as the OpenAPI document shows it.
#[derive(ToSchema)]
#[allow(dead_code)] // Read by the document only.
struct AttachmentBody {
    #[schema(value_type = String, format = Binary)]
    file: Vec<u8>,
}

#[utoipa::path(
    tag = "bills",
    request_body(content = AttachmentBody, content_type = "multipart/form-data"),
    responses((status = 200, body = BillResponse))
)]
#[post("/api/v1/bills/{bill_id}/attachments")]
async fn upload_bill_attachment(staff: Staff, id: Path<Uuid>, form: Form<AttachmentForm>) -> Reply {
    ok(staff
        .run(
            Require::BOOKS_MUTATE,
            (id, form),
            |tx, (id, (_, mut files))| {
                let user_id = tx.user_id()?;
                let (filename, data) = files
                    .take("file")
                    .map_or_else(Default::default, |file| (file.filename, file.data));
                bills::add_attachment(tx, id, &filename, &data, user_id)?;
                committed_bill(tx, id)
            },
        )
        .await?)
}

/// A raw file response rather than a JSON array of byte values.
pub(super) struct BinaryDownload;

impl PartialSchema for BinaryDownload {
    fn schema() -> RefOr<Schema> {
        Object::builder()
            .schema_type(Type::String)
            .format(Some(SchemaFormat::KnownFormat(KnownFormat::Binary)))
            .into()
    }
}

impl ToSchema for BinaryDownload {}

#[utoipa::path(tag = "bills", responses((status = 200, content(
    (inline(BinaryDownload) = "application/pdf"),
    (inline(BinaryDownload) = "image/png"),
    (inline(BinaryDownload) = "image/jpeg"),
))))]
#[get("/api/v1/bills/{bill_id}/attachments/{attachment_id}")]
async fn get_bill_attachment(staff: Staff, req: HttpRequest, ids: Path<(Uuid, Uuid)>) -> Reply {
    let (tenant, (key, filename)) = staff
        .run(Require::STAFF, ids, |tx, (id, attachment_id)| {
            Ok((
                tx.team_id()?,
                bills::attachment_file(tx, id, attachment_id)?,
            ))
        })
        .await?;
    stored_document(&req, tenant, key, &filename, "Bill attachment not found").await
}

#[utoipa::path(tag = "bills", responses((status = 200, body = BillResponse)))]
#[delete("/api/v1/bills/{bill_id}/attachments/{attachment_id}")]
async fn delete_bill_attachment(staff: Staff, ids: Path<(Uuid, Uuid)>) -> Reply {
    ok(staff
        .run_steps(Require::BOOKS_MUTATE, ids, |steps, (id, attachment_id)| {
            let (tenant, file) = steps.tx(|tx| {
                Ok((
                    tx.team_id()?,
                    bills::remove_attachment(tx, id, attachment_id)?,
                ))
            })?;
            bills::delete_files(&*steps.state().ports().storage, tenant, &[file])?;
            steps.tx(|tx| bills::get(tx, id))
        })
        .await?)
}
