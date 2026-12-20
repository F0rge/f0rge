pub mod handoffs;

use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde_json::Value;
use uuid::Uuid;

use super::schema::{sales_order_lines, sales_order_payments, sales_orders};
use crate::domain::{sales_orders::*, time::Timestamp};
use diesel::{pg::PgConnection, prelude::*};

#[derive(Queryable, Selectable, Insertable)]
#[diesel(table_name = sales_orders, check_for_backend(diesel::pg::Pg))]
struct SalesOrderRow {
    id: Uuid,
    created_at: Timestamp,
    updated_at: Timestamp,
    so_number: String,
    customer_id: Uuid,
    quote_id: Option<Uuid>,
    location_id: Option<Uuid>,
    invoice_id: Option<Uuid>,
    hold_stock: bool,
    awaiting_stock: bool,
    status: SalesOrderStatus,
    subtotal_ex_vat: Decimal,
    vat_amount: Decimal,
    total_inc_vat: Decimal,
    amount_paid: Decimal,
    notes: Option<String>,
    created_by_user_id: Option<Uuid>,
    fulfillment_promise: Option<Value>,
    is_archive: bool,
    prices_include_vat: bool,
    cin7_source_payload: Option<Value>,
    vat_rate: Decimal,
}

impl From<SalesOrderRow> for SalesOrder {
    fn from(row: SalesOrderRow) -> Self {
        Self {
            id: row.id,
            created_at: row.created_at,
            updated_at: row.updated_at,
            so_number: row.so_number,
            customer_id: row.customer_id,
            quote_id: row.quote_id,
            location_id: row.location_id,
            invoice_id: row.invoice_id,
            hold_stock: row.hold_stock,
            awaiting_stock: row.awaiting_stock,
            status: row.status,
            subtotal_ex_vat: row.subtotal_ex_vat,
            vat_amount: row.vat_amount,
            total_inc_vat: row.total_inc_vat,
            amount_paid: row.amount_paid,
            notes: row.notes,
            created_by_user_id: row.created_by_user_id,
            fulfillment_promise: row.fulfillment_promise,
            is_archive: row.is_archive,
            prices_include_vat: row.prices_include_vat,
            cin7_source_payload: row.cin7_source_payload,
            vat_rate: row.vat_rate,
        }
    }
}

impl From<SalesOrder> for SalesOrderRow {
    fn from(row: SalesOrder) -> Self {
        Self {
            id: row.id,
            created_at: row.created_at,
            updated_at: row.updated_at,
            so_number: row.so_number,
            customer_id: row.customer_id,
            quote_id: row.quote_id,
            location_id: row.location_id,
            invoice_id: row.invoice_id,
            hold_stock: row.hold_stock,
            awaiting_stock: row.awaiting_stock,
            status: row.status,
            subtotal_ex_vat: row.subtotal_ex_vat,
            vat_amount: row.vat_amount,
            total_inc_vat: row.total_inc_vat,
            amount_paid: row.amount_paid,
            notes: row.notes,
            created_by_user_id: row.created_by_user_id,
            fulfillment_promise: row.fulfillment_promise,
            is_archive: row.is_archive,
            prices_include_vat: row.prices_include_vat,
            cin7_source_payload: row.cin7_source_payload,
            vat_rate: row.vat_rate,
        }
    }
}

pub fn insert(conn: &mut PgConnection, row: SalesOrder) -> QueryResult<()> {
    diesel::insert_into(sales_orders::table)
        .values(SalesOrderRow::from(row))
        .execute(conn)?;
    Ok(())
}

#[derive(Queryable, Selectable, Insertable)]
#[diesel(table_name = sales_order_lines, check_for_backend(diesel::pg::Pg))]
struct SalesOrderLineRow {
    id: Uuid,
    created_at: Timestamp,
    updated_at: Timestamp,
    sales_order_id: Uuid,
    sku_id: Uuid,
    qty: i32,
    unit_ex_vat: Decimal,
    description: String,
    notes: Option<String>,
    held_qty: i32,
    hold_location_id: Option<Uuid>,
    hold_unit_cost_zar: Option<Decimal>,
    fulfillment_promise: Option<Value>,
    price_warning: Option<String>,
    discount_percent: Option<Decimal>,
    kit_hold: Option<Value>,
}

impl From<SalesOrderLineRow> for SalesOrderLine {
    fn from(row: SalesOrderLineRow) -> Self {
        Self {
            id: row.id,
            created_at: row.created_at,
            updated_at: row.updated_at,
            sales_order_id: row.sales_order_id,
            sku_id: row.sku_id,
            qty: row.qty,
            unit_ex_vat: row.unit_ex_vat,
            description: row.description,
            notes: row.notes,
            held_qty: row.held_qty,
            hold_location_id: row.hold_location_id,
            hold_unit_cost_zar: row.hold_unit_cost_zar,
            fulfillment_promise: row.fulfillment_promise,
            price_warning: row.price_warning,
            discount_percent: row.discount_percent,
            kit_hold: row.kit_hold,
        }
    }
}

