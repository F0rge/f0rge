//! Tenant-scoped schedules and their lines.

use std::collections::HashMap;

use chrono::{NaiveDate, NaiveDateTime};
use diesel::prelude::*;
use uuid::Uuid;

use super::schema::{customers as c, repeating_invoice_lines as l, repeating_invoices as s};
use crate::domain::repeating_invoices::{
    RepeatingInvoice, RepeatingInvoiceChange, RepeatingInvoiceDraft, RepeatingInvoiceLine,
    RepeatingInvoiceLineResponse, RepeatingInvoiceResponse,
};

#[derive(Queryable, Selectable)]
#[diesel(table_name = s)]
struct ScheduleRow {
    id: Uuid,
    customer_id: Uuid,
    name: Option<String>,
    day_of_month: i32,
    next_date: NaiveDate,
    end_date: Option<NaiveDate>,
    has_issued: Option<bool>,
    is_active: bool,
    created_by: Option<Uuid>,
    created_at: NaiveDateTime,
    updated_at: NaiveDateTime,
}

impl From<ScheduleRow> for RepeatingInvoice {
    fn from(row: ScheduleRow) -> Self {
        Self {
            id: row.id,
            customer_id: row.customer_id,
            name: row.name,
            day_of_month: row.day_of_month,
            next_date: row.next_date,
            end_date: row.end_date,
            has_issued: row.has_issued,
            is_active: row.is_active,
            created_by: row.created_by,
            created_at: row.created_at.into(),
            updated_at: row.updated_at.into(),
        }
    }
}

pub fn next_date(conn: &mut PgConnection, id: Uuid) -> QueryResult<Option<NaiveDate>> {
    s::table
        .find(id)
        .select(s::next_date)
        .first(conn)
        .optional()
}

pub fn lock(conn: &mut PgConnection, id: Uuid) -> QueryResult<Option<RepeatingInvoice>> {
    s::table
        .find(id)
        .for_update()
        .select(ScheduleRow::as_select())
        .first::<ScheduleRow>(conn)
        .optional()
        .map(|row| row.map(Into::into))
}

pub fn responses(
    conn: &mut PgConnection,
    ids: Option<&[Uuid]>,
    today: NaiveDate,
) -> QueryResult<Vec<RepeatingInvoiceResponse>> {
    let mut query = s::table
        .inner_join(c::table.on(c::id.eq(s::customer_id).and(c::team_id.eq(s::team_id))))
        .select((ScheduleRow::as_select(), c::name))
        .into_boxed();
    if let Some(ids) = ids {
        query = query.filter(s::id.eq_any(ids));
    } else {
        query = query.order((s::next_date, s::created_at));
    }
    let rows = query.load::<(ScheduleRow, String)>(conn)?;
    let ids: Vec<_> = rows.iter().map(|(row, _)| row.id).collect();
    let mut lines = lines_for(conn, &ids)?;
    Ok(rows
        .into_iter()
        .map(|(row, customer)| {
            let own = lines.remove(&row.id).unwrap_or_default();
            RepeatingInvoiceResponse::new(row.into(), Some(customer), own, today)
        })
        .collect())
}

pub fn lines_for(
    conn: &mut PgConnection,
    ids: &[Uuid],
) -> QueryResult<HashMap<Uuid, Vec<RepeatingInvoiceLineResponse>>> {
    let mut by_schedule = HashMap::<_, Vec<_>>::new();
    if !ids.is_empty() {
        let rows = l::table
            .filter(l::schedule_id.eq_any(ids))
            .order(l::sort_order)
            .select((
                l::schedule_id,
                l::id,
                l::description,
                l::qty,
                l::unit_ex_vat,
                l::sort_order,
            ))
            .load::<(Uuid, Uuid, String, i32, rust_decimal::Decimal, i32)>(conn)?;
        for (schedule, id, description, qty, unit_ex_vat, sort_order) in rows {
            by_schedule
                .entry(schedule)
                .or_default()
                .push(RepeatingInvoiceLineResponse {
                    id,
                    description,
                    qty,
                    unit_ex_vat,
                    sort_order,
                });
        }
    }
    Ok(by_schedule)
}

