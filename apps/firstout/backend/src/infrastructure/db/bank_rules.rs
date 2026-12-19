//! Bank coding rule queries under RLS.

use chrono::NaiveDateTime;
use diesel::prelude::*;
use uuid::Uuid;

use super::schema::bank_rules as r;
use crate::domain::{
    bank_rules::{BankRuleChange, BankRuleResponse},
    time::Timestamp,
};

#[derive(Queryable, Selectable)]
#[diesel(table_name = r)]
struct RuleRow {
    id: Uuid,
    bank_account_id: Uuid,
    pattern: String,
    target_account_id: Uuid,
    is_active: bool,
    created_at: NaiveDateTime,
    updated_at: NaiveDateTime,
}

impl From<RuleRow> for BankRuleResponse {
    fn from(row: RuleRow) -> Self {
        Self {
            id: row.id,
            bank_account_id: row.bank_account_id,
            pattern: row.pattern,
            target_account_id: row.target_account_id,
            is_active: row.is_active,
            created_at: row.created_at.into(),
            updated_at: row.updated_at.into(),
        }
    }
}

pub fn list(
    conn: &mut PgConnection,
    account_id: Option<Uuid>,
    active_only: bool,
) -> QueryResult<Vec<BankRuleResponse>> {
    let mut query = r::table
        .select(RuleRow::as_select())
        .order((r::created_at, r::id))
        .into_boxed();
    if let Some(account) = account_id {
        query = query.filter(r::bank_account_id.eq(account));
    }
    if active_only {
        query = query.filter(r::is_active);
    }
    query
        .load::<RuleRow>(conn)
        .map(|rows| rows.into_iter().map(Into::into).collect())
}

pub fn by_id(conn: &mut PgConnection, id: Uuid) -> QueryResult<Option<BankRuleResponse>> {
    r::table
        .find(id)
        .select(RuleRow::as_select())
        .first(conn)
        .optional()
        .map(|row| row.map(Into::into))
}

pub fn has_pattern(
    conn: &mut PgConnection,
    account: Uuid,
    pattern: &str,
    excluding: Option<Uuid>,
) -> QueryResult<bool> {
    let mut query = r::table
        .filter(r::bank_account_id.eq(account))
        .filter(r::pattern.eq(pattern))
        .into_boxed();
    if let Some(id) = excluding {
        query = query.filter(r::id.ne(id));
    }
    diesel::select(diesel::dsl::exists(query)).get_result(conn)
}

pub fn insert(
    conn: &mut PgConnection,
    bank: Uuid,
    pattern: &str,
    target: Uuid,
    now: Timestamp,
) -> QueryResult<BankRuleResponse> {
    diesel::insert_into(r::table)
        .values((
            r::id.eq(Uuid::new_v4()),
            r::bank_account_id.eq(bank),
            r::pattern.eq(pattern),
            r::target_account_id.eq(target),
            r::is_active.eq(true),
            r::created_at.eq(*now),
            r::updated_at.eq(*now),
        ))
        .returning(RuleRow::as_returning())
        .get_result(conn)
        .map(Into::into)
}

pub fn update(
    conn: &mut PgConnection,
    before: BankRuleResponse,
    change: BankRuleChange,
    now: Timestamp,
) -> QueryResult<BankRuleResponse> {
    let pattern = change.pattern.filter(|value| *value != before.pattern);
    let account = change
        .target_account_id
        .filter(|value| *value != before.target_account_id);
    let active = change.is_active.filter(|value| *value != before.is_active);
    if pattern.is_none() && account.is_none() && active.is_none() {
        return Ok(before);
    }
    diesel::update(r::table.find(before.id))
        .set((
            pattern.map(|v| r::pattern.eq(v)),
            account.map(|v| r::target_account_id.eq(v)),
            active.map(|v| r::is_active.eq(v)),
            r::updated_at.eq(*now),
        ))
        .returning(RuleRow::as_returning())
        .get_result(conn)
        .map(Into::into)
}

pub fn delete(conn: &mut PgConnection, id: Uuid) -> QueryResult<()> {
    diesel::delete(r::table.find(id)).execute(conn)?;
    Ok(())
}
