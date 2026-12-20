//! Bank coding rule routes.

use actix_web::{delete, get, patch, post};
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    extract::{Json, Path, Query},
    input::{max_length, min_length},
    reply::{Reply, created, no_content, ok},
    session::Staff,
};
use crate::{
    application::bank_rules,
    domain::{
        bank_rules::{BankRuleChange, BankRuleResponse},
        permissions::Require,
    },
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(list_bank_rules)
        .service(create_bank_rule)
        .service(update_bank_rule)
        .service(delete_bank_rule);
}

input! {
    pub struct BankRuleCreate {
        pub bank_account_id: Uuid;
        pub pattern: String, [min_length(1), max_length(128)];
        pub target_account_id: Uuid;
    }
}

input! {
    pub struct BankRuleUpdate {
        pub pattern: Option<String> = None, [min_length(1), max_length(128)];
        pub target_account_id: Option<Uuid> = None;
        pub is_active: Option<bool> = None;
    }
}

input! {
    pub struct BankRuleQuery {
        pub bank_account_id: Option<Uuid> = None;
    }
}

#[utoipa::path(tag = "bank-rules", params(BankRuleQuery), responses((status = 200, body = Vec<BankRuleResponse>)))]
#[get("/api/v1/bank-rules")]
async fn list_bank_rules(staff: Staff, query: Query<BankRuleQuery>) -> Reply {
    ok(staff
        .run(Require::STAFF, query, |tx, query| {
            bank_rules::list(tx, query.bank_account_id)
        })
        .await?)
}

#[utoipa::path(tag = "bank-rules", responses((status = 201, body = BankRuleResponse)))]
#[post("/api/v1/bank-rules")]
async fn create_bank_rule(staff: Staff, body: Json<BankRuleCreate>) -> Reply {
    created(
        staff
            .run_steps(Require::BOOKS_MUTATE, body, |steps, body| {
                let id = steps.tx(|tx| {
                    bank_rules::create(
                        tx,
                        body.bank_account_id,
                        &body.pattern,
                        body.target_account_id,
                    )
                })?;
                steps.tx(|tx| bank_rules::get(tx, id))
            })
            .await?,
    )
}

#[utoipa::path(tag = "bank-rules", responses((status = 200, body = BankRuleResponse)))]
#[patch("/api/v1/bank-rules/{rule_id}")]
async fn update_bank_rule(staff: Staff, rule_id: Path<Uuid>, body: Json<BankRuleUpdate>) -> Reply {
    ok(staff
        .run_steps(
            Require::BOOKS_MUTATE,
            (rule_id, body),
            |steps, (id, body)| {
                steps.tx(|tx| {
                    bank_rules::update(
                        tx,
                        id,
                        BankRuleChange {
                            pattern: body.pattern,
                            target_account_id: body.target_account_id,
                            is_active: body.is_active,
                        },
                    )
                })?;
                steps.tx(|tx| bank_rules::get(tx, id))
            },
        )
        .await?)
}

#[utoipa::path(tag = "bank-rules", responses((status = 204, description = "Successful Response")))]
#[delete("/api/v1/bank-rules/{rule_id}")]
async fn delete_bank_rule(staff: Staff, rule_id: Path<Uuid>) -> Reply {
    staff
        .run(Require::BOOKS_MUTATE, rule_id, bank_rules::delete)
        .await?;
    no_content()
}
