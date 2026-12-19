//! `accounts` and `category_account_maps`: what the chart seed needs. Lane i-ledger adds
//! the rest.

use diesel::{pg::Pg, prelude::*};
use uuid::Uuid;

use super::{
    functions::lower,
    schema::{accounts, category_account_maps},
};
use crate::domain::{
    accounts::{Account, AccountType, CategoryCodes, NewAccount, TaxTreatment},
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

pub fn insert_category_map(
    conn: &mut PgConnection,
    codes: &CategoryCodes,
    now: Timestamp,
) -> QueryResult<()> {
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
        .execute(conn)?;
    Ok(())
}
