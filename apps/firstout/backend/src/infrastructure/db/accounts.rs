//! `accounts` and their balances, and `category_account_maps`.

use std::collections::HashMap;

use chrono::NaiveDate;
use diesel::{dsl::sum, pg::Pg, prelude::*};
use rust_decimal::Decimal;
use uuid::Uuid;

use super::{
    functions::lower,
    journals::in_scope,
    rows::row,
    schema::{accounts, category_account_maps, journal_entries, journal_lines},
};
use crate::domain::{
    accounts::{Account, AccountType, CategoryCodes, NewAccount, TaxTreatment},
    category_accounts::CategoryAccountMap,
    journals::{JournalScope, JournalStatus},
    time::Timestamp,
};

#[derive(Queryable, Selectable)]
#[diesel(table_name = accounts)]
#[diesel(check_for_backend(Pg))]
struct AccountRow {
    id: Uuid,
    code: String,
    name: String,
    type_: AccountType,
    is_system: bool,
    is_archived: bool,
    is_bank: bool,
    tax_treatment: TaxTreatment,
    created_at: Timestamp,
    updated_at: Timestamp,
}

impl From<AccountRow> for Account {
    fn from(row: AccountRow) -> Self {
        Self {
            id: row.id,
            code: row.code,
            name: row.name,
            kind: row.type_,
            is_system: row.is_system,
            is_archived: row.is_archived,
            is_bank: row.is_bank,
            tax_treatment: row.tax_treatment,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

pub fn count(conn: &mut PgConnection) -> QueryResult<i64> {
    accounts::table.count().get_result(conn)
}

pub fn by_code(conn: &mut PgConnection, code: &str) -> QueryResult<Option<Account>> {
    let found = accounts::table
        .filter(accounts::code.eq(code))
        .select(AccountRow::as_select())
        .first(conn)
        .optional()?;
    Ok(found.map(Account::from))
}

/// The accounts with these codes, in no order.
pub fn list_by_codes(conn: &mut PgConnection, codes: &[&str]) -> QueryResult<Vec<Account>> {
    let rows = accounts::table
        .filter(accounts::code.eq_any(codes))
        .select(AccountRow::as_select())
        .load(conn)?;
    Ok(rows.into_iter().map(Account::from).collect())
}

/// Every account by code.
pub fn list(conn: &mut PgConnection, team_id: Uuid) -> QueryResult<Vec<Account>> {
    let rows = accounts::table
        .filter(accounts::team_id.eq(team_id))
        .order(accounts::code)
        .select(AccountRow::as_select())
        .load(conn)?;
    Ok(rows.into_iter().map(Account::from).collect())
}

pub fn by_id(conn: &mut PgConnection, team_id: Uuid, id: Uuid) -> QueryResult<Option<Account>> {
    let found = accounts::table
        .filter(accounts::id.eq(id).and(accounts::team_id.eq(team_id)))
        .select(AccountRow::as_select())
        .first(conn)
        .optional()?;
    Ok(found.map(Account::from))
}

/// The account as it is now, kept from others until the transaction ends.
pub fn lock_by_id(
    conn: &mut PgConnection,
    team_id: Uuid,
    id: Uuid,
) -> QueryResult<Option<Account>> {
    let found = accounts::table
        .filter(accounts::id.eq(id).and(accounts::team_id.eq(team_id)))
        .select(AccountRow::as_select())
        .for_update()
        .first(conn)
        .optional()?;
    Ok(found.map(Account::from))
}

/// The accounts a posting names, in the order of their IDs and locked so that none can be
/// archived meanwhile. FOR SHARE lets postings overlap. Missing ones are left out.
pub fn lock_for_posting(
    conn: &mut PgConnection,
    team_id: Uuid,
    ids: &[Uuid],
) -> QueryResult<Vec<Account>> {
    let rows = accounts::table
        .filter(accounts::id.eq_any(ids).and(accounts::team_id.eq(team_id)))
        .order(accounts::id)
        .select(AccountRow::as_select())
        .for_share()
        .load(conn)?;
    Ok(rows.into_iter().map(Account::from).collect())
}

/// `lock_for_posting` for accounts named by code.
pub fn lock_for_posting_by_code(
    conn: &mut PgConnection,
    team_id: Uuid,
    codes: &[&str],
) -> QueryResult<Vec<Account>> {
    let rows = accounts::table
        .filter(
            accounts::code
                .eq_any(codes)
                .and(accounts::team_id.eq(team_id)),
        )
        .order(accounts::id)
        .select(AccountRow::as_select())
        .for_share()
        .load(conn)?;
    Ok(rows.into_iter().map(Account::from).collect())
}

/// Which postings a balance counts. `Default` is all of them.
#[derive(Debug, Clone, Default)]
pub struct BalanceFilter {
    pub account_ids: Option<Vec<Uuid>>,
    pub from: Option<NaiveDate>,
    pub as_of: Option<NaiveDate>,
    pub scope: JournalScope,
}

/// Debits less credits per account, drafts left out. Accounts without postings are absent;
/// those that net to zero are there.
pub fn balances(
    conn: &mut PgConnection,
    filter: &BalanceFilter,
) -> QueryResult<HashMap<Uuid, Decimal>> {
    let mut query = journal_lines::table
        .inner_join(journal_entries::table.on(journal_lines::entry_id.eq(journal_entries::id)))
        .filter(journal_entries::status.ne(JournalStatus::Draft))
        .filter(in_scope(filter.scope))
        .group_by(journal_lines::account_id)
        .select((
            journal_lines::account_id,
            sum(journal_lines::debit_zar - journal_lines::credit_zar),
        ))
        .into_boxed();
    if let Some(ids) = &filter.account_ids {
        query = query.filter(journal_lines::account_id.eq_any(ids));
    }
    if let Some(from) = filter.from {
        query = query.filter(journal_entries::entry_date.ge(from));
    }
    if let Some(as_of) = filter.as_of {
        query = query.filter(journal_entries::entry_date.le(as_of));
    }
    let rows: Vec<(Uuid, Option<Decimal>)> = query.load(conn)?;
    let nets = rows.into_iter();
    Ok(nets
        .map(|(id, net)| (id, net.unwrap_or_default()))
        .collect())
}

pub fn balance(conn: &mut PgConnection, id: Uuid) -> QueryResult<Decimal> {
    let filter = BalanceFilter {
        account_ids: Some(vec![id]),
        ..BalanceFilter::default()
    };
    Ok(balances(conn, &filter)?.remove(&id).unwrap_or_default())
}

pub fn insert(conn: &mut PgConnection, account: &NewAccount, now: Timestamp) -> QueryResult<Uuid> {
    let id = Uuid::new_v4();
    diesel::insert_into(accounts::table)
        .values((
            accounts::id.eq(id),
            accounts::code.eq(&account.code),
            accounts::name.eq(&account.name),
            accounts::type_.eq(account.kind),
            accounts::is_system.eq(account.is_system),
            accounts::is_archived.eq(false),
            accounts::is_bank.eq(account.is_bank),
            accounts::tax_treatment.eq(account.tax_treatment),
            accounts::created_at.eq(now),
            accounts::updated_at.eq(now),
        ))
        .execute(conn)?;
    Ok(id)
}

/// Writes the fields that differ from `before`, and no other. Call it only when one does,
/// because it moves `updated_at`.
pub fn save(
    conn: &mut PgConnection,
    before: &Account,
    account: &Account,
    now: Timestamp,
) -> QueryResult<Account> {
    diesel::update(accounts::table.find(account.id))
        .set((
            (before.name != account.name).then(|| accounts::name.eq(&account.name)),
            (before.is_archived != account.is_archived)
                .then(|| accounts::is_archived.eq(account.is_archived)),
            (before.tax_treatment != account.tax_treatment)
                .then(|| accounts::tax_treatment.eq(account.tax_treatment)),
            (before.is_bank != account.is_bank).then(|| accounts::is_bank.eq(account.is_bank)),
            accounts::updated_at.eq(now),
        ))
        .returning(AccountRow::as_returning())
        .get_result(conn)
        .map(Account::from)
}

pub fn mark_as_bank(conn: &mut PgConnection, id: Uuid, now: Timestamp) -> QueryResult<()> {
    diesel::update(accounts::table.find(id))
        .set((accounts::is_bank.eq(true), accounts::updated_at.eq(now)))
        .execute(conn)?;
    Ok(())
}

pub fn has_category_map(conn: &mut PgConnection, category: &str) -> QueryResult<bool> {
    let found: Option<Uuid> = category_account_maps::table
        .filter(lower(category_account_maps::category).eq(category.to_lowercase()))
        .select(category_account_maps::id)
        .first(conn)
        .optional()?;
    Ok(found.is_some())
}

row! {
    struct CategoryMapRow in category_account_maps for CategoryAccountMap {
        id: Uuid,
        category: String,
        sales_code: String,
        cogs_code: String,
        stock_adj_code: String,
        count_var_code: String,
        created_at: Timestamp,
        updated_at: Timestamp,
    }
}

/// By category name.
pub fn list_category_maps(conn: &mut PgConnection) -> QueryResult<Vec<CategoryAccountMap>> {
    let rows = category_account_maps::table
        .order(category_account_maps::category)
        .select(CategoryMapRow::as_select())
        .load(conn)?;
    Ok(rows.into_iter().map(CategoryAccountMap::from).collect())
}

/// The map of a category, whatever its capitals.
pub fn category_map(
    conn: &mut PgConnection,
    category: &str,
) -> QueryResult<Option<CategoryAccountMap>> {
    let found = category_account_maps::table
        .filter(lower(category_account_maps::category).eq(category.to_lowercase()))
        .select(CategoryMapRow::as_select())
        .first(conn)
        .optional()?;
    Ok(found.map(CategoryAccountMap::from))
}

pub fn insert_category_map(
    conn: &mut PgConnection,
    codes: &CategoryCodes<'_>,
    now: Timestamp,
) -> QueryResult<CategoryAccountMap> {
    diesel::insert_into(category_account_maps::table)
        .values((
            category_account_maps::id.eq(Uuid::new_v4()),
            category_account_maps::category.eq(codes.category),
            category_account_maps::sales_code.eq(codes.sales),
            category_account_maps::cogs_code.eq(codes.cogs),
            category_account_maps::stock_adj_code.eq(codes.stock_adjustment),
            category_account_maps::count_var_code.eq(codes.count_variance),
            category_account_maps::created_at.eq(now),
            category_account_maps::updated_at.eq(now),
        ))
        .returning(CategoryMapRow::as_returning())
        .get_result(conn)
        .map(CategoryAccountMap::from)
}

/// Writes the fields of `map` that `codes` changes. Call it only when one differs.
pub fn save_category_map(
    conn: &mut PgConnection,
    map: &CategoryAccountMap,
    codes: &CategoryCodes<'_>,
    now: Timestamp,
) -> QueryResult<CategoryAccountMap> {
    let before = map.codes();
    diesel::update(category_account_maps::table.find(map.id))
        .set((
            (before.category != codes.category)
                .then(|| category_account_maps::category.eq(codes.category)),
            (before.sales != codes.sales)
                .then(|| category_account_maps::sales_code.eq(codes.sales)),
            (before.cogs != codes.cogs).then(|| category_account_maps::cogs_code.eq(codes.cogs)),
            (before.stock_adjustment != codes.stock_adjustment)
                .then(|| category_account_maps::stock_adj_code.eq(codes.stock_adjustment)),
            (before.count_variance != codes.count_variance)
                .then(|| category_account_maps::count_var_code.eq(codes.count_variance)),
            category_account_maps::updated_at.eq(now),
        ))
        .returning(CategoryMapRow::as_returning())
        .get_result(conn)
        .map(CategoryAccountMap::from)
}
