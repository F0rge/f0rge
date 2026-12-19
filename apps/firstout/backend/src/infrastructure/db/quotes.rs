use chrono::NaiveDate;
use rust_decimal::Decimal;
use uuid::Uuid;

use super::schema::{quote_lines, quotes};
use crate::domain::{quotes::*, time::Timestamp};
use diesel::{pg::PgConnection, prelude::*};

#[derive(Queryable, Selectable, Insertable)]
#[diesel(table_name = quotes, check_for_backend(diesel::pg::Pg))]
struct QuoteRow {
    id: Uuid,
    created_at: Timestamp,
    updated_at: Timestamp,
    quote_number: String,
    customer_id: Uuid,
    status: QuoteStatus,
    subtotal_ex_vat: Decimal,
    vat_amount: Decimal,
    total_inc_vat: Decimal,
    notes: Option<String>,
    created_by_user_id: Uuid,
    prices_include_vat: bool,
    sales_staff_id: Option<Uuid>,
    valid_until: Option<NaiveDate>,
    internal_note: Option<String>,
    converted_invoice_id: Option<Uuid>,
    vat_rate: Decimal,
}

impl From<QuoteRow> for Quote {
    fn from(row: QuoteRow) -> Self {
        Self {
            id: row.id,
            created_at: row.created_at,
            updated_at: row.updated_at,
            quote_number: row.quote_number,
            customer_id: row.customer_id,
            status: row.status,
            subtotal_ex_vat: row.subtotal_ex_vat,
            vat_amount: row.vat_amount,
            total_inc_vat: row.total_inc_vat,
            notes: row.notes,
            created_by_user_id: row.created_by_user_id,
            prices_include_vat: row.prices_include_vat,
            sales_staff_id: row.sales_staff_id,
            valid_until: row.valid_until,
            internal_note: row.internal_note,
            converted_invoice_id: row.converted_invoice_id,
            vat_rate: row.vat_rate,
        }
    }
}

impl From<Quote> for QuoteRow {
    fn from(row: Quote) -> Self {
        Self {
            id: row.id,
            created_at: row.created_at,
            updated_at: row.updated_at,
            quote_number: row.quote_number,
            customer_id: row.customer_id,
            status: row.status,
            subtotal_ex_vat: row.subtotal_ex_vat,
            vat_amount: row.vat_amount,
            total_inc_vat: row.total_inc_vat,
            notes: row.notes,
            created_by_user_id: row.created_by_user_id,
            prices_include_vat: row.prices_include_vat,
            sales_staff_id: row.sales_staff_id,
            valid_until: row.valid_until,
            internal_note: row.internal_note,
            converted_invoice_id: row.converted_invoice_id,
            vat_rate: row.vat_rate,
        }
    }
}

pub fn insert(conn: &mut PgConnection, row: Quote) -> QueryResult<()> {
    diesel::insert_into(quotes::table)
        .values(QuoteRow::from(row))
        .execute(conn)?;
    Ok(())
}

#[derive(Queryable, Selectable, Insertable)]
#[diesel(table_name = quote_lines, check_for_backend(diesel::pg::Pg))]
struct QuoteLineRow {
    id: Uuid,
    created_at: Timestamp,
    updated_at: Timestamp,
    quote_id: Uuid,
    sku_id: Uuid,
    qty: i32,
    unit_ex_vat: Decimal,
    description: String,
    notes: Option<String>,
    discount_percent: Decimal,
    price_warning: Option<String>,
}

impl From<QuoteLineRow> for QuoteLine {
    fn from(row: QuoteLineRow) -> Self {
        Self {
            id: row.id,
            created_at: row.created_at,
            updated_at: row.updated_at,
            quote_id: row.quote_id,
            sku_id: row.sku_id,
            qty: row.qty,
            unit_ex_vat: row.unit_ex_vat,
            description: row.description,
            notes: row.notes,
            discount_percent: row.discount_percent,
            price_warning: row.price_warning,
        }
    }
}