fn insert_lines(
    conn: &mut PgConnection,
    id: Uuid,
    lines: &[RepeatingInvoiceLine],
) -> QueryResult<()> {
    for (batch, lines) in lines.chunks(4_000).enumerate() {
        let start = batch * 4_000;
        let rows: Vec<_> = lines
            .iter()
            .enumerate()
            .map(|(index, line)| {
                (
                    l::id.eq(Uuid::new_v4()),
                    l::schedule_id.eq(id),
                    l::description.eq(&line.description),
                    l::qty.eq(line.qty),
                    l::unit_ex_vat.eq(line.unit_ex_vat),
                    l::sort_order.eq((start + index) as i32),
                )
            })
            .collect();
        diesel::insert_into(l::table).values(&rows).execute(conn)?;
    }
    Ok(())
}

pub fn insert(
    conn: &mut PgConnection,
    new: &RepeatingInvoiceDraft,
    user: Uuid,
    now: NaiveDateTime,
) -> QueryResult<Uuid> {
    let id = Uuid::new_v4();
    diesel::insert_into(s::table)
        .values((
            s::id.eq(id),
            s::customer_id.eq(new.customer_id),
            s::name.eq(&new.name),
            s::day_of_month.eq(new.day_of_month),
            s::next_date.eq(new.next_date),
            s::end_date.eq(new.end_date),
            s::has_issued.eq(false),
            s::is_active.eq(true),
            s::created_by.eq(user),
            s::created_at.eq(now),
            s::updated_at.eq(now),
        ))
        .execute(conn)?;
    insert_lines(conn, id, &new.lines)?;
    Ok(id)
}

pub fn update(
    conn: &mut PgConnection,
    before: &RepeatingInvoice,
    change: &RepeatingInvoiceChange,
    now: NaiveDateTime,
) -> QueryResult<()> {
    let customer = change.customer_id.filter(|v| *v != before.customer_id);
    let name = change.name.as_ref().filter(|v| **v != before.name);
    let day = change.day_of_month.filter(|v| *v != before.day_of_month);
    let next = change.next_date.filter(|v| *v != before.next_date);
    let end = change.end_date.filter(|v| *v != before.end_date);
    let active = change.is_active.filter(|v| *v != before.is_active);
    if customer.is_some()
        || name.is_some()
        || day.is_some()
        || next.is_some()
        || end.is_some()
        || active.is_some()
    {
        diesel::update(s::table.find(before.id))
            .set((
                customer.map(|v| s::customer_id.eq(v)),
                name.map(|v| s::name.eq(v)),
                day.map(|v| s::day_of_month.eq(v)),
                next.map(|v| s::next_date.eq(v)),
                end.map(|v| s::end_date.eq(v)),
                active.map(|v| s::is_active.eq(v)),
                s::updated_at.eq(now),
            ))
            .execute(conn)?;
    }
    if let Some(lines) = &change.lines {
        diesel::delete(l::table.filter(l::schedule_id.eq(before.id))).execute(conn)?;
        insert_lines(conn, before.id, lines)?;
    }
    Ok(())
}

pub fn issued(
    conn: &mut PgConnection,
    id: Uuid,
    next: NaiveDate,
    now: NaiveDateTime,
) -> QueryResult<()> {
    diesel::update(s::table.find(id))
        .set((
            s::next_date.eq(next),
            s::has_issued.eq(true),
            s::updated_at.eq(now),
        ))
        .execute(conn)?;
    Ok(())
}

pub fn delete(conn: &mut PgConnection, id: Uuid) -> QueryResult<()> {
    diesel::delete(s::table.find(id)).execute(conn)?;
    Ok(())
}
