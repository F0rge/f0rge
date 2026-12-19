//! Seeding the chart of accounts. Lane i-ledger adds the account use cases.

use crate::{
    domain::{
        accounts::{
            AccountType, BANK_ACCOUNT_SEEDS, CATEGORY_ACCOUNTS, CATEGORY_MAPS, CHART_OF_ACCOUNTS,
            CODE_BANK, NewAccount,
        },
        error::Result,
    },
    infrastructure::db::{Tx, accounts},
};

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