impl From<QuoteLine> for QuoteLineRow {
    fn from(row: QuoteLine) -> Self {
        Self {
            id: row.id,
            created_at: row.created_at,
            updated_at: row.updated_at,
            quote_id: row.quote_id,
            sku_id: row.sku_id,
            qty: row.qty,
            unit_ex_vat: row.unit_ex_vat,
            description: row.description,
            notes: row.notes,
            discount_percent: row.discount_percent,
            price_warning: row.price_warning,
        }
    }
}

pub fn insert_line(conn: &mut PgConnection, row: QuoteLine) -> QueryResult<()> {
    diesel::insert_into(quote_lines::table)
        .values(QuoteLineRow::from(row))
        .execute(conn)?;
    Ok(())
}

pub fn by_id(conn: &mut PgConnection, id: Uuid) -> QueryResult<Option<Quote>> {
    Ok(quotes::table
        .find(id)
        .select(QuoteRow::as_select())
        .first::<QuoteRow>(conn)
        .optional()?
        .map(Into::into))
}

/// The till's quote lookup always names the active business, including during RLS rollout.
pub fn by_id_for_team(
    conn: &mut PgConnection,
    id: Uuid,
    team: Uuid,
    lock: bool,
) -> QueryResult<Option<Quote>> {
    let query = quotes::table
        .find(id)
        .filter(quotes::team_id.eq(team))
        .select(QuoteRow::as_select());
    let row = if lock {
        query.for_update().first::<QuoteRow>(conn).optional()?
    } else {
        query.first::<QuoteRow>(conn).optional()?
    };
    Ok(row.map(Into::into))
}

pub fn lines(conn: &mut PgConnection, ids: &[Uuid]) -> QueryResult<Vec<QuoteLine>> {
    Ok(quote_lines::table
        .filter(quote_lines::quote_id.eq_any(ids))
        .select(QuoteLineRow::as_select())
        .load::<QuoteLineRow>(conn)?
        .into_iter()
        .map(Into::into)
        .collect())
}

pub fn by_ids(conn: &mut PgConnection, ids: &[Uuid]) -> QueryResult<Vec<Quote>> {
    Ok(quotes::table
        .filter(quotes::id.eq_any(ids))
        .select(QuoteRow::as_select())
        .load::<QuoteRow>(conn)?
        .into_iter()
        .map(Into::into)
        .collect())
}

pub fn page(
    conn: &mut PgConnection,
    params: &crate::domain::page::PageParams,
    status: Option<QuoteStatus>,
) -> QueryResult<(Vec<Quote>, i64)> {
    use super::schema::customers;
    use diesel::PgTextExpressionMethods;
    let query = || {
        let mut query = quotes::table
            .inner_join(customers::table.on(customers::id.eq(quotes::customer_id)))
            .into_boxed();
        if let Some(q) = &params.q {
            let pattern = format!("%{q}%");
            query = query.filter(
                quotes::quote_number
                    .ilike(pattern.clone())
                    .or(customers::name.ilike(pattern)),
            );
        }
        if let Some(status) = status {
            query = query.filter(quotes::status.eq(status));
        }
        query
    };
    let total = query().count().get_result(conn)?;
    let rows = query()
        .select(QuoteRow::as_select())
        .order((quotes::created_at.desc(), quotes::quote_number.desc()))
        .limit(params.limit)
        .offset(params.offset)
        .load::<QuoteRow>(conn)?;
    Ok((rows.into_iter().map(Into::into).collect(), total))
}

pub fn delete(conn: &mut PgConnection, id: Uuid) -> QueryResult<()> {
    diesel::delete(quotes::table.find(id)).execute(conn)?;
    Ok(())
}

