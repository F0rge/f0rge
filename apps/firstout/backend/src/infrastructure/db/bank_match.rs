//! Candidate queries use the posted amount on the selected bank account.

use chrono::NaiveDate;
use diesel::{
    pg::Pg,
    prelude::*,
    query_builder::{BoxedSqlQuery, SqlQuery},
    sql_types::{Array, Bool, Date, Nullable, Numeric, Text, Uuid as SqlUuid},
};
use rust_decimal::Decimal;
use uuid::Uuid;

use super::schema::{bills, journal_entries, journal_lines, payments, tax_invoices};
use crate::domain::{bank_imports::BankMatchCandidate, payments::PaymentDirection};

#[derive(Debug, Selectable, Queryable)]
#[diesel(table_name = payments)]
pub struct SuggestiblePayment {
    pub id: Uuid,
    pub payment_number: String,
    pub amount_zar: Decimal,
    pub direction: PaymentDirection,
    pub paid_on: NaiveDate,
}

impl SuggestiblePayment {
    pub fn signed_amount(&self) -> Decimal {
        match self.direction {
            PaymentDirection::In => self.amount_zar,
            PaymentDirection::Out => -self.amount_zar,
        }
    }
}

pub fn suggestion_payments(
    conn: &mut PgConnection,
    team: Uuid,
    amounts: &[Decimal],
) -> QueryResult<Vec<SuggestiblePayment>> {
    if amounts.is_empty() {
        return Ok(Vec::new());
    }
    payments::table
        .filter(payments::team_id.eq(team))
        .filter(payments::voided_at.is_null())
        .filter(payments::is_reconciled.eq(false))
        .filter(payments::amount_zar.eq_any(amounts))
        .select(SuggestiblePayment::as_select())
        .load(conn)
}

#[derive(QueryableByName)]
struct PaymentNumber {
    #[diesel(sql_type = Text)]
    number: String,
}

pub fn referenced_numbers(
    conn: &mut PgConnection,
    team: Uuid,
    tokens: &[String],
) -> QueryResult<Vec<String>> {
    if tokens.is_empty() {
        return Ok(Vec::new());
    }
    // A reference to a voided or already reconciled payment also blocks auto-posting.
    // Read the numbers only. Such payments must not enter the suggestion pool.
    diesel::sql_query(
        "SELECT payment_number AS number FROM payments
        WHERE team_id = $1 AND upper(btrim(payment_number)) = ANY($2)",
    )
    .bind::<SqlUuid, _>(team)
    .bind::<Array<Text>, _>(tokens)
    .load::<PaymentNumber>(conn)
    .map(|rows| rows.into_iter().map(|row| row.number).collect())
}

macro_rules! movements {
    ($select:literal) => {
        concat!(
            "WITH movements AS (
                SELECT je.id, je.document_id, je.document_type,
                       sum(jl.debit_zar - jl.credit_zar) AS amount,
                       EXISTS (
                           SELECT 1 FROM bank_import_lines line
                           JOIN bank_imports statement ON statement.id = line.import_id
                           WHERE line.team_id = $1 AND statement.team_id = $1
                             AND statement.account_id = $2 AND line.matched_journal_id = je.id
                       ) AS used
                FROM journal_entries je JOIN journal_lines jl ON jl.entry_id = je.id
                WHERE je.team_id = $1 AND jl.team_id = $1
                  AND je.status = 'posted' AND jl.account_id = $2
                  AND ($4 IS NULL OR (je.document_type = 'payment' AND je.document_id = $4))
                  AND ($5 IS NULL OR je.id = $5)
                GROUP BY je.id
            ) ",
            $select
        )
    };
}

macro_rules! eligible_payments {
    () => {
        "SELECT document_id FROM movements WHERE document_type = 'payment'
         GROUP BY document_id HAVING sum(amount) = $3 AND NOT bool_or(used)"
    };
}

fn bind_movement(
    sql: &str,
    team: Uuid,
    account: Uuid,
    amount: Decimal,
    payment: Option<Uuid>,
    journal: Option<Uuid>,
) -> BoxedSqlQuery<'static, Pg, SqlQuery> {
    diesel::sql_query(sql)
        .into_boxed()
        .bind::<SqlUuid, _>(team)
        .bind::<SqlUuid, _>(account)
        .bind::<Numeric, _>(amount)
        .bind::<Nullable<SqlUuid>, _>(payment)
        .bind::<Nullable<SqlUuid>, _>(journal)
}

#[derive(QueryableByName)]
struct Eligible {
    #[diesel(sql_type = Bool)]
    eligible: bool,
}

pub fn payment_posted(
    conn: &mut PgConnection,
    team: Uuid,
    account: Uuid,
    payment: Uuid,
    amount: Decimal,
) -> QueryResult<bool> {
    let sql = concat!(
        movements!("SELECT EXISTS ("),
        eligible_payments!(),
        ") AS eligible"
    );
    let found = bind_movement(sql, team, account, amount, Some(payment), None)
        .get_result::<Eligible>(conn)?;
    Ok(found.eligible)
}

pub fn journal_target(
    conn: &mut PgConnection,
    team: Uuid,
    id: Uuid,
) -> QueryResult<Option<Option<Uuid>>> {
    #[derive(QueryableByName)]
    struct Target {
        #[diesel(sql_type = Nullable<SqlUuid>)]
        payment: Option<Uuid>,
    }
    diesel::sql_query(
        "SELECT (
        SELECT p.id FROM payments p
        WHERE p.id = je.document_id AND p.team_id = je.team_id AND je.document_type = 'payment'
        ) AS payment FROM journal_entries je WHERE je.team_id = $1 AND je.id = $2",
    )
    .bind::<SqlUuid, _>(team)
    .bind::<SqlUuid, _>(id)
    .get_result::<Target>(conn)
    .optional()
    .map(|row| row.map(|target| target.payment))
}

