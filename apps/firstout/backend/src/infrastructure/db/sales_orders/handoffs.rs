//! Storefront handoff reads, including the row locks used during import.

use diesel::{PgConnection, prelude::*};
use serde_json::Value;
use uuid::Uuid;

use crate::domain::{sales_orders::CommerceOrder, time::Timestamp};

use super::super::schema::{ops_commerce_orders as handoffs, sales_orders};

#[derive(Queryable, Selectable)]
#[diesel(table_name = handoffs, check_for_backend(diesel::pg::Pg))]
struct CommerceOrderRow {
    id: Uuid,
    created_at: Timestamp,
    updated_at: Timestamp,
    company_id: Uuid,
    channel: String,
    external_order_id: String,
    external_payment_id: String,
    gateway_provider: String,
    gateway_reference: String,
    currency_code: String,
    captured_amount_minor: i32,
    payload_sha256: String,
    payload: Value,
    correlation_id: String,
    status: String,
    failure_code: Option<String>,
    attempt_count: i32,
    last_attempt_at: Option<Timestamp>,
    imported_at: Option<Timestamp>,
    sales_order_id: Uuid,
    payment_journal_id: Uuid,
    fulfillment_status: String,
    fulfillment_revision: i32,
    cancelled_at: Option<Timestamp>,
}
impl From<CommerceOrderRow> for CommerceOrder {
    fn from(row: CommerceOrderRow) -> Self {
        Self {
            id: row.id,
            created_at: row.created_at,
            updated_at: row.updated_at,
            company_id: row.company_id,
            channel: row.channel,
            external_order_id: row.external_order_id,
            external_payment_id: row.external_payment_id,
            gateway_provider: row.gateway_provider,
            gateway_reference: row.gateway_reference,
            currency_code: row.currency_code,
            captured_amount_minor: row.captured_amount_minor,
            payload_sha256: row.payload_sha256,
            payload: row.payload,
            correlation_id: row.correlation_id,
            status: row.status,
            failure_code: row.failure_code,
            attempt_count: row.attempt_count,
            last_attempt_at: row.last_attempt_at,
            imported_at: row.imported_at,
            sales_order_id: row.sales_order_id,
            payment_journal_id: row.payment_journal_id,
            fulfillment_status: row.fulfillment_status,
            fulfillment_revision: row.fulfillment_revision,
            cancelled_at: row.cancelled_at,
        }
    }
}

pub fn by_identity(
    conn: &mut PgConnection,
    company: Uuid,
    channel: &str,
    external_order: &str,
    lock: bool,
) -> QueryResult<Option<CommerceOrder>> {
    let query = handoffs::table
        .filter(handoffs::company_id.eq(company))
        .filter(handoffs::channel.eq(channel))
        .filter(handoffs::external_order_id.eq(external_order))
        .select(CommerceOrderRow::as_select());
    let row = if lock {
        query
            .for_update()
            .first::<CommerceOrderRow>(conn)
            .optional()?
    } else {
        query.first::<CommerceOrderRow>(conn).optional()?
    };
    Ok(row.map(Into::into))
}

pub fn payment_in_use(
    conn: &mut PgConnection,
    company: Uuid,
    channel: &str,
    external_payment: &str,
) -> QueryResult<bool> {
    let matching = handoffs::table
        .filter(handoffs::company_id.eq(company))
        .filter(handoffs::channel.eq(channel))
        .filter(handoffs::external_payment_id.eq(external_payment));
    diesel::select(diesel::dsl::exists(matching)).get_result(conn)
}

pub fn by_id(conn: &mut PgConnection, id: Uuid, lock: bool) -> QueryResult<Option<CommerceOrder>> {
    let query = handoffs::table
        .find(id)
        .select(CommerceOrderRow::as_select());
    let row = if lock {
        query
            .for_update()
            .first::<CommerceOrderRow>(conn)
            .optional()?
    } else {
        query.first::<CommerceOrderRow>(conn).optional()?
    };
    Ok(row.map(Into::into))
}

/// Non-locking read so fulfilment never inverts the handoff–order lock order.
pub fn by_sales_order(conn: &mut PgConnection, id: Uuid) -> QueryResult<Option<CommerceOrder>> {
    Ok(handoffs::table
        .filter(handoffs::sales_order_id.eq(id))
        .filter(handoffs::channel.eq("storefront"))
        .select(CommerceOrderRow::as_select())
        .first::<CommerceOrderRow>(conn)
        .optional()?
        .map(Into::into))
}

pub fn status_for_order(conn: &mut PgConnection, id: Uuid) -> QueryResult<Option<String>> {
    handoffs::table
        .filter(handoffs::sales_order_id.eq(id))
        .filter(handoffs::channel.eq("storefront"))
        .select(handoffs::status)
        .first(conn)
        .optional()
}

pub fn receipt_statuses(
    conn: &mut PgConnection,
    company: Uuid,
    external_orders: &[String],
) -> QueryResult<std::collections::HashMap<String, (String, bool)>> {
    let rows = handoffs::table
        .left_join(sales_orders::table.on(sales_orders::id.eq(handoffs::sales_order_id)))
        .filter(handoffs::company_id.eq(company))
        .filter(handoffs::channel.eq("storefront"))
        .filter(handoffs::external_order_id.eq_any(external_orders))
        .select((
            handoffs::external_order_id,
            handoffs::status,
            sales_orders::id.nullable(),
        ))
        .load::<(String, String, Option<Uuid>)>(conn)?;
    Ok(rows
        .into_iter()
        .map(|(external, status, id)| (external, (status, id.is_some())))
        .collect())
}

pub fn list_latest(
    conn: &mut PgConnection,
    company: Uuid,
    limit: i64,
) -> QueryResult<Vec<CommerceOrder>> {
    Ok(handoffs::table
        .filter(handoffs::company_id.eq(company))
        .order((handoffs::created_at.desc(), handoffs::id.desc()))
        .limit(limit)
        .select(CommerceOrderRow::as_select())
        .load::<CommerceOrderRow>(conn)?
        .into_iter()
        .map(Into::into)
        .collect())
}
