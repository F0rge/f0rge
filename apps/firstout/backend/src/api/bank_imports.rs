//! Statement import, matching and coding routes.

use std::collections::HashMap;

use actix_web::{delete, get, patch, post};
use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde_json::Value;
use utoipa::{
    PartialSchema, ToSchema,
    openapi::{
        ObjectBuilder, RefOr,
        schema::{KnownFormat, Schema, SchemaFormat, Type},
    },
};
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    extract::{Form, FormFields, Input, Json, Path, Query},
    input::{Fault, FromInput, Reader, SchemaRef, digits, gt, max_length, min_length},
    reply::{Reply, created, no_content, ok},
    session::Staff,
};
use crate::{
    application::{Tx, bank_imports, bank_match},
    domain::{
        bank_imports::{
            AutoMatchConfirmResult, AutoMatchKind, AutoMatchPreview, AutoMatchSelection,
            AutoMatchTarget, BankDocumentTarget, BankImportLineResponse, BankImportResponse,
            BankImportSummary, BankMatchCandidates, BankStatementBalance,
            BankStatementClosing as Closing, BankUnmatchedCount, DocumentMatch, MatchTarget,
            SplitAllocation,
        },
        error::{Error, Result},
        permissions::Require,
    },
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(list_bank_imports)
        .service(upload_bank_import)
        .service(list_unmatched_lines)
        .service(list_unmatched_counts)
        .service(get_bank_statement_balance)
        .service(preview_auto_match)
        .service(confirm_auto_match)
        .service(get_bank_import)
        .service(delete_bank_import)
        .service(update_bank_statement_closing)
        .service(set_bank_line_exclusion)
        .service(match_bank_line)
        .service(list_bank_match_candidates)
        .service(match_bank_line_document)
        .service(split_bank_line)
        .service(apply_bank_rule)
        .service(create_bank_line_journal)
        .service(recode_bank_line)
        .service(unmatch_bank_line);
}

input! {
    pub struct BankImportForm {
        pub account_id: Option<Uuid> = None;
        pub closing_balance_zar: Option<Decimal> = None, [digits(14, 2)];
        pub closing_date: Option<NaiveDate> = None;
    }
}

impl FormFields for BankImportForm {
    const REQUIRED_FILES: &'static [&'static str] = &["file"];
    const FILE_ISSUES_FIRST: bool = true;
}

/// FastAPI exposes the multipart fields together with the file.
struct BankImportBody;

impl PartialSchema for BankImportBody {
    fn schema() -> SchemaRef {
        let RefOr::T(Schema::Object(mut model)) = BankImportForm::schema() else {
            return BankImportForm::schema();
        };
        let file = ObjectBuilder::new()
            .schema_type(Type::String)
            .content_media_type("application/octet-stream");
        model.properties.insert("file".into(), file.into());
        model.required.push("file".into());
        Schema::Object(model).into()
    }
}

impl ToSchema for BankImportBody {
    fn name() -> std::borrow::Cow<'static, str> {
        "Body_upload_bank_import_api_v1_bank_imports_post".into()
    }
}

input! {
    pub struct BankAccountQuery {
        pub account_id: Option<Uuid> = None;
    }
}

input! {
    pub struct StatementBalanceQuery {
        pub account_id: Uuid;
    }
}

input! {
    pub struct BankStatementClosing {
        pub closing_balance_zar: Option<Decimal>, [digits(14, 2)];
        pub closing_date: Option<NaiveDate>;
    }
}

input! {
    pub struct BankLineExclusionRequest {
        pub excluded: bool;
    }
}

input! {
    pub struct BankImportMatchRequest {
        pub payment_id: Option<Uuid> = None;
        pub journal_id: Option<Uuid> = None;
    }
    check exactly_one_match_target
}

fn exactly_one_match_target(body: &BankImportMatchRequest) -> std::result::Result<(), Fault> {
    if body.payment_id.is_some() == body.journal_id.is_some() {
        return Err(Fault::value_error(
            "Provide exactly one of payment_id or journal_id",
        ));
    }
    Ok(())
}

