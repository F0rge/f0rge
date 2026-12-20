use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde_json::Value;
use uuid::Uuid;

use super::schema::{layby_lines, layby_payments, laybys};
use crate::domain::{laybys::*, time::Timestamp};
use diesel::{pg::PgConnection, prelude::*};

#[derive(Queryable, Selectable, Insertable)]
#[diesel(table_name = laybys, check_for_backend(diesel::pg::Pg))]
struct LaybyRow {
    id: Uuid,
    layby_number: String,
    customer_id: Uuid,
    location_id: Uuid,
    invoice_id: Option<Uuid>,
    due_date: NaiveDate,
    hold_stock: bool,
    status: LaybyStatus,
    subtotal_ex_vat: Decimal,
    vat_amount: Decimal,
    total_inc_vat: Decimal,
    amount_paid: Decimal,
    notes: Option<String>,
    created_by_user_id: Uuid,
    created_at: Timestamp,
    updated_at: Timestamp,
    vat_rate: Decimal,
}

impl From<LaybyRow> for Layby {
    fn from(row: LaybyRow) -> Self {
        Self {
            id: row.id,
            layby_number: row.layby_number,
            customer_id: row.customer_id,
            location_id: row.location_id,
            invoice_id: row.invoice_id,
            due_date: row.due_date,
            hold_stock: row.hold_stock,
            status: row.status,
            subtotal_ex_vat: row.subtotal_ex_vat,
            vat_amount: row.vat_amount,
            total_inc_vat: row.total_inc_vat,
            amount_paid: row.amount_paid,
            notes: row.notes,
            created_by_user_id: row.created_by_user_id,
            created_at: row.created_at,
            updated_at: row.updated_at,
            vat_rate: row.vat_rate,
        }
    }
}

impl From<Layby> for LaybyRow {
    fn from(row: Layby) -> Self {
        Self {
            id: row.id,
            layby_number: row.layby_number,
            customer_id: row.customer_id,
            location_id: row.location_id,
            invoice_id: row.invoice_id,
            due_date: row.due_date,
            hold_stock: row.hold_stock,
            status: row.status,
            subtotal_ex_vat: row.subtotal_ex_vat,
            vat_amount: row.vat_amount,
            total_inc_vat: row.total_inc_vat,
            amount_paid: row.amount_paid,
            notes: row.notes,
            created_by_user_id: row.created_by_user_id,
            created_at: row.created_at,
            updated_at: row.updated_at,
            vat_rate: row.vat_rate,
        }
    }
}

pub fn insert(conn: &mut PgConnection, row: Layby) -> QueryResult<()> {
    diesel::insert_into(laybys::table)
        .values(LaybyRow::from(row))
        .execute(conn)?;
    Ok(())
}

#[derive(Queryable, Selectable, Insertable)]
#[diesel(table_name = layby_lines, check_for_backend(diesel::pg::Pg))]
struct LaybyLineRow {
    id: Uuid,
    layby_id: Uuid,
    sku_id: Uuid,
    qty: i32,
    unit_ex_vat: Decimal,
    created_at: Timestamp,
    updated_at: Timestamp,
    hold_unit_cost_zar: Option<Decimal>,
    kit_hold: Option<Value>,
}

impl From<LaybyLineRow> for LaybyLine {
    fn from(row: LaybyLineRow) -> Self {
        Self {
            id: row.id,
            layby_id: row.layby_id,
            sku_id: row.sku_id,
            qty: row.qty,
            unit_ex_vat: row.unit_ex_vat,
            created_at: row.created_at,
            updated_at: row.updated_at,
            hold_unit_cost_zar: row.hold_unit_cost_zar,
            kit_hold: row.kit_hold,
        }
    }
}

impl From<LaybyLine> for LaybyLineRow {
    fn from(row: LaybyLine) -> Self {
        Self {
            id: row.id,
            layby_id: row.layby_id,
            sku_id: row.sku_id,
            qty: row.qty,
            unit_ex_vat: row.unit_ex_vat,
            created_at: row.created_at,
            updated_at: row.updated_at,
            hold_unit_cost_zar: row.hold_unit_cost_zar,
            kit_hold: row.kit_hold,
        }
    }
}

pub fn insert_line(conn: &mut PgConnection, row: LaybyLine) -> QueryResult<()> {
    diesel::insert_into(layby_lines::table)
        .values(LaybyLineRow::from(row))
        .execute(conn)?;
    Ok(())
}

#[derive(Queryable, Selectable, Insertable)]
#[diesel(table_name = layby_payments, check_for_backend(diesel::pg::Pg))]
struct LaybyPaymentRow {
    id: Uuid,
    layby_id: Uuid,
    amount: Decimal,
    tender: String,
    paid_on: NaiveDate,
    created_at: Timestamp,
    updated_at: Timestamp,
}

