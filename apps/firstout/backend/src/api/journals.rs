//! Manual journals.

use actix_web::{delete, get, patch, post};
use chrono::NaiveDate;
use rust_decimal::Decimal;
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    extract::{Json, PageQuery, Path, Query},
    input::{max_length, min_length},
    reply::{Reply, created, no_content, ok},
    session::Staff,
};
use crate::{
    application::journals,
    domain::{
        journals::{AccountAmount, JournalListItem, JournalResponse, JournalStatus, ManualJournal},
        page::Page,
        permissions::Require,
    },
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(list_journals)
        .service(create_journal)
        .service(get_journal)
        .service(update_journal)
        .service(delete_journal)
        .service(post_journal)
        .service(void_journal);
}

input! {
    #[derive(Debug)]
    pub struct JournalLineCreate {
        pub account_id: Uuid;
        pub debit_zar: Decimal = Decimal::ZERO;
        pub credit_zar: Decimal = Decimal::ZERO;
    }
}

input! {
    #[derive(Debug)]
    pub struct JournalCreate {
        pub entry_date: NaiveDate;
        pub memo: Option<String> = None, [max_length(512)];
        pub source: String = "manual".to_owned(), [max_length(64)];
        pub status: JournalStatus = JournalStatus::Draft;
        pub lines: Vec<JournalLineCreate>, [min_length(2)];
    }
}

input! {
    /// A draft's date, narration and lines. Posted and voided journals cannot change.
    #[derive(Debug)]
    pub struct JournalUpdate {
        pub entry_date: NaiveDate;
        pub memo: Option<String> = None, [max_length(512)];
        pub lines: Vec<JournalLineCreate>, [min_length(2)];
    }
}

fn amounts(lines: Vec<JournalLineCreate>) -> Vec<AccountAmount> {
    let amount = |line: JournalLineCreate| AccountAmount {
        account_id: line.account_id,
        debit: line.debit_zar,
        credit: line.credit_zar,
    };
    lines.into_iter().map(amount).collect()
}

impl From<JournalCreate> for ManualJournal {
    fn from(body: JournalCreate) -> Self {
        Self {
            entry_date: body.entry_date,
            memo: body.memo,
            source: body.source,
            status: body.status,
            lines: amounts(body.lines),
        }
    }
}

/// utoipa's macro reads generic arguments itself and misses the name `Page` gives them.
type JournalPage = Page<JournalListItem>;

#[utoipa::path(
    tag = "journals",
    params(PageQuery),
    responses((status = 200, body = JournalPage))
)]
#[get("/api/v1/journals")]
async fn list_journals(staff: Staff, page: Query<PageQuery>) -> Reply {
    ok(staff
        .run(Require::STAFF, page, |tx, page| {
            journals::list(tx, &page.into())
        })
        .await?)
}

#[utoipa::path(tag = "journals", responses((status = 201, body = JournalResponse)))]
#[post("/api/v1/journals")]
async fn create_journal(staff: Staff, body: Json<JournalCreate>) -> Reply {
    created(
        staff
            .run(Require::BOOKS_MUTATE, body, |tx, body| {
                let user_id = tx.user_id()?;
                journals::create(tx, &body.into(), user_id)
            })
            .await?,
    )
}

#[utoipa::path(tag = "journals", responses((status = 200, body = JournalResponse)))]
#[get("/api/v1/journals/{journal_id}")]
async fn get_journal(staff: Staff, id: Path<Uuid>) -> Reply {
    ok(staff.run(Require::STAFF, id, journals::get).await?)
}

/// Change a draft journal's date, narration and lines.
#[utoipa::path(tag = "journals", responses((status = 200, body = JournalResponse)))]
#[patch("/api/v1/journals/{journal_id}")]
async fn update_journal(staff: Staff, id: Path<Uuid>, body: Json<JournalUpdate>) -> Reply {
    ok(staff
        .run(Require::BOOKS_MUTATE, (id, body), |tx, (id, body)| {
            let user_id = tx.user_id()?;
            let (memo, lines) = (body.memo.as_deref(), amounts(body.lines));
            journals::update(tx, id, body.entry_date, memo, &lines, user_id)
        })
        .await?)
}

/// Delete a draft journal. Its number stays unused.
#[utoipa::path(tag = "journals", responses((status = 204)))]
#[delete("/api/v1/journals/{journal_id}")]
async fn delete_journal(staff: Staff, id: Path<Uuid>) -> Reply {
    staff
        .run(Require::BOOKS_MUTATE, id, journals::delete)
        .await?;
    no_content()
}

#[utoipa::path(tag = "journals", responses((status = 200, body = JournalResponse)))]
#[post("/api/v1/journals/{journal_id}/post")]
async fn post_journal(staff: Staff, id: Path<Uuid>) -> Reply {
    ok(staff
        .run(Require::BOOKS_MUTATE, id, |tx, id| {
            let user_id = tx.user_id()?;
            journals::post(tx, id, user_id)
        })
        .await?)
}

#[utoipa::path(tag = "journals", responses((status = 200, body = JournalResponse)))]
#[post("/api/v1/journals/{journal_id}/void")]
async fn void_journal(staff: Staff, id: Path<Uuid>) -> Reply {
    ok(staff
        .run(Require::BOOKS_MUTATE, id, |tx, id| {
            let user_id = tx.user_id()?;
            journals::void(tx, id, user_id)
        })
        .await?)
}
