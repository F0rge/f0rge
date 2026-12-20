//! Tenant-scoped stock returns and the original invoice values shown beside them.

use std::collections::HashMap;

use diesel::{PgConnection, pg::Pg, prelude::*};
use uuid::Uuid;

use super::schema::{
    invoice_lines as i, locations as l, picks as p, stock_return_lines as r, stock_returns as s,
    tax_invoices as t,
};
use crate::domain::{
    error::{Error, Result},
    page::{Page, PageParams},
    stock_returns::{
        NewStockReturn, StockReturnLineResponse, StockReturnListItem, StockReturnStatus,
    },
    text_enum::TextEnum,
    time::Timestamp,
};

#[derive(Queryable, Selectable)]
#[diesel(table_name = s)]
#[diesel(check_for_backend(Pg))]
struct Row {
    id: Uuid,
    return_number: String,
    invoice_id: Uuid,
    location_id: Uuid,
    credit_note_id: Option<Uuid>,
    reason: String,
    disposition: String,
    status: String,
    notes: Option<String>,
    created_at: Timestamp,
    updated_at: Timestamp,
}

type DisplayRow = (Row, String, String);

fn enum_value<T: TextEnum>(value: &str) -> Result<T> {
    T::parse(value).ok_or_else(|| Error::internal(format!("Invalid persisted {}", T::NAME)))
}

fn display((row, invoice_number, location_name): DisplayRow) -> Result<StockReturnListItem> {
    Ok(StockReturnListItem {
        id: row.id,
        return_number: row.return_number,
        invoice_id: row.invoice_id,
        invoice_number,
        location_id: row.location_id,
        location_name,
        credit_note_id: row.credit_note_id,
        reason: enum_value(&row.reason)?,
        disposition: enum_value(&row.disposition)?,
        status: enum_value(&row.status)?,
        notes: row.notes,
        created_at: row.created_at,
        updated_at: row.updated_at,
    })
}

pub fn list(
    conn: &mut PgConnection,
    team: Uuid,
    page: &PageParams,
    status: Option<StockReturnStatus>,
) -> Result<Page<StockReturnListItem>> {
    let mut query = s::table
        .inner_join(t::table.on(t::id.eq(s::invoice_id)))
        .inner_join(l::table.on(l::id.eq(s::location_id)))
        .filter(s::team_id.eq(team))
        .into_boxed();
    if let Some(q) = &page.q {
        let pattern = format!("%{q}%");
        query = query.filter(
            s::return_number
                .ilike(pattern.clone())
                .or(t::invoice_number.ilike(pattern)),
        );
    }
    if let Some(status) = status {
        query = query.filter(s::status.eq(status.as_str()));
    }
    let rows = query
        .select((Row::as_select(), t::invoice_number, l::name))
        .order((s::created_at.desc(), s::return_number.desc()))
        .limit(page.limit)
        .offset(page.offset)
        .load::<DisplayRow>(conn)?;
    let mut count = s::table
        .inner_join(t::table.on(t::id.eq(s::invoice_id)))
        .filter(s::team_id.eq(team))
        .into_boxed();
    if let Some(q) = &page.q {
        let pattern = format!("%{q}%");
        count = count.filter(
            s::return_number
                .ilike(pattern.clone())
                .or(t::invoice_number.ilike(pattern)),
        );
    }
    if let Some(status) = status {
        count = count.filter(s::status.eq(status.as_str()));
    }
    Ok(Page {
        items: rows.into_iter().map(display).collect::<Result<_>>()?,
        total: count.count().get_result(conn)?,
    })
}

pub fn by_ids(
    conn: &mut PgConnection,
    team: Uuid,
    ids: &[Uuid],
) -> Result<Vec<StockReturnListItem>> {
    s::table
        .inner_join(t::table.on(t::id.eq(s::invoice_id)))
        .inner_join(l::table.on(l::id.eq(s::location_id)))
        .filter(s::team_id.eq(team))
        .filter(s::id.eq_any(ids))
        .select((Row::as_select(), t::invoice_number, l::name))
        .load::<DisplayRow>(conn)?
        .into_iter()
        .map(display)
        .collect()
}

pub fn lock(conn: &mut PgConnection, team: Uuid, id: Uuid) -> QueryResult<Option<Uuid>> {
    s::table
        .find(id)
        .filter(s::team_id.eq(team))
        .select(s::id)
        .for_update()
        .first(conn)
        .optional()
}

