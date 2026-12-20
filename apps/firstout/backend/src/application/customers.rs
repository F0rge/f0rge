//! Customers with their balances.

use uuid::Uuid;

use super::draft_reprice;
use crate::{
    domain::{
        customer_match::{DuplicateKeys, DuplicateMatch, NAME_UNIQUE_INDEX},
        customers::{
            CREDIT_OVERRIDE_KEYS, Customer, CustomerAccount, CustomerChange, CustomerSummary,
            DraftDocumentCounts, NewCustomer,
        },
        error::{Error, Found, Result},
        party_archive::PartyArchiveCounts,
        permissions::SALES_CUSTOMERS,
    },
    infrastructure::db::{IntegrityViolation, Tx, customers, price_lists},
};

/// Which customers a list shows. A filter left out keeps both kinds.
#[derive(Debug, Clone, Default)]
pub struct CustomerFilter {
    pub overdue: Option<bool>,
    pub active_layby: Option<bool>,
    pub on_hold: Option<bool>,
    pub search: Option<String>,
    pub archived: bool,
}

pub fn list(tx: &mut Tx<'_>, filter: &CustomerFilter) -> Result<Vec<CustomerAccount>> {
    let team_id = tx.team_id()?;
    let found = customers::list(tx, team_id, filter.search.as_deref(), filter.archived)?;
    let mut accounts = with_balances(tx, found)?;
    let keeps = |wanted: Option<bool>, value: bool| wanted.is_none_or(|wanted| wanted == value);
    accounts.retain(|account| {
        keeps(filter.overdue, account.invoices.overdue_count > 0)
            && keeps(filter.active_layby, account.laybys.active_count > 0)
            && keeps(filter.on_hold, account.customer.on_hold)
    });
    Ok(accounts)
}

pub fn list_options(tx: &mut Tx<'_>, archived: Option<bool>) -> Result<Vec<CustomerSummary>> {
    let team_id = tx.team_id()?;
    Ok(customers::list_summaries(tx, team_id, archived)?)
}

/// In no particular order.
pub fn list_by_ids(tx: &mut Tx<'_>, ids: &[Uuid]) -> Result<Vec<CustomerAccount>> {
    let team_id = tx.team_id()?;
    let found = customers::list_by_ids(tx, team_id, ids)?;
    with_balances(tx, found)
}

pub fn archive_counts(tx: &mut Tx<'_>) -> Result<PartyArchiveCounts> {
    let team_id = tx.team_id()?;
    Ok(customers::archive_counts(tx, team_id)?)
}

pub fn find_duplicates(tx: &mut Tx<'_>, keys: &DuplicateKeys) -> Result<Vec<DuplicateMatch>> {
    if keys.is_empty() {
        return Ok(Vec::new());
    }
    let team_id = tx.team_id()?;
    let found = customers::possible_duplicates(tx, team_id, keys)?;
    let matches = found.into_iter().map(|customer| DuplicateMatch {
        matched_fields: keys.matched_fields(&customer),
        id: customer.id,
        name: customer.name,
        is_archived: customer.is_archived,
        email: customer.email,
        phone: customer.phone,
    });
    Ok(matches
        .filter(|found| !found.matched_fields.is_empty())
        .collect())
}

pub fn get(tx: &mut Tx<'_>, id: Uuid) -> Result<CustomerAccount> {
    let customer = find(tx, id)?;
    with_balance(tx, customer)
}

pub fn create(tx: &mut Tx<'_>, new: &NewCustomer) -> Result<CustomerAccount> {
    require_assignable_list(tx, new.price_list_id)?;
    let now = tx.now();
    let customer = tx.recover_integrity(
        |tx| Ok(customers::insert(tx, new, now)?),
        |_, violation| Err(refusal(violation, "created")),
    )?;
    with_balance(tx, customer)
}

