//! Report reads over live documents, dated postings and stock.

use std::collections::HashMap;

use chrono::NaiveDate;
use diesel::{
    PgConnection,
    prelude::*,
    sql_types::{
        BigInt, Date, Nullable, Numeric, Text, Timestamp as SqlTimestamp, Uuid as SqlUuid,
    },
};
use rust_decimal::Decimal;
use uuid::Uuid;

use super::{
    journals,
    schema::{journal_entries, journal_lines},
};
use crate::domain::{
    journals::{Journal, JournalScope, JournalStatus},
    reports::{AgingDocument, SalesVatReport, StockRow, round_money},
    time::Timestamp,
};

#[derive(QueryableByName)]
struct AgedRow {
    #[diesel(sql_type = SqlUuid)]
    document_id: Uuid,
    #[diesel(sql_type = SqlUuid)]
    contact_id: Uuid,
    #[diesel(sql_type = Text)]
    document_number: String,
    #[diesel(sql_type = Text)]
    contact_name: String,
    #[diesel(sql_type = Date)]
    issue_date: NaiveDate,
    #[diesel(sql_type = Numeric)]
    balance: Decimal,
}

pub fn aged_documents(
    conn: &mut PgConnection,
    receivables: bool,
) -> QueryResult<Vec<AgingDocument>> {
    let query = if receivables {
        "SELECT i.id AS document_id, i.customer_id AS contact_id, i.invoice_number AS document_number,
                c.name AS contact_name, i.issue_date, round(i.total_inc_vat - i.amount_paid - i.amount_credited, 2) AS balance
         FROM tax_invoices i JOIN customers c ON c.id = i.customer_id
         WHERE NOT i.is_archive AND round(i.total_inc_vat - i.amount_paid - i.amount_credited, 2) <> 0
         ORDER BY i.issue_date"
    } else {
        "SELECT b.id AS document_id, b.supplier_id AS contact_id, b.bill_number AS document_number,
                s.name AS contact_name, b.issue_date, b.amount_zar - b.amount_paid_zar AS balance
         FROM bills b JOIN suppliers s ON s.id = b.supplier_id
         WHERE NOT b.is_archive AND b.approval_status = 'approved' AND b.amount_zar > b.amount_paid_zar
         ORDER BY b.issue_date"
    };
    Ok(diesel::sql_query(query)
        .load::<AgedRow>(conn)?
        .into_iter()
        .map(|row| AgingDocument {
            document_id: row.document_id,
            contact_id: row.contact_id,
            document_number: row.document_number,
            contact_name: row.contact_name,
            issue_date: row.issue_date,
            balance: row.balance,
        })
        .collect())
}

pub fn posted_journals(
    conn: &mut PgConnection,
    from: NaiveDate,
    to: NaiveDate,
    source: Option<&str>,
    scope: JournalScope,
) -> QueryResult<Vec<Journal>> {
    use journal_entries as j;
    let mut query = j::table
        .filter(j::status.ne(JournalStatus::Draft))
        .filter(j::entry_date.between(from, to))
        .filter(journals::in_scope(scope))
        .into_boxed();
    if let Some(source) = source {
        query = query.filter(j::source.eq(source));
    }
    let ids = query
        .order((j::entry_date, j::journal_number, j::created_at, j::id))
        .select(j::id)
        .load::<Uuid>(conn)?;
    let mut by_id: HashMap<_, _> = journals::list_by_ids(conn, &ids)?
        .into_iter()
        .map(|journal| (journal.id, journal))
        .collect();
    Ok(ids.into_iter().filter_map(|id| by_id.remove(&id)).collect())
}

pub fn cash_activity(
    conn: &mut PgConnection,
    from: NaiveDate,
    to: NaiveDate,
    ids: &[Uuid],
) -> QueryResult<HashMap<Uuid, (Decimal, Decimal)>> {
    use diesel::dsl::sum;
    use journal_entries as j;
    use journal_lines as l;
    let rows = l::table
        .inner_join(j::table.on(j::id.eq(l::entry_id)))
        .filter(l::account_id.eq_any(ids))
        .filter(j::status.ne(JournalStatus::Draft))
        .filter(j::entry_date.between(from, to))
        .group_by(l::account_id)
        .select((l::account_id, sum(l::debit_zar), sum(l::credit_zar)))
        .load::<(Uuid, Option<Decimal>, Option<Decimal>)>(conn)?;
    Ok(rows
        .into_iter()
        .map(|(id, debit, credit)| (id, (debit.unwrap_or_default(), credit.unwrap_or_default())))
        .collect())
}

