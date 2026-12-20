//! Bank rules use the ledger's account coding restrictions.

use uuid::Uuid;

use crate::{
    domain::{
        bank_rules::{BankRuleChange, BankRuleResponse, normalize_pattern},
        error::{Error, Found, Result},
    },
    infrastructure::db::{OnIntegrity, Tx, accounts, bank_rules as rules},
};

pub fn list(tx: &mut Tx<'_>, account: Option<Uuid>) -> Result<Vec<BankRuleResponse>> {
    Ok(rules::list(tx, account, false)?)
}

pub fn create(tx: &mut Tx<'_>, bank: Uuid, pattern: &str, target: Uuid) -> Result<Uuid> {
    let pattern = normalize_pattern(pattern)?;
    let team = tx.team_id()?;
    let account = accounts::by_id(tx, team, bank)?.found("Account not found")?;
    if !account.is_bank {
        return Err(Error::validation(
            "Account is not a bank reconciliation target",
        ));
    }
    require_target(tx, bank, target)?;
    require_unique(tx, bank, pattern, None)?;
    let now = tx.now();
    tx.unit_of_work(|tx| Ok(rules::insert(tx, bank, pattern, target, now)?))
        .on_integrity(pattern_conflict)
}

pub fn update(tx: &mut Tx<'_>, id: Uuid, mut change: BankRuleChange) -> Result<()> {
    let before = get(tx, id)?;
    if let Some(pattern) = &change.pattern {
        let pattern = normalize_pattern(pattern)?;
        require_unique(tx, before.bank_account_id, pattern, Some(id))?;
        change.pattern = Some(pattern.to_owned());
    }
    if let Some(target) = change.target_account_id {
        require_target(tx, before.bank_account_id, target)?;
    }
    let now = tx.now();
    tx.unit_of_work(|tx| Ok(rules::update(tx, before, change, now)?))
        .on_integrity(pattern_conflict)
}

pub fn get(tx: &mut Tx<'_>, id: Uuid) -> Result<BankRuleResponse> {
    rules::by_id(tx, id)?.found("Bank rule not found")
}

pub fn delete(tx: &mut Tx<'_>, id: Uuid) -> Result<()> {
    get(tx, id)?;
    Ok(rules::delete(tx, id)?)
}

fn require_target(tx: &mut Tx<'_>, bank: Uuid, id: Uuid) -> Result<()> {
    let team = tx.team_id()?;
    let account = accounts::by_id(tx, team, id)?.found("Account not found")?;
    if account.id == bank {
        return Err(Error::validation(
            "Target account cannot be the bank account",
        ));
    }
    account.require_bank_coding()
}

fn require_unique(
    tx: &mut Tx<'_>,
    bank: Uuid,
    pattern: &str,
    excluding: Option<Uuid>,
) -> Result<()> {
    if rules::has_pattern(tx, bank, pattern, excluding)? {
        return Err(pattern_conflict());
    }
    Ok(())
}

fn pattern_conflict() -> Error {
    Error::conflict("A bank rule with this pattern already exists")
}
