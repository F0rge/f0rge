//! The chart of accounts. Lane i-reports adds `/accounts/{account_id}/ledger`.

use actix_web::{get, patch, post};
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    extract::{Json, Path},
    input::{max_length, min_length},
    reply::{Reply, created, ok},
    session::Staff,
};
use crate::{
    application::accounts,
    domain::{
        accounts::{
            AccountChange, AccountOption, AccountResponse, AccountType, NewAccount, TaxTreatment,
        },
        permissions::Require,
    },
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(list_accounts)
        .service(list_account_options)
        .service(create_account)
        .service(update_account);
}

input! {
    #[derive(Debug)]
    pub struct AccountCreate {
        pub code: String, [min_length(1), max_length(16)];
        pub name: String, [min_length(1)];
        pub r#type: AccountType;
        pub tax_treatment: Option<TaxTreatment> = None;
        pub is_bank: bool = false;
    }
}

input! {
    #[derive(Debug)]
    pub struct AccountUpdate {
        pub name: Option<String> = None, [min_length(1)];
        pub is_archived: Option<bool> = None;
        pub tax_treatment: Option<TaxTreatment> = None;
        pub is_bank: Option<bool> = None;
    }
}

impl From<AccountCreate> for NewAccount {
    fn from(body: AccountCreate) -> Self {
        Self {
            code: body.code,
            name: body.name,
            kind: body.r#type,
            is_system: false,
            is_bank: body.is_bank,
            tax_treatment: body
                .tax_treatment
                .unwrap_or_else(|| body.r#type.default_tax_treatment()),
        }
    }
}

impl From<AccountUpdate> for AccountChange {
    fn from(body: AccountUpdate) -> Self {
        Self {
            name: body.name,
            is_archived: body.is_archived,
            tax_treatment: body.tax_treatment,
            is_bank: body.is_bank,
        }
    }
}

#[utoipa::path(tag = "accounts", responses((status = 200, body = Vec<AccountResponse>)))]
#[get("/api/v1/accounts")]
async fn list_accounts(staff: Staff) -> Reply {
    ok(staff
        .run(Require::STAFF, (), |tx, ()| accounts::list(tx))
        .await?)
}

#[utoipa::path(tag = "accounts", responses((status = 200, body = Vec<AccountOption>)))]
#[get("/api/v1/accounts/options")]
async fn list_account_options(staff: Staff) -> Reply {
    ok(staff
        .run(Require::STAFF, (), |tx, ()| accounts::options(tx))
        .await?)
}

#[utoipa::path(tag = "accounts", responses((status = 201, body = AccountResponse)))]
#[post("/api/v1/accounts")]
async fn create_account(staff: Staff, body: Json<AccountCreate>) -> Reply {
    let account = staff
        .run(Require::BOOKS_MUTATE, body, |tx, new| {
            accounts::create(tx, &new.into())
        })
        .await?;
    created(account)
}

#[utoipa::path(tag = "accounts", responses((status = 200, body = AccountResponse)))]
#[patch("/api/v1/accounts/{account_id}")]
async fn update_account(staff: Staff, id: Path<Uuid>, body: Json<AccountUpdate>) -> Reply {
    ok(staff
        .run(Require::BOOKS_MUTATE, (id, body), |tx, (id, body)| {
            accounts::update(tx, id, body.into())
        })
        .await?)
}