input! {
    pub struct BankApplyRuleRequest {
        pub rule_id: Uuid;
    }
}

input! {
    pub struct BankLineJournalRequest {
        pub account_id: Uuid;
        pub memo: Option<String> = None, [max_length(512)];
    }
}

input! {
    pub struct BankRecodeRequest {
        pub account_id: Uuid;
    }
}

input! {
    pub struct BankMatchDocumentRequest {
        pub invoice_id: Option<Uuid> = None;
        pub bill_id: Option<Uuid> = None;
        pub difference_account_id: Option<Uuid> = None;
        pub foreign_amount: Option<Decimal> = None, [digits(14, 2), gt(0)];
    }
    check |body: &BankMatchDocumentRequest| exactly_one_document(body.invoice_id, body.bill_id)
}

input! {
    pub struct BankSplitAllocation {
        pub invoice_id: Option<Uuid> = None;
        pub bill_id: Option<Uuid> = None;
        pub amount: Decimal;
    }
    check |body: &BankSplitAllocation| exactly_one_document(body.invoice_id, body.bill_id)
}

fn exactly_one_document(
    invoice: Option<Uuid>,
    bill: Option<Uuid>,
) -> std::result::Result<(), Fault> {
    if BankDocumentTarget::from_pair(invoice, bill).is_none() {
        return Err(Fault::value_error(
            "Provide exactly one of invoice_id or bill_id",
        ));
    }
    Ok(())
}

fn target(invoice: Option<Uuid>, bill: Option<Uuid>) -> Result<BankDocumentTarget> {
    BankDocumentTarget::from_pair(invoice, bill)
        .ok_or_else(|| Error::internal("Missing validated bank document target"))
}

input! {
    pub struct BankSplitRequest {
        pub allocations: Vec<BankSplitAllocation>, [min_length(2)];
    }
}

input! {
    pub struct AutoMatchExpectedTarget {
        pub kind: AutoMatchKind;
        pub document_id: Uuid;
    }
}

#[derive(Default)]
pub struct ExpectedTargets(HashMap<Uuid, AutoMatchTarget>);

impl FromInput for ExpectedTargets {
    type Inner = Self;

    fn schema_ref() -> SchemaRef {
        ObjectBuilder::new()
            .schema_type(Type::Object)
            .additional_properties(Some(AutoMatchExpectedTarget::schema_ref()))
            .property_names(Some(
                ObjectBuilder::new()
                    .schema_type(Type::String)
                    .format(Some(SchemaFormat::KnownFormat(KnownFormat::Uuid))),
            ))
            .into()
    }

    fn collect_schemas(schemas: &mut Vec<(String, SchemaRef)>) {
        AutoMatchExpectedTarget::collect_schemas(schemas);
    }

    fn read(
        value: &Value,
        reader: &mut Reader,
        rule: &dyn Fn(Self) -> std::result::Result<Self, Fault>,
    ) -> Option<Self> {
        let Some(fields) = value.as_object() else {
            reader.refuse(
                value,
                Fault::new("dict_type", "Input should be a valid dictionary"),
            );
            return None;
        };
        let mut targets = HashMap::new();
        for (key, value) in fields {
            let item = reader.within(key.as_str(), |reader| {
                let id = reader.within("[key]", |reader| {
                    Uuid::read(&Value::String(key.clone()), reader, &Ok)
                });
                let target = AutoMatchExpectedTarget::read(value, reader, &Ok);
                Some((id?, target?))
            });
            if let Some((id, target)) = item {
                targets.insert(
                    id,
                    AutoMatchTarget {
                        kind: target.kind,
                        document_id: target.document_id,
                    },
                );
            }
        }
        match rule(Self(targets)) {
            Ok(targets) => Some(targets),
            Err(fault) => {
                reader.refuse(value, fault);
                None
            }
        }
    }
}

