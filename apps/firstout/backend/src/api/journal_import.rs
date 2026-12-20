//! Importing a SimplePay payroll file as journals.

use actix_web::post;
use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::Serialize;
use utoipa::ToSchema;
use utoipa_actix_web::service_config::ServiceConfig;

use super::{
    extract::{Form, FormFields, Uploads},
    reply::{Reply, created, ok},
    session::Staff,
};
use crate::{
    application::journal_import::{self, CheckedImport},
    domain::{journal_csv::RowError, journals::JournalResponse, permissions::Require},
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(preview_journal_import)
        .service(commit_journal_import);
}

input! {
    #[derive(Debug)]
    pub struct JournalImportForm {}
}

impl FormFields for JournalImportForm {
    const REQUIRED_FILES: &'static [&'static str] = &["file"];
}

/// The form as the OpenAPI document shows it.
#[derive(ToSchema)]
#[allow(dead_code)] // Read by the document only.
struct JournalImportBody {
    #[schema(value_type = String, format = Binary)]
    file: Vec<u8>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct JournalImportPreviewLine {
    pub row: i64,
    pub account_code: String,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub debit_zar: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub credit_zar: Decimal,
}

/// One journal the import will post: one per date in the file.
#[derive(Debug, Serialize, ToSchema)]
pub struct JournalImportPreviewJournal {
    pub entry_date: NaiveDate,
    pub narration: String,
    pub line_count: usize,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub debit_total: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub credit_total: Decimal,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct JournalImportPreviewResponse {
    pub lines: Vec<JournalImportPreviewLine>,
    pub errors: Vec<RowError>,
    pub balanced: bool,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub debit_total: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub credit_total: Decimal,
    pub entry_date: Option<NaiveDate>,
    pub narration: String,
    pub journals: Vec<JournalImportPreviewJournal>,
}

impl From<CheckedImport> for JournalImportPreviewResponse {
    fn from(import: CheckedImport) -> Self {
        let (parsed, errors) = (import.parsed, import.errors);
        Self {
            errors,
            balanced: parsed.is_balanced(),
            debit_total: parsed.debit_total,
            credit_total: parsed.credit_total,
            entry_date: parsed.entry_date,
            narration: parsed.narration,
            lines: parsed
                .lines
                .into_iter()
                .map(|line| JournalImportPreviewLine {
                    row: line.row,
                    account_code: line.account_code,
                    debit_zar: line.debit_zar,
                    credit_zar: line.credit_zar,
                })
                .collect(),
            journals: parsed
                .groups
                .into_iter()
                .map(|group| JournalImportPreviewJournal {
                    entry_date: group.entry_date,
                    narration: group.narration,
                    line_count: group.lines.len(),
                    debit_total: group.debit_total,
                    credit_total: group.credit_total,
                })
                .collect(),
        }
    }
}

fn content(mut files: Uploads) -> Vec<u8> {
    files.take("file").map(|file| file.data).unwrap_or_default()
}

#[utoipa::path(
    tag = "journal-imports",
    request_body(content = JournalImportBody, content_type = "multipart/form-data"),
    responses((status = 200, body = JournalImportPreviewResponse))
)]
#[post("/api/v1/journal-imports/preview")]
async fn preview_journal_import(staff: Staff, form: Form<JournalImportForm>) -> Reply {
    let checked = staff
        .run(Require::BOOKS_MUTATE, form, |tx, (_, files)| {
            journal_import::preview(tx, &content(files))
        })
        .await?;
    ok(JournalImportPreviewResponse::from(checked))
}

#[utoipa::path(
    tag = "journal-imports",
    request_body(content = JournalImportBody, content_type = "multipart/form-data"),
    responses((status = 201, body = Vec<JournalResponse>))
)]
#[post("/api/v1/journal-imports/commit")]
async fn commit_journal_import(staff: Staff, form: Form<JournalImportForm>) -> Reply {
    created(
        staff
            .run(Require::BOOKS_MUTATE, form, |tx, (_, files)| {
                let user_id = tx.user_id()?;
                journal_import::commit(tx, &content(files), user_id)
            })
            .await?,
    )
}