impl From<SalesOrderLine> for SalesOrderLineRow {
    fn from(row: SalesOrderLine) -> Self {
        Self {
            id: row.id,
            created_at: row.created_at,
            updated_at: row.updated_at,
            sales_order_id: row.sales_order_id,
            sku_id: row.sku_id,
            qty: row.qty,
            unit_ex_vat: row.unit_ex_vat,
            description: row.description,
            notes: row.notes,
            held_qty: row.held_qty,
            hold_location_id: row.hold_location_id,
            hold_unit_cost_zar: row.hold_unit_cost_zar,
            fulfillment_promise: row.fulfillment_promise,
            price_warning: row.price_warning,
            discount_percent: row.discount_percent,
            kit_hold: row.kit_hold,
        }
    }
}

pub fn insert_line(conn: &mut PgConnection, row: SalesOrderLine) -> QueryResult<()> {
    diesel::insert_into(sales_order_lines::table)
        .values(SalesOrderLineRow::from(row))
        .execute(conn)?;
    Ok(())
}

#[derive(Queryable, Selectable, Insertable)]
#[diesel(table_name = sales_order_payments, check_for_backend(diesel::pg::Pg))]
struct SalesOrderPaymentRow {
    id: Uuid,
    created_at: Timestamp,
    updated_at: Timestamp,
    sales_order_id: Uuid,
    amount: Decimal,
    tender: String,
    paid_on: NaiveDate,
}

impl From<SalesOrderPaymentRow> for SalesOrderPayment {
    fn from(row: SalesOrderPaymentRow) -> Self {
        Self {
            id: row.id,
            created_at: row.created_at,
            updated_at: row.updated_at,
            sales_order_id: row.sales_order_id,
            amount: row.amount,
            tender: row.tender,
            paid_on: row.paid_on,
        }
    }
}

impl From<SalesOrderPayment> for SalesOrderPaymentRow {
    fn from(row: SalesOrderPayment) -> Self {
        Self {
            id: row.id,
            created_at: row.created_at,
            updated_at: row.updated_at,
            sales_order_id: row.sales_order_id,
            amount: row.amount,
            tender: row.tender,
            paid_on: row.paid_on,
        }
    }
}

pub fn insert_payment(conn: &mut PgConnection, row: SalesOrderPayment) -> QueryResult<()> {
    diesel::insert_into(sales_order_payments::table)
        .values(SalesOrderPaymentRow::from(row))
        .execute(conn)?;
    Ok(())
}

pub fn by_id(conn: &mut PgConnection, id: Uuid, lock: bool) -> QueryResult<Option<SalesOrder>> {
    let query = sales_orders::table.find(id);
    let row = if lock {
        query
            .for_update()
            .select(SalesOrderRow::as_select())
            .first::<SalesOrderRow>(conn)
            .optional()?
    } else {
        query
            .select(SalesOrderRow::as_select())
            .first::<SalesOrderRow>(conn)
            .optional()?
    };
    Ok(row.map(Into::into))
}

pub fn lines(conn: &mut PgConnection, ids: &[Uuid]) -> QueryResult<Vec<SalesOrderLine>> {
    Ok(sales_order_lines::table
        .filter(sales_order_lines::sales_order_id.eq_any(ids))
        .select(SalesOrderLineRow::as_select())
        .load::<SalesOrderLineRow>(conn)?
        .into_iter()
        .map(Into::into)
        .collect())
}

pub fn payments(conn: &mut PgConnection, ids: &[Uuid]) -> QueryResult<Vec<SalesOrderPayment>> {
    Ok(sales_order_payments::table
        .filter(sales_order_payments::sales_order_id.eq_any(ids))
        .order(sales_order_payments::created_at.asc())
        .select(SalesOrderPaymentRow::as_select())
        .load::<SalesOrderPaymentRow>(conn)?
        .into_iter()
        .map(Into::into)
        .collect())
}

pub fn by_ids(conn: &mut PgConnection, ids: &[Uuid]) -> QueryResult<Vec<SalesOrder>> {
    Ok(sales_orders::table
        .filter(sales_orders::id.eq_any(ids))
        .select(SalesOrderRow::as_select())
        .load::<SalesOrderRow>(conn)?
        .into_iter()
        .map(Into::into)
        .collect())
}

pub fn page(
    conn: &mut PgConnection,
    params: &crate::domain::page::PageParams,
    status: Option<SalesOrderStatus>,
    customer_id: Option<Uuid>,
) -> QueryResult<(Vec<SalesOrder>, i64)> {
    use super::schema::customers;
    use diesel::PgTextExpressionMethods;
    let query = || {
        let mut query = sales_orders::table
            .inner_join(customers::table.on(customers::id.eq(sales_orders::customer_id)))
            .into_boxed();
        if let Some(q) = &params.q {
            let pattern = format!("%{q}%");
            query = query.filter(
                sales_orders::so_number
                    .ilike(pattern.clone())
                    .or(customers::name.ilike(pattern)),
            );
        }
        if let Some(status) = status {
            query = query.filter(sales_orders::status.eq(status));
        }
        if let Some(id) = customer_id {
            query = query.filter(sales_orders::customer_id.eq(id));
        }
        query
    };
    let total = query().count().get_result(conn)?;
    let rows = query()
        .select(SalesOrderRow::as_select())
        .order((
            sales_orders::created_at.desc(),
            sales_orders::so_number.desc(),
        ))
        .limit(params.limit)
        .offset(params.offset)
        .load::<SalesOrderRow>(conn)?;
    Ok((rows.into_iter().map(Into::into).collect(), total))
}

