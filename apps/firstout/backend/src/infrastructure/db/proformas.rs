//! Proforma records. RLS scopes the document and its supplier to the active business.

use chrono::{NaiveDate, NaiveDateTime};
use diesel::prelude::*;
use uuid::Uuid;

use super::{
    functions::lower,
    rows::row,
    schema::{proformas as p, suppliers as s},
};
use crate::domain::{
    proformas::{NewProforma, ProformaOption, ProformaResponse},
    text::strip,
    time::Timestamp,
};

row! {
    struct OptionRow in p for ProformaOption {
        id: Uuid,
        supplier_id: Uuid,
        invoice_number: String,
        invoice_date: NaiveDate,
        is_archived: bool,
    }
}

#[derive(Queryable, Selectable)]
#[diesel(table_name = p)]
#[diesel(check_for_backend(diesel::pg::Pg))]
struct ProformaRow {
    id: Uuid,
    supplier_id: Uuid,
    invoice_number: String,
    invoice_date: NaiveDate,
    currency: String,
    is_archived: bool,
    pdf_storage_key: String,
    created_at: Timestamp,
    updated_at: Timestamp,
}

impl From<(ProformaRow, String)> for ProformaResponse {
    fn from((row, supplier_name): (ProformaRow, String)) -> Self {
        Self {
            id: row.id,
            supplier_id: row.supplier_id,
            supplier_name,
            invoice_number: row.invoice_number,
            invoice_date: row.invoice_date,
            currency: row.currency,
            is_archived: row.is_archived,
            pdf_storage_key: row.pdf_storage_key,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

pub fn get(conn: &mut PgConnection, id: Uuid, lock: bool) -> QueryResult<Option<ProformaResponse>> {
    if lock
        && p::table
            .find(id)
            .select(p::id)
            .for_update()
            .first::<Uuid>(conn)
            .optional()?
            .is_none()
    {
        return Ok(None);
    }
    let row: Option<(ProformaRow, String)> = p::table
        .inner_join(s::table.on(s::id.eq(p::supplier_id)))
        .filter(p::id.eq(id))
        .select((ProformaRow::as_select(), s::name))
        .first(conn)
        .optional()?;
    Ok(row.map(ProformaResponse::from))
}

pub fn list(conn: &mut PgConnection, archived: bool) -> QueryResult<Vec<ProformaResponse>> {
    p::table
        .inner_join(s::table.on(s::id.eq(p::supplier_id)))
        .filter(p::is_archived.eq(archived))
        .order((p::invoice_date.desc(), p::invoice_number.asc()))
        .select((ProformaRow::as_select(), s::name))
        .load::<(ProformaRow, String)>(conn)
        .map(|rows| rows.into_iter().map(ProformaResponse::from).collect())
}

pub fn by_ids(conn: &mut PgConnection, ids: &[Uuid]) -> QueryResult<Vec<ProformaResponse>> {
    p::table
        .inner_join(s::table.on(s::id.eq(p::supplier_id)))
        .filter(p::id.eq_any(ids))
        .select((ProformaRow::as_select(), s::name))
        .load::<(ProformaRow, String)>(conn)
        .map(|rows| rows.into_iter().map(ProformaResponse::from).collect())
}

pub fn options(
    conn: &mut PgConnection,
    supplier: Option<Uuid>,
) -> QueryResult<Vec<ProformaOption>> {
    let mut query = p::table.filter(p::is_archived.eq(false)).into_boxed();
    if let Some(supplier) = supplier {
        query = query.filter(p::supplier_id.eq(supplier));
    }
    query
        .order((p::invoice_date.desc(), p::invoice_number.asc()))
        .select(OptionRow::as_select())
        .load(conn)
        .map(|rows: Vec<OptionRow>| rows.into_iter().map(ProformaOption::from).collect())
}

/// At most two matches: the Python lookup refuses multiple case variants of one number.
pub fn matching_invoice_numbers(
    conn: &mut PgConnection,
    supplier: Uuid,
    invoice: &str,
) -> QueryResult<Vec<Uuid>> {
    p::table
        .filter(p::supplier_id.eq(supplier))
        .filter(lower(p::invoice_number).eq(strip(invoice).to_lowercase()))
        .select(p::id)
        .limit(2)
        .load(conn)
}

pub fn insert(
    conn: &mut PgConnection,
    id: Uuid,
    new: &NewProforma<'_>,
    key: &str,
    now: NaiveDateTime,
) -> QueryResult<()> {
    diesel::insert_into(p::table)
        .values((
            p::id.eq(id),
            p::supplier_id.eq(new.supplier_id),
            p::invoice_number.eq(new.invoice_number),
            p::invoice_date.eq(new.invoice_date),
            p::currency.eq(new.currency),
            p::pdf_storage_key.eq(key),
            p::created_at.eq(now),
            p::updated_at.eq(now),
        ))
        .execute(conn)?;
    Ok(())
}

pub fn set_archived(
    conn: &mut PgConnection,
    id: Uuid,
    archived: bool,
    now: NaiveDateTime,
) -> QueryResult<()> {
    diesel::update(p::table.find(id))
        .set((p::is_archived.eq(archived), p::updated_at.eq(now)))
        .execute(conn)?;
    Ok(())
}