input! {
    pub struct AutoMatchConfirmRequest {
        pub line_ids: Vec<Uuid>, [min_length(1)];
        pub expected_targets: ExpectedTargets = ExpectedTargets::default() => factory;
    }
}

#[utoipa::path(tag = "bank-imports", responses((status = 200, body = Vec<BankImportSummary>)))]
#[get("/api/v1/bank-imports")]
async fn list_bank_imports(staff: Staff) -> Reply {
    ok(staff
        .run(Require::STAFF, (), |tx, ()| bank_imports::list(tx))
        .await?)
}

#[utoipa::path(
    tag = "bank-imports",
    request_body(content = BankImportBody, content_type = "multipart/form-data"),
    responses((status = 201, body = BankImportResponse))
)]
#[post("/api/v1/bank-imports")]
async fn upload_bank_import(staff: Staff, form: Form<BankImportForm>) -> Reply {
    created(
        staff
            .run_steps(Require::BOOKS_MUTATE, form, |steps, (form, mut uploads)| {
                let file = uploads
                    .take("file")
                    .ok_or_else(|| Error::internal("Missing validated bank CSV"))?;
                let filename = if file.filename.is_empty() {
                    "import.csv"
                } else {
                    &file.filename
                };
                let saved = steps.tx(|tx| {
                    bank_imports::stage_import(
                        tx,
                        filename,
                        &file.data,
                        form.account_id,
                        Closing {
                            closing_balance_zar: form.closing_balance_zar,
                            closing_date: form.closing_date,
                        },
                    )
                })?;
                steps.tx(|tx| bank_imports::imported_response(tx, saved))
            })
            .await?,
    )
}

#[utoipa::path(tag = "bank-imports", params(BankAccountQuery), responses((status = 200, body = Vec<BankImportLineResponse>)))]
#[get("/api/v1/bank-imports/unmatched-lines")]
async fn list_unmatched_lines(staff: Staff, query: Query<BankAccountQuery>) -> Reply {
    ok(staff
        .run(Require::STAFF, query, |tx, query| {
            bank_imports::list_unmatched(tx, query.account_id)
        })
        .await?)
}

#[utoipa::path(tag = "bank-imports", responses((status = 200, body = Vec<BankUnmatchedCount>)))]
#[get("/api/v1/bank-imports/unmatched-counts")]
async fn list_unmatched_counts(staff: Staff) -> Reply {
    ok(staff
        .run(Require::STAFF, (), |tx, ()| {
            bank_imports::unmatched_counts(tx)
        })
        .await?)
}

#[utoipa::path(tag = "bank-imports", params(StatementBalanceQuery), responses((status = 200, body = Option<BankStatementBalance>)))]
#[get("/api/v1/bank-imports/statement-balance")]
async fn get_bank_statement_balance(staff: Staff, query: Query<StatementBalanceQuery>) -> Reply {
    ok(staff
        .run(Require::STAFF, query, |tx, query| {
            bank_imports::statement_balance(tx, query.account_id)
        })
        .await?)
}

#[utoipa::path(tag = "bank-imports", params(BankAccountQuery), responses((status = 200, body = AutoMatchPreview)))]
#[post("/api/v1/bank-imports/auto-match/preview")]
async fn preview_auto_match(staff: Staff, query: Query<BankAccountQuery>) -> Reply {
    ok(staff
        .run(Require::STAFF, query, |tx, query| {
            bank_match::auto_preview(tx, query.account_id)
        })
        .await?)
}

#[utoipa::path(tag = "bank-imports", responses((status = 200, body = AutoMatchConfirmResult)))]
#[post("/api/v1/bank-imports/auto-match/confirm")]
async fn confirm_auto_match(staff: Staff, body: Json<AutoMatchConfirmRequest>) -> Reply {
    ok(staff
        .run(Require::BOOKS_MUTATE, body, |tx, body| {
            bank_match::auto_confirm(
                tx,
                AutoMatchSelection {
                    line_ids: body.line_ids,
                    expected_targets: body.expected_targets.0,
                },
            )
        })
        .await?)
}