pub fn by_quote(conn: &mut PgConnection, id: Uuid) -> QueryResult<bool> {
    diesel::select(diesel::dsl::exists(
        sales_orders::table.filter(sales_orders::quote_id.eq(id)),
    ))
    .get_result(conn)
}

pub fn for_customer(conn: &mut PgConnection, id: Uuid) -> QueryResult<Vec<SalesOrder>> {
    Ok(sales_orders::table
        .filter(sales_orders::customer_id.eq(id))
        .order(sales_orders::created_at.desc())
        .select(SalesOrderRow::as_select())
        .load::<SalesOrderRow>(conn)?
        .into_iter()
        .map(Into::into)
        .collect())
}

pub fn unresolved_refund(conn: &mut PgConnection, id: Uuid) -> QueryResult<bool> {
    use super::schema::{ops_commerce_orders as handoffs, ops_commerce_refunds as refunds};
    let matching = refunds::table
        .inner_join(handoffs::table.on(handoffs::id.eq(refunds::handoff_id)))
        .filter(handoffs::sales_order_id.eq(id))
        .filter(handoffs::channel.eq("storefront"))
        .filter(refunds::status.eq_any([
            "requested",
            "dispatching",
            "unknown",
            "pending",
            "needs_review",
        ]));
    diesel::select(diesel::dsl::exists(matching)).get_result(conn)
}

pub fn save(
    conn: &mut PgConnection,
    before: &SalesOrder,
    next: &SalesOrder,
    now: Timestamp,
) -> QueryResult<()> {
    if before == next {
        return Ok(());
    }
    diesel::update(sales_orders::table.find(next.id))
        .set((
            sales_orders::updated_at.eq(now),
            (before.status != next.status).then(|| sales_orders::status.eq(next.status)),
            (before.hold_stock != next.hold_stock)
                .then(|| sales_orders::hold_stock.eq(next.hold_stock)),
            (before.awaiting_stock != next.awaiting_stock)
                .then(|| sales_orders::awaiting_stock.eq(next.awaiting_stock)),
            (before.location_id != next.location_id)
                .then(|| sales_orders::location_id.eq(next.location_id)),
            (before.invoice_id != next.invoice_id)
                .then(|| sales_orders::invoice_id.eq(next.invoice_id)),
            (before.created_by_user_id != next.created_by_user_id)
                .then(|| sales_orders::created_by_user_id.eq(next.created_by_user_id)),
            (before.amount_paid != next.amount_paid)
                .then(|| sales_orders::amount_paid.eq(next.amount_paid)),
        ))
        .execute(conn)?;
    Ok(())
}

pub fn save_hold(
    conn: &mut PgConnection,
    before: &SalesOrderLine,
    next: &SalesOrderLine,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::update(sales_order_lines::table.find(next.id))
        .set((
            sales_order_lines::updated_at.eq(now),
            (before.held_qty != next.held_qty)
                .then(|| sales_order_lines::held_qty.eq(next.held_qty)),
            (before.hold_location_id != next.hold_location_id)
                .then(|| sales_order_lines::hold_location_id.eq(next.hold_location_id)),
            (before.hold_unit_cost_zar != next.hold_unit_cost_zar)
                .then(|| sales_order_lines::hold_unit_cost_zar.eq(next.hold_unit_cost_zar)),
            (before.kit_hold != next.kit_hold)
                .then(|| sales_order_lines::kit_hold.eq(&next.kit_hold)),
        ))
        .execute(conn)?;
    Ok(())
}

pub fn location_names(
    conn: &mut PgConnection,
    team: Uuid,
    ids: &[Uuid],
) -> QueryResult<std::collections::HashMap<Uuid, String>> {
    use super::schema::locations;
    Ok(locations::table
        .filter(locations::team_id.eq(team))
        .filter(locations::id.eq_any(ids))
        .select((locations::id, locations::name))
        .load(conn)?
        .into_iter()
        .collect())
}

/// A sales order line for pick planning. The caller reads its own order and SKU projections.
pub fn line_by_id(conn: &mut PgConnection, id: Uuid) -> QueryResult<Option<SalesOrderLine>> {
    Ok(sales_order_lines::table
        .find(id)
        .select(SalesOrderLineRow::as_select())
        .first::<SalesOrderLineRow>(conn)
        .optional()?
        .map(Into::into))
}