pub fn replace_lines(conn: &mut PgConnection, id: Uuid, lines: Vec<QuoteLine>) -> QueryResult<()> {
    diesel::delete(quote_lines::table.filter(quote_lines::quote_id.eq(id))).execute(conn)?;
    for line in lines {
        insert_line(conn, line)?;
    }
    Ok(())
}

pub fn save(
    conn: &mut PgConnection,
    before: &Quote,
    after: &Quote,
    now: Timestamp,
) -> QueryResult<()> {
    if before == after {
        return Ok(());
    }
    diesel::update(quotes::table.find(after.id))
        .set((
            quotes::updated_at.eq(now),
            (before.customer_id != after.customer_id)
                .then(|| quotes::customer_id.eq(after.customer_id)),
            (before.notes != after.notes).then(|| quotes::notes.eq(&after.notes)),
            (before.internal_note != after.internal_note)
                .then(|| quotes::internal_note.eq(&after.internal_note)),
            (before.valid_until != after.valid_until)
                .then(|| quotes::valid_until.eq(after.valid_until)),
            (before.sales_staff_id != after.sales_staff_id)
                .then(|| quotes::sales_staff_id.eq(after.sales_staff_id)),
            (before.subtotal_ex_vat != after.subtotal_ex_vat)
                .then(|| quotes::subtotal_ex_vat.eq(after.subtotal_ex_vat)),
            (before.vat_amount != after.vat_amount)
                .then(|| quotes::vat_amount.eq(after.vat_amount)),
            (before.total_inc_vat != after.total_inc_vat)
                .then(|| quotes::total_inc_vat.eq(after.total_inc_vat)),
        ))
        .execute(conn)?;
    Ok(())
}

pub fn set_status(
    conn: &mut PgConnection,
    id: Uuid,
    status: QuoteStatus,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::update(quotes::table.find(id).filter(quotes::status.ne(status)))
        .set((quotes::status.eq(status), quotes::updated_at.eq(now)))
        .execute(conn)?;
    Ok(())
}

pub fn mark_converted(
    conn: &mut PgConnection,
    id: Uuid,
    invoice: Uuid,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::update(quotes::table.find(id))
        .set((
            quotes::status.eq(QuoteStatus::Converted),
            quotes::converted_invoice_id.eq(invoice),
            quotes::updated_at.eq(now),
        ))
        .execute(conn)?;
    Ok(())
}

pub fn staff_names(conn: &mut PgConnection, ids: &[Uuid]) -> QueryResult<Vec<(Uuid, String)>> {
    use super::schema::sales_staff;
    sales_staff::table
        .filter(sales_staff::id.eq_any(ids))
        .select((sales_staff::id, sales_staff::name))
        .load(conn)
}

pub fn invoice_numbers(conn: &mut PgConnection, ids: &[Uuid]) -> QueryResult<Vec<(Uuid, String)>> {
    use super::schema::tax_invoices;
    tax_invoices::table
        .filter(tax_invoices::id.eq_any(ids))
        .select((tax_invoices::id, tax_invoices::invoice_number))
        .load(conn)
}

pub fn linked_orders(
    conn: &mut PgConnection,
    ids: &[Uuid],
) -> QueryResult<Vec<(Uuid, Uuid, String)>> {
    use super::schema::sales_orders;
    sales_orders::table
        .filter(sales_orders::quote_id.eq_any(ids))
        .select((
            sales_orders::quote_id.assume_not_null(),
            sales_orders::id,
            sales_orders::so_number,
        ))
        .order(sales_orders::created_at.asc())
        .load(conn)
}

pub fn customer_names(
    conn: &mut PgConnection,
    team: Uuid,
    ids: &[Uuid],
) -> QueryResult<std::collections::HashMap<Uuid, String>> {
    use super::schema::customers;
    Ok(customers::table
        .filter(customers::team_id.eq(team))
        .filter(customers::id.eq_any(ids))
        .select((customers::id, customers::name))
        .load(conn)?
        .into_iter()
        .collect())
}