/// Who may change which fields depends on the fields: see `CustomerChange`.
pub fn update(tx: &mut Tx<'_>, id: Uuid, change: &CustomerChange) -> Result<CustomerAccount> {
    let before = find(tx, id)?;
    require_change_permissions(tx, change)?;
    let mut customer = before.clone();
    change.apply_profile(&mut customer)?;
    if customer.price_list_id != before.price_list_id {
        require_assignable_list(tx, customer.price_list_id)?;
    }
    change.apply_credit(&mut customer)?;
    let customer = save(tx, &before, customer)?;
    let reclassified = customer.price_classification != before.price_classification;
    // The top-level write is durable before building the response, which can fail.
    // The workspace stages the matching record outcome in this same transaction.
    tx.checkpoint()?;
    let mut account = get(tx, id)?;
    if reclassified {
        account.drafts = draft_reprice::count(tx, id)?;
    }
    Ok(account)
}

/// The record workspace checks a bulk edit with this before it starts.
pub fn require_change_permissions(tx: &Tx<'_>, change: &CustomerChange) -> Result<()> {
    if change.touches_profile() && !tx.may(SALES_CUSTOMERS) {
        return Err(Error::forbidden("Customer profile permission required"));
    }
    if change.touches_credit() && !CREDIT_OVERRIDE_KEYS.iter().any(|key| tx.may(key)) {
        return Err(Error::forbidden(
            "Credit fields require additional permission",
        ));
    }
    Ok(())
}

pub fn set_archived(tx: &mut Tx<'_>, id: Uuid, is_archived: bool) -> Result<CustomerAccount> {
    let before = find(tx, id)?;
    if before.is_archived != is_archived {
        // Only profile edits translate constraint failures to customer conflicts.
        // Leave the original archive error for the workspace's per-record receipt.
        let customer = Customer {
            is_archived,
            ..before.clone()
        };
        let now = tx.now();
        customers::save(tx, &before, &customer, now)?;
    }
    tx.checkpoint()?;
    get(tx, id)
}

fn find(tx: &mut Tx<'_>, id: Uuid) -> Result<Customer> {
    let team_id = tx.team_id()?;
    customers::by_id(tx, team_id, id)?.found("Customer not found")
}

fn save(tx: &mut Tx<'_>, before: &Customer, customer: Customer) -> Result<Customer> {
    if customer == *before {
        return Ok(customer);
    }
    let now = tx.now();
    tx.recover_integrity(
        |tx| Ok(customers::save(tx, before, &customer, now)?),
        |_, violation| Err(refusal(violation, "updated")),
    )
}

fn refusal(violation: &IntegrityViolation, action: &str) -> Error {
    let same_name = violation.constraint.as_deref() == Some(NAME_UNIQUE_INDEX);
    if same_name {
        Error::conflict("A customer with this name already exists")
    } else {
        Error::conflict(format!("Customer could not be {action}"))
    }
}

/// Locks the list until the assignment commits, so it cannot be deleted meanwhile.
fn require_assignable_list(tx: &mut Tx<'_>, price_list_id: Option<Uuid>) -> Result<()> {
    let Some(id) = price_list_id else {
        return Ok(());
    };
    let list = price_lists::lock(tx, id)?.found("Price list not found")?;
    if list.is_archived {
        return Err(Error::validation(
            "Restore the price list before assigning it to a customer",
        ));
    }
    Ok(())
}

fn with_balances(tx: &mut Tx<'_>, found: Vec<Customer>) -> Result<Vec<CustomerAccount>> {
    let ids: Vec<Uuid> = found.iter().map(|customer| customer.id).collect();
    let today = tx.today();
    let mut invoices = customers::invoice_totals(tx, &ids, today)?;
    let mut laybys = customers::layby_totals(tx, &ids)?;
    Ok(found
        .into_iter()
        .map(|customer| CustomerAccount {
            invoices: invoices.remove(&customer.id).unwrap_or_default(),
            laybys: laybys.remove(&customer.id).unwrap_or_default(),
            drafts: DraftDocumentCounts::default(),
            customer,
        })
        .collect())
}

fn with_balance(tx: &mut Tx<'_>, customer: Customer) -> Result<CustomerAccount> {
    let account = with_balances(tx, vec![customer])?.pop();
    account.found("Customer not found")
}
