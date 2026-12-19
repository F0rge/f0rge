//! Ledger accounts, and seeding the chart of accounts. Posting to them is in `ledger`.

use rust_decimal::Decimal;
use uuid::Uuid;

use crate::{
    domain::{
        accounts::{
            AccountChange, AccountOption, AccountResponse, AccountType, BANK_ACCOUNT_SEEDS,
            CATEGORY_ACCOUNTS, CATEGORY_MAPS, CHART_OF_ACCOUNTS, CODE_BANK, NewAccount,
            archive_block_reason, require_bank_flag_allowed,
        },
        error::{Error, Found, Result},
    },
    infrastructure::db::{
        Tx,
        accounts::{self, BalanceFilter},
    },
};

/// Every account by code, with its balance.
pub fn list(tx: &mut Tx<'_>) -> Result<Vec<AccountResponse>> {
    let team_id = tx.team_id()?;
    let accounts = accounts::list(tx, team_id)?;
    let mut balances = accounts::balances(tx, &BalanceFilter::default())?;
    Ok(accounts
        .into_iter()
        .map(|account| {
            let balance = balances.remove(&account.id).unwrap_or_default();
            AccountResponse::new(account, balance)
        })
        .collect())
}

pub fn options(tx: &mut Tx<'_>) -> Result<Vec<AccountOption>> {
    let team_id = tx.team_id()?;
    let accounts = accounts::list(tx, team_id)?;
    Ok(accounts.into_iter().map(AccountOption::from).collect())
}

pub fn create(tx: &mut Tx<'_>, new: &NewAccount) -> Result<AccountResponse> {
    if accounts::by_code(tx, &new.code)?.is_some() {
        return Err(Error::conflict("An account with this code already exists"));
    }
    require_bank_flag_allowed(new.kind, new.is_bank)?;
    let now = tx.now();
    // As in Python, the loser of two simultaneous creates gets a 500.
    let id = accounts::insert(tx, new, now)?;
    let team_id = tx.team_id()?;
    let account = accounts::by_id(tx, team_id, id)?.found("Account not found")?;
    Ok(AccountResponse::new(account, Decimal::ZERO))
}

pub fn update(tx: &mut Tx<'_>, id: Uuid, change: AccountChange) -> Result<AccountResponse> {
    let team_id = tx.team_id()?;
    // Postings lock the account for share, so a balance cannot move while it is archived.
    let found = if change.is_archived.is_some() {
        accounts::lock_by_id(tx, team_id, id)?
    } else {
        accounts::by_id(tx, team_id, id)?
    };
    let before = found.found("Account not found")?;
    if change.is_archived == Some(true) {
        let balance = accounts::balance(tx, id)?;
        if let Some(reason) = archive_block_reason(before.is_system, balance) {
            return Err(Error::conflict(reason));
        }
    }
    let mut account = before.clone();
    if let Some(name) = change.name {
        account.name = name;
    }
    if let Some(is_archived) = change.is_archived {
        account.is_archived = is_archived;
    }
    if let Some(tax_treatment) = change.tax_treatment {
        account.tax_treatment = tax_treatment;
    }
    if let Some(is_bank) = change.is_bank {
        require_bank_flag_allowed(account.kind, is_bank)?;
        account.is_bank = is_bank;
    }
    if account != before {
        let now = tx.now();
        account = accounts::save(tx, &before, &account, now)?;
    }
    let balance = accounts::balance(tx, id)?;
    Ok(AccountResponse::new(account, balance))
}

pub fn seed_chart_if_empty(tx: &mut Tx<'_>) -> Result<()> {
    if accounts::count(tx)? == 0 {
        for (code, name, kind) in CHART_OF_ACCOUNTS {
            insert_system(tx, code, name, kind, false)?;
        }
    }
    Ok(())
}

/// Adds one `CHART_OF_ACCOUNTS` account to books that lack it.
pub fn ensure_system_account(tx: &mut Tx<'_>, code: &str) -> Result<()> {
    if accounts::by_code(tx, code)?.is_none()
        && let Some((code, name, kind)) = CHART_OF_ACCOUNTS.iter().find(|entry| entry.0 == code)
    {
        insert_system(tx, code, name, *kind, false)?;
    }
    Ok(())
}

pub fn ensure_category_chart(tx: &mut Tx<'_>) -> Result<()> {
    for (code, name, kind) in CATEGORY_ACCOUNTS {
        if accounts::by_code(tx, code)?.is_none() {
            insert_system(tx, code, name, kind, false)?;
        }
    }
    for codes in &CATEGORY_MAPS {
        if !accounts::has_category_map(tx, codes.category)? {
            let now = tx.now();
            accounts::insert_category_map(tx, codes, now)?;
        }
    }
    Ok(())
}

pub fn ensure_bank_accounts(tx: &mut Tx<'_>) -> Result<()> {
    mark_as_bank(tx, CODE_BANK)?;
    for (code, name) in BANK_ACCOUNT_SEEDS {
        if !mark_as_bank(tx, code)? {
            insert_system(tx, code, name, AccountType::Asset, true)?;
        }
    }
    Ok(())
}

/// Whether the account exists. It is a bank account afterwards.
fn mark_as_bank(tx: &mut Tx<'_>, code: &str) -> Result<bool> {
    let Some(account) = accounts::by_code(tx, code)? else {
        return Ok(false);
    };
    if !account.is_bank {
        let now = tx.now();
        accounts::mark_as_bank(tx, account.id, now)?;
    }
    Ok(true)
}

fn insert_system(
    tx: &mut Tx<'_>,
    code: &str,
    name: &str,
    kind: AccountType,
    is_bank: bool,
) -> Result<()> {
    let now = tx.now();
    accounts::insert(tx, &NewAccount::system(code, name, kind, is_bank), now)?;
    Ok(())
}