impl From<LaybyPaymentRow> for LaybyPayment {
    fn from(row: LaybyPaymentRow) -> Self {
        Self {
            id: row.id,
            layby_id: row.layby_id,
            amount: row.amount,
            tender: row.tender,
            paid_on: row.paid_on,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

impl From<LaybyPayment> for LaybyPaymentRow {
    fn from(row: LaybyPayment) -> Self {
        Self {
            id: row.id,
            layby_id: row.layby_id,
            amount: row.amount,
            tender: row.tender,
            paid_on: row.paid_on,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

pub fn insert_payment(conn: &mut PgConnection, row: LaybyPayment) -> QueryResult<()> {
    diesel::insert_into(layby_payments::table)
        .values(LaybyPaymentRow::from(row))
        .execute(conn)?;
    Ok(())
}

pub fn by_id(conn: &mut PgConnection, id: Uuid, lock: bool) -> QueryResult<Option<Layby>> {
    let query = laybys::table.find(id);
    let row = if lock {
        query
            .for_update()
            .select(LaybyRow::as_select())
            .first::<LaybyRow>(conn)
            .optional()?
    } else {
        query
            .select(LaybyRow::as_select())
            .first::<LaybyRow>(conn)
            .optional()?
    };
    Ok(row.map(Into::into))
}

pub fn lines(conn: &mut PgConnection, ids: &[Uuid]) -> QueryResult<Vec<LaybyLine>> {
    Ok(layby_lines::table
        .filter(layby_lines::layby_id.eq_any(ids))
        .select(LaybyLineRow::as_select())
        .load::<LaybyLineRow>(conn)?
        .into_iter()
        .map(Into::into)
        .collect())
}

pub fn payments(conn: &mut PgConnection, ids: &[Uuid]) -> QueryResult<Vec<LaybyPayment>> {
    Ok(layby_payments::table
        .filter(layby_payments::layby_id.eq_any(ids))
        .order(layby_payments::created_at.asc())
        .select(LaybyPaymentRow::as_select())
        .load::<LaybyPaymentRow>(conn)?
        .into_iter()
        .map(Into::into)
        .collect())
}

pub fn by_ids(conn: &mut PgConnection, ids: &[Uuid]) -> QueryResult<Vec<Layby>> {
    Ok(laybys::table
        .filter(laybys::id.eq_any(ids))
        .select(LaybyRow::as_select())
        .load::<LaybyRow>(conn)?
        .into_iter()
        .map(Into::into)
        .collect())
}

pub fn page(
    conn: &mut PgConnection,
    params: &crate::domain::page::PageParams,
    status: Option<LaybyStatus>,
) -> QueryResult<(Vec<Layby>, i64)> {
    use super::schema::customers;
    use diesel::PgTextExpressionMethods;
    let query = || {
        let mut query = laybys::table
            .inner_join(customers::table.on(customers::id.eq(laybys::customer_id)))
            .into_boxed();
        if let Some(q) = &params.q {
            let pattern = format!("%{q}%");
            query = query.filter(
                laybys::layby_number
                    .ilike(pattern.clone())
                    .or(customers::name.ilike(pattern)),
            );
        }
        if let Some(status) = status {
            query = query.filter(laybys::status.eq(status));
        }
        query
    };
    let total = query().count().get_result(conn)?;
    let rows = query()
        .select(LaybyRow::as_select())
        .order((laybys::created_at.desc(), laybys::layby_number.desc()))
        .limit(params.limit)
        .offset(params.offset)
        .load::<LaybyRow>(conn)?;
    Ok((rows.into_iter().map(Into::into).collect(), total))
}

pub fn save(
    conn: &mut PgConnection,
    before: &Layby,
    next: &Layby,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::update(laybys::table.find(next.id))
        .set((
            laybys::updated_at.eq(now),
            (before.status != next.status).then(|| laybys::status.eq(next.status)),
            (before.amount_paid != next.amount_paid)
                .then(|| laybys::amount_paid.eq(next.amount_paid)),
            (before.invoice_id != next.invoice_id).then(|| laybys::invoice_id.eq(next.invoice_id)),
        ))
        .execute(conn)?;
    Ok(())
}

/// Laybys in customer statements and business-wide exports, newest first.
pub fn list_for_customer(
    conn: &mut PgConnection,
    customer: Option<Uuid>,
) -> QueryResult<Vec<Layby>> {
    let mut query = laybys::table.into_boxed();
    if let Some(id) = customer {
        query = query.filter(laybys::customer_id.eq(id));
    }
    Ok(query
        .order(laybys::created_at.desc())
        .select(LaybyRow::as_select())
        .load::<LaybyRow>(conn)?
        .into_iter()
        .map(Into::into)
        .collect())
}