pub fn lock_eligible_journal(
    conn: &mut PgConnection,
    team: Uuid,
    account: Uuid,
    journal: Uuid,
    amount: Decimal,
) -> QueryResult<bool> {
    let locked = journal_entries::table
        .find(journal)
        .filter(journal_entries::team_id.eq(team))
        .select(journal_entries::id)
        .for_update()
        .first::<Uuid>(conn)
        .optional()?;
    if locked.is_none() {
        return Ok(false);
    }
    // A new statement after the lock sees the match committed by a competing request.
    let sql = movements!(
        "SELECT EXISTS (SELECT id FROM movements WHERE amount = $3 AND NOT used) AS eligible"
    );
    let row = bind_movement(sql, team, account, amount, None, Some(journal))
        .get_result::<Eligible>(conn)?;
    Ok(row.eligible)
}

#[derive(QueryableByName)]
struct Candidate {
    #[diesel(sql_type = SqlUuid)]
    id: Uuid,
    #[diesel(sql_type = Nullable<Text>)]
    number: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    description: Option<String>,
    #[diesel(sql_type = Date)]
    posted_on: NaiveDate,
}

impl Candidate {
    fn response(self, amount: Decimal) -> BankMatchCandidate {
        BankMatchCandidate {
            id: self.id,
            number: self.number,
            description: self.description,
            posted_on: self.posted_on,
            amount_zar: amount,
        }
    }
}

pub fn manual_candidates(
    conn: &mut PgConnection,
    team: Uuid,
    account: Uuid,
    amount: Decimal,
) -> QueryResult<(Vec<BankMatchCandidate>, Vec<BankMatchCandidate>)> {
    let sql = concat!(
        movements!("SELECT p.id, p.payment_number AS number, p.reference AS description, p.paid_on AS posted_on
        FROM payments p WHERE p.team_id = $1 AND p.voided_at IS NULL AND NOT p.is_reconciled
          AND CASE WHEN p.direction = 'in' THEN p.amount_zar ELSE -p.amount_zar END = $3
          AND p.id IN ("),
        eligible_payments!(),
        ") ORDER BY p.paid_on DESC, p.payment_number DESC, p.id"
    );
    let payments = bind_movement(sql, team, account, amount, None, None).load::<Candidate>(conn)?;
    let journals = bind_movement(movements!(
        "SELECT je.id, je.journal_number AS number, je.memo AS description, je.entry_date AS posted_on
        FROM journal_entries je JOIN movements m ON m.id = je.id
        WHERE m.amount = $3 AND NOT m.used AND NOT EXISTS (
            SELECT 1 FROM payments p WHERE p.id = je.document_id AND p.team_id = je.team_id
            AND je.document_type = 'payment'
        ) ORDER BY je.entry_date DESC, je.journal_number DESC NULLS LAST, je.id"
    ), team, account, amount, None, None).load::<Candidate>(conn)?;
    Ok((
        payments
            .into_iter()
            .map(|row| row.response(amount))
            .collect(),
        journals
            .into_iter()
            .map(|row| row.response(amount))
            .collect(),
    ))
}

pub fn lock_targets(
    conn: &mut PgConnection,
    payment_ids: &[Uuid],
    invoice_ids: &[Uuid],
    bill_ids: &[Uuid],
) -> QueryResult<()> {
    // Payment voiding takes the payment lock before the associated invoice or bill lock.
    macro_rules! lock {
        ($table:ident, $ids:expr) => {
            if !$ids.is_empty() {
                $table::table
                    .filter($table::id.eq_any($ids))
                    .order($table::id)
                    .select($table::id)
                    .for_update()
                    .load::<Uuid>(conn)?;
            }
        };
    }
    lock!(payments, payment_ids);
    lock!(tax_invoices, invoice_ids);
    lock!(bills, bill_ids);
    Ok(())
}

pub fn recode_line(conn: &mut PgConnection, id: Uuid, account: Uuid) -> QueryResult<()> {
    diesel::update(journal_lines::table.find(id))
        .set(journal_lines::account_id.eq(account))
        .execute(conn)?;
    Ok(())
}

pub fn update_bank_side(
    conn: &mut PgConnection,
    id: Uuid,
    debit: bool,
    value: Decimal,
) -> QueryResult<()> {
    let query = diesel::update(journal_lines::table.find(id));
    if debit {
        query
            .set(journal_lines::debit_zar.eq(value))
            .execute(conn)?;
    } else {
        query
            .set(journal_lines::credit_zar.eq(value))
            .execute(conn)?;
    }
    Ok(())
}

pub fn insert_difference(
    conn: &mut PgConnection,
    entry: Uuid,
    account: Uuid,
    imbalance: Decimal,
) -> QueryResult<()> {
    diesel::insert_into(journal_lines::table)
        .values((
            journal_lines::id.eq(Uuid::new_v4()),
            journal_lines::entry_id.eq(entry),
            journal_lines::account_id.eq(account),
            journal_lines::debit_zar.eq((-imbalance).max(Decimal::ZERO)),
            journal_lines::credit_zar.eq(imbalance.max(Decimal::ZERO)),
        ))
        .execute(conn)?;
    Ok(())
}