#[utoipa::path(tag = "bank-imports", responses((status = 200, body = BankImportResponse)))]
#[get("/api/v1/bank-imports/{import_id}")]
async fn get_bank_import(staff: Staff, import_id: Path<Uuid>) -> Reply {
    ok(staff
        .run(Require::STAFF, import_id, bank_imports::get)
        .await?)
}

#[utoipa::path(tag = "bank-imports", responses((status = 204, description = "Successful Response")))]
#[delete("/api/v1/bank-imports/{import_id}")]
async fn delete_bank_import(staff: Staff, import_id: Path<Uuid>) -> Reply {
    staff
        .run(Require::BOOKS_MUTATE, import_id, bank_imports::delete)
        .await?;
    no_content()
}

#[utoipa::path(tag = "bank-imports", responses((status = 204, description = "Successful Response")))]
#[patch("/api/v1/bank-imports/{import_id}/statement-closing")]
async fn update_bank_statement_closing(
    staff: Staff,
    import_id: Path<Uuid>,
    body: Json<BankStatementClosing>,
) -> Reply {
    staff
        .run(
            Require::BOOKS_MUTATE,
            (import_id, body),
            |tx, (id, body)| {
                bank_imports::update_closing(
                    tx,
                    id,
                    Closing {
                        closing_balance_zar: body.closing_balance_zar,
                        closing_date: body.closing_date,
                    },
                )
            },
        )
        .await?;
    no_content()
}

#[utoipa::path(tag = "bank-imports", responses((status = 204, description = "Successful Response")))]
#[patch("/api/v1/bank-imports/{import_id}/lines/{line_id}/exclusion")]
async fn set_bank_line_exclusion(
    staff: Staff,
    path: Path<(Uuid, Uuid)>,
    body: Json<BankLineExclusionRequest>,
) -> Reply {
    staff
        .run(
            Require::BOOKS_MUTATE,
            (path, body),
            |tx, ((import, line), body)| {
                bank_imports::set_exclusion(tx, import, line, body.excluded)
            },
        )
        .await?;
    no_content()
}