#[derive(QueryableByName)]
struct StockRecord {
    #[diesel(sql_type = SqlUuid)]
    location_id: Uuid,
    #[diesel(sql_type = Text)]
    location_name: String,
    #[diesel(sql_type = SqlUuid)]
    sku_id: Uuid,
    #[diesel(sql_type = Text)]
    our_ref: String,
    #[diesel(sql_type = Text)]
    name: String,
    #[diesel(sql_type = Numeric)]
    on_hand: Decimal,
    #[diesel(sql_type = Nullable<Numeric>)]
    unit_cost_zar: Option<Decimal>,
    #[diesel(sql_type = SqlTimestamp)]
    updated_at: Timestamp,
}

pub fn stock(conn: &mut PgConnection, aged: bool) -> QueryResult<Vec<StockRow>> {
    let mut query = diesel::sql_query(
        "SELECT ls.location_id, l.name AS location_name, ls.sku_id, s.our_ref, s.name,
                ls.on_hand, ls.unit_cost_zar, ls.updated_at
         FROM location_stock ls JOIN locations l ON l.id = ls.location_id
         JOIN skus s ON s.id = ls.sku_id WHERE ls.on_hand > 0",
    )
    .into_boxed();
    query = query.sql(if aged {
        " ORDER BY ls.updated_at, s.our_ref"
    } else {
        " ORDER BY l.name, s.our_ref"
    });
    Ok(query
        .load::<StockRecord>(conn)?
        .into_iter()
        .map(|row| StockRow {
            location_id: row.location_id,
            location_name: row.location_name,
            sku_id: row.sku_id,
            our_ref: row.our_ref,
            name: row.name,
            on_hand: row.on_hand,
            unit_cost_zar: row.unit_cost_zar,
            updated_at: row.updated_at,
        })
        .collect())
}

#[derive(QueryableByName)]
pub struct SkuSales {
    #[diesel(sql_type = SqlUuid)]
    pub sku_id: Uuid,
    #[diesel(sql_type = Text)]
    pub our_ref: String,
    #[diesel(sql_type = Text)]
    pub name: String,
    #[diesel(sql_type = Nullable<Text>)]
    pub category: Option<String>,
    #[diesel(sql_type = BigInt)]
    pub qty: i64,
    #[diesel(sql_type = Numeric)]
    pub ex_vat: Decimal,
    #[diesel(sql_type = Numeric)]
    pub inc_vat: Decimal,
}

pub fn sku_sales(
    conn: &mut PgConnection,
    from: NaiveDate,
    to: NaiveDate,
) -> QueryResult<Vec<SkuSales>> {
    diesel::sql_query(
        "SELECT s.id AS sku_id, s.our_ref, s.name, s.category, sum(l.qty) AS qty,
                sum(l.ex_vat) AS ex_vat, sum(l.inc_vat) AS inc_vat
         FROM invoice_lines l JOIN tax_invoices i ON i.id = l.invoice_id
         JOIN skus s ON s.id = l.sku_id WHERE i.issue_date BETWEEN $1 AND $2
         GROUP BY s.id ORDER BY s.our_ref",
    )
    .bind::<Date, _>(from)
    .bind::<Date, _>(to)
    .load(conn)
}

#[derive(QueryableByName)]
struct InvoiceTotals {
    #[diesel(sql_type = BigInt)]
    invoice_count: i64,
    #[diesel(sql_type = Numeric)]
    subtotal_ex_vat: Decimal,
    #[diesel(sql_type = Numeric)]
    vat_amount: Decimal,
    #[diesel(sql_type = Numeric)]
    total_inc_vat: Decimal,
    #[diesel(sql_type = Numeric)]
    amount_paid: Decimal,
}

pub fn sales_vat(
    conn: &mut PgConnection,
    from_date: NaiveDate,
    to_date: NaiveDate,
) -> QueryResult<SalesVatReport> {
    let row = diesel::sql_query(
        "SELECT count(*) AS invoice_count, coalesce(sum(subtotal_ex_vat), 0) AS subtotal_ex_vat,
                coalesce(sum(vat_amount), 0) AS vat_amount, coalesce(sum(total_inc_vat), 0) AS total_inc_vat,
                coalesce(sum(amount_paid), 0) AS amount_paid
         FROM tax_invoices WHERE NOT is_archive AND issue_date BETWEEN $1 AND $2",
    ).bind::<Date,_>(from_date).bind::<Date,_>(to_date).get_result::<InvoiceTotals>(conn)?;
    Ok(SalesVatReport {
        from_date,
        to_date,
        invoice_count: row.invoice_count,
        subtotal_ex_vat: row.subtotal_ex_vat,
        vat_amount: round_money(row.vat_amount),
        total_inc_vat: round_money(row.total_inc_vat),
        amount_paid: row.amount_paid,
    })
}