pub fn invoice_id(conn: &mut PgConnection, team: Uuid, id: Uuid) -> QueryResult<Option<Uuid>> {
    s::table
        .find(id)
        .filter(s::team_id.eq(team))
        .select(s::invoice_id)
        .first(conn)
        .optional()
}

/// In the order they were entered. Read apart from the invoice, as Python does: a join on an
/// analysed database answers in the invoice's order.
pub fn lines(
    conn: &mut PgConnection,
    team: Uuid,
    id: Uuid,
) -> QueryResult<Vec<StockReturnLineResponse>> {
    let rows = r::table
        .filter(r::team_id.eq(team))
        .filter(r::return_id.eq(id))
        .select((r::id, r::invoice_line_id, r::sku_id, r::qty))
        .load::<(Uuid, Uuid, Option<Uuid>, i32)>(conn)?;
    let sold: HashMap<_, _> = i::table
        .filter(i::team_id.eq(team))
        .filter(i::id.eq_any(rows.iter().map(|row| row.1)))
        .select((i::id, (i::description, i::unit_ex_vat)))
        .load::<(Uuid, (String, rust_decimal::Decimal))>(conn)?
        .into_iter()
        .collect();
    Ok(rows
        .into_iter()
        .map(|(id, invoice_line_id, sku_id, qty)| {
            let (description, unit_ex_vat) = sold[&invoice_line_id].clone();
            StockReturnLineResponse {
                id,
                invoice_line_id,
                sku_id,
                description,
                qty,
                unit_ex_vat,
            }
        })
        .collect())
}

pub fn has_active(conn: &mut PgConnection, team: Uuid, invoice: Uuid) -> QueryResult<bool> {
    diesel::select(diesel::dsl::exists(
        s::table
            .filter(s::team_id.eq(team))
            .filter(s::invoice_id.eq(invoice))
            .filter(s::status.ne(StockReturnStatus::Cancelled.as_str())),
    ))
    .get_result(conn)
}

pub fn completed_for_credit(
    conn: &mut PgConnection,
    team: Uuid,
    invoice: Uuid,
    credit: Uuid,
) -> QueryResult<Option<Uuid>> {
    s::table
        .filter(s::team_id.eq(team))
        .filter(s::invoice_id.eq(invoice))
        .filter(s::credit_note_id.eq(credit))
        .filter(s::status.eq("completed"))
        .select(s::id)
        .first(conn)
        .optional()
}

pub fn has_till_kit_pick(
    conn: &mut PgConnection,
    team: Uuid,
    invoice: Uuid,
    sku: Uuid,
) -> QueryResult<bool> {
    diesel::select(diesel::dsl::exists(
        p::table
            .filter(p::team_id.eq(team))
            .filter(p::invoice_id.eq(invoice))
            .filter(p::source_type.eq(crate::domain::picks::PickSourceType::Till))
            .filter(p::kit_sku_id.eq(sku)),
    ))
    .get_result(conn)
}

pub fn insert(
    conn: &mut PgConnection,
    team: Uuid,
    id: Uuid,
    number: &str,
    data: &NewStockReturn,
    actor: Uuid,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::insert_into(s::table)
        .values((
            s::id.eq(id),
            s::team_id.eq(team),
            s::return_number.eq(number),
            s::invoice_id.eq(data.invoice_id),
            s::location_id.eq(data.location_id),
            s::reason.eq(data.reason.as_str()),
            s::disposition.eq(data.disposition.as_str()),
            s::status.eq(StockReturnStatus::Draft.as_str()),
            s::notes.eq(&data.notes),
            s::created_by_user_id.eq(actor),
            s::created_at.eq(now),
            s::updated_at.eq(now),
        ))
        .execute(conn)?;
    let lines: Vec<_> = data
        .lines
        .iter()
        .map(|line| {
            (
                r::id.eq(Uuid::new_v4()),
                r::team_id.eq(team),
                r::return_id.eq(id),
                r::invoice_line_id.eq(line.invoice_line_id),
                r::sku_id.eq(line.sku_id),
                r::qty.eq(line.qty),
                r::created_at.eq(now),
                r::updated_at.eq(now),
            )
        })
        .collect();
    diesel::insert_into(r::table).values(lines).execute(conn)?;
    Ok(())
}

pub fn set_status(
    conn: &mut PgConnection,
    team: Uuid,
    id: Uuid,
    status: StockReturnStatus,
    credit: Option<Uuid>,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::update(s::table.find(id).filter(s::team_id.eq(team)))
        .set((
            s::status.eq(status.as_str()),
            s::credit_note_id.eq(credit),
            s::updated_at.eq(now),
        ))
        .execute(conn)?;
    Ok(())
}