async fn write_line<I: Input>(
    staff: Staff,
    path: Path<(Uuid, Uuid)>,
    input: I,
    write: impl FnOnce(&mut Tx<'_>, Uuid, Uuid, I::Out) -> Result<()> + Send + 'static,
) -> Reply {
    ok(staff
        .run_steps(
            Require::BOOKS_MUTATE,
            (path, input),
            |steps, ((import, line), body)| {
                steps.tx(|tx| write(tx, import, line, body))?;
                steps.tx(|tx| bank_imports::line_response(tx, import, line))
            },
        )
        .await?)
}

#[utoipa::path(tag = "bank-imports", responses((status = 200, body = BankImportLineResponse)))]
#[post("/api/v1/bank-imports/{import_id}/lines/{line_id}/match")]
async fn match_bank_line(
    staff: Staff,
    path: Path<(Uuid, Uuid)>,
    body: Json<BankImportMatchRequest>,
) -> Reply {
    write_line(staff, path, body, |tx, import, line, body| {
        let target = body
            .payment_id
            .map(MatchTarget::Payment)
            .or_else(|| body.journal_id.map(MatchTarget::Journal))
            .ok_or_else(|| Error::internal("Missing validated bank match target"))?;
        bank_match::stage_match_line(tx, import, line, target)
    })
    .await
}

#[utoipa::path(tag = "bank-imports", responses((status = 200, body = BankMatchCandidates)))]
#[get("/api/v1/bank-imports/{import_id}/lines/{line_id}/match-candidates")]
async fn list_bank_match_candidates(staff: Staff, path: Path<(Uuid, Uuid)>) -> Reply {
    ok(staff
        .run(Require::BOOKS_MUTATE, path, |tx, (import, line)| {
            bank_match::match_candidates(tx, import, line)
        })
        .await?)
}

#[utoipa::path(tag = "bank-imports", responses((status = 200, body = BankImportLineResponse)))]
#[post("/api/v1/bank-imports/{import_id}/lines/{line_id}/match-document")]
async fn match_bank_line_document(
    staff: Staff,
    path: Path<(Uuid, Uuid)>,
    body: Json<BankMatchDocumentRequest>,
) -> Reply {
    ok(staff
        .run(
            Require::BOOKS_MUTATE,
            (path, body),
            |tx, ((import, line), body)| {
                bank_match::match_document(
                    tx,
                    import,
                    line,
                    DocumentMatch {
                        target: target(body.invoice_id, body.bill_id)?,
                        difference_account_id: body.difference_account_id,
                        foreign_amount: body.foreign_amount,
                    },
                )
            },
        )
        .await?)
}

#[utoipa::path(tag = "bank-imports", responses((status = 200, body = BankImportLineResponse)))]
#[post("/api/v1/bank-imports/{import_id}/lines/{line_id}/split")]
async fn split_bank_line(
    staff: Staff,
    path: Path<(Uuid, Uuid)>,
    body: Json<BankSplitRequest>,
) -> Reply {
    ok(staff
        .run(
            Require::BOOKS_MUTATE,
            (path, body),
            |tx, ((import, line), body)| {
                let parts = body
                    .allocations
                    .into_iter()
                    .map(|part| {
                        Ok(SplitAllocation {
                            target: target(part.invoice_id, part.bill_id)?,
                            amount: part.amount,
                        })
                    })
                    .collect::<Result<Vec<_>>>()?;
                bank_match::split_line(tx, import, line, &parts)
            },
        )
        .await?)
}

#[utoipa::path(tag = "bank-imports", responses((status = 200, body = BankImportLineResponse)))]
#[post("/api/v1/bank-imports/{import_id}/lines/{line_id}/apply-rule")]
async fn apply_bank_rule(
    staff: Staff,
    path: Path<(Uuid, Uuid)>,
    body: Json<BankApplyRuleRequest>,
) -> Reply {
    write_line(staff, path, body, |tx, import, line, body| {
        bank_imports::apply_rule(tx, import, line, body.rule_id)
    })
    .await
}

#[utoipa::path(tag = "bank-imports", responses((status = 200, body = BankImportLineResponse)))]
#[post("/api/v1/bank-imports/{import_id}/lines/{line_id}/journal")]
async fn create_bank_line_journal(
    staff: Staff,
    path: Path<(Uuid, Uuid)>,
    body: Json<BankLineJournalRequest>,
) -> Reply {
    write_line(staff, path, body, |tx, import, line, body| {
        bank_imports::create_journal(tx, import, line, body.account_id, body.memo.as_deref())
    })
    .await
}

#[utoipa::path(tag = "bank-imports", responses((status = 200, body = BankImportLineResponse)))]
#[post("/api/v1/bank-imports/{import_id}/lines/{line_id}/recode")]
async fn recode_bank_line(
    staff: Staff,
    path: Path<(Uuid, Uuid)>,
    body: Json<BankRecodeRequest>,
) -> Reply {
    write_line(staff, path, body, |tx, import, line, body| {
        bank_imports::recode(tx, import, line, body.account_id)
    })
    .await
}

#[utoipa::path(tag = "bank-imports", responses((status = 200, body = BankImportLineResponse)))]
#[post("/api/v1/bank-imports/{import_id}/lines/{line_id}/unmatch")]
async fn unmatch_bank_line(staff: Staff, path: Path<(Uuid, Uuid)>) -> Reply {
    write_line(staff, path, (), |tx, import, line, ()| {
        bank_imports::unmatch(tx, import, line)
    })
    .await
}
