//! Credit notes.

use actix_web::{get, post};
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    bills::BinaryDownload,
    extract::{Json, PageQuery, Path, Query},
    input::max_length,
    reply::{Reply, created, ok, pdf},
    session::Staff,
};
use crate::{
    application::{credit_notes, settings},
    domain::{credit_notes::CreditNoteResponse, page::Page, permissions::Require},
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(list_credit_notes)
        .service(create_credit_note)
        .service(get_credit_note)
        .service(get_credit_note_pdf);
}

input! {
    #[derive(Debug)]
    pub struct CreditNoteListQuery {
        pub invoice_id: Option<Vec<Uuid>> = None, [max_length(100)];
    }
}

input! {
    #[derive(Debug)]
    pub struct CreditNoteCreate {
        pub invoice_id: Uuid;
        pub reason: Option<String> = None;
    }
}

type CreditNotePage = Page<CreditNoteResponse>;

#[utoipa::path(
    tag = "credit-notes",
    params(PageQuery, CreditNoteListQuery),
    responses((status = 200, body = CreditNotePage))
)]
#[get("/api/v1/credit-notes")]
async fn list_credit_notes(
    staff: Staff,
    page: Query<PageQuery>,
    filter: Query<CreditNoteListQuery>,
) -> Reply {
    ok(staff
        .run(Require::STAFF, (page, filter), |tx, (page, filter)| {
            credit_notes::list(tx, &page.into(), filter.invoice_id.as_deref())
        })
        .await?)
}

#[utoipa::path(tag = "credit-notes", responses((status = 201, body = CreditNoteResponse)))]
#[post("/api/v1/credit-notes")]
async fn create_credit_note(staff: Staff, body: Json<CreditNoteCreate>) -> Reply {
    created(
        staff
            .run(Require::BOOKS_MUTATE, body, |tx, body| {
                let id = credit_notes::stage_create(tx, body.invoice_id, body.reason)?;
                tx.checkpoint()?;
                credit_notes::get(tx, id)
            })
            .await?,
    )
}

#[utoipa::path(tag = "credit-notes", responses((status = 200, body = CreditNoteResponse)))]
#[get("/api/v1/credit-notes/{credit_note_id}")]
async fn get_credit_note(staff: Staff, id: Path<Uuid>) -> Reply {
    ok(staff.run(Require::STAFF, id, credit_notes::get).await?)
}

#[utoipa::path(tag = "credit-notes", responses((status = 200, body = inline(BinaryDownload), content_type = "application/pdf")))]
#[get("/api/v1/credit-notes/{credit_note_id}/pdf")]
async fn get_credit_note_pdf(staff: Staff, id: Path<Uuid>) -> Reply {
    pdf(staff
        .run(Require::STAFF, id, |tx, id| {
            let data = credit_notes::document_data(tx, id)?;
            settings::print_document(tx, &data, None)
        })
        .await?)
}
