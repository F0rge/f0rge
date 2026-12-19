use diesel::{
    PgConnection,
    prelude::*,
    sql_query,
    sql_types::{Nullable, Text},
};
use rust_decimal::Decimal;
use uuid::Uuid;

use crate::domain::{sales_orders::CommerceOrder, time::Timestamp};

use super::schema::{
    customers, location_stock, ops_commerce_acknowledgements as acknowledgements,
    ops_commerce_orders as handoffs,
};

diesel::define_sql_function! { fn lower(value: Text) -> Text; }

/// Lapsed and archived customer records still own their historical paid commitments.
pub fn customer_for_email(conn: &mut PgConnection, email: &str) -> QueryResult<Option<Uuid>> {
    customers::table
        .filter(lower(customers::email.assume_not_null()).eq(email.to_lowercase()))
        .select(customers::id)
        .first(conn)
        .optional()
}

#[derive(QueryableByName)]
struct LocationId {
    #[diesel(sql_type = diesel::sql_types::Uuid)]
    id: Uuid,
}

/// Sort by preferred location, then by the Unicode case-folded name. The last key keeps
/// the legacy database name ordering when case-folded names are equal.
pub fn ordered_locations(
    conn: &mut PgConnection,
    preferred: Option<Uuid>,
) -> QueryResult<Vec<Uuid>> {
    sql_query(
        r#"SELECT id FROM locations WHERE NOT is_archived AND type IN ('warehouse', 'showroom')
         ORDER BY (id IS NOT DISTINCT FROM $1) DESC, casefold(name COLLATE pg_unicode_fast) COLLATE "C", name"#,
    )
    .bind::<Nullable<diesel::sql_types::Uuid>, _>(preferred)
    .load::<LocationId>(conn)
    .map(|rows| rows.into_iter().map(|row| row.id).collect())
}

pub fn stock_at_locations(
    conn: &mut PgConnection,
    ids: &[Uuid],
    sku_ids: &[Uuid],
) -> QueryResult<Vec<(Uuid, Uuid, Decimal)>> {
    location_stock::table
        .filter(location_stock::location_id.eq_any(ids))
        .filter(location_stock::sku_id.eq_any(sku_ids))
        .select((
            location_stock::location_id,
            location_stock::sku_id,
            location_stock::on_hand,
        ))
        .load(conn)
}

pub fn insert(conn: &mut PgConnection, row: &CommerceOrder) -> QueryResult<()> {
    diesel::insert_into(handoffs::table)
        .values((
            handoffs::id.eq(row.id),
            handoffs::team_id.eq(row.company_id),
            handoffs::company_id.eq(row.company_id),
            handoffs::created_at.eq(row.created_at),
            handoffs::updated_at.eq(row.updated_at),
            handoffs::channel.eq(&row.channel),
            handoffs::external_order_id.eq(&row.external_order_id),
            handoffs::external_payment_id.eq(&row.external_payment_id),
            handoffs::gateway_provider.eq(&row.gateway_provider),
            handoffs::gateway_reference.eq(&row.gateway_reference),
            handoffs::currency_code.eq(&row.currency_code),
            handoffs::captured_amount_minor.eq(row.captured_amount_minor),
            handoffs::payload_sha256.eq(&row.payload_sha256),
            handoffs::payload.eq(&row.payload),
            handoffs::correlation_id.eq(&row.correlation_id),
            handoffs::status.eq(&row.status),
            handoffs::attempt_count.eq(row.attempt_count),
            handoffs::sales_order_id.eq(row.sales_order_id),
            handoffs::payment_journal_id.eq(row.payment_journal_id),
        ))
        .execute(conn)?;
    Ok(())
}

pub fn claim(conn: &mut PgConnection, row: &CommerceOrder, now: Timestamp) -> QueryResult<()> {
    diesel::update(handoffs::table.find(row.id))
        .set((
            handoffs::status.eq("processing"),
            handoffs::failure_code.eq(None::<&str>),
            handoffs::attempt_count.eq(handoffs::attempt_count + 1),
            handoffs::last_attempt_at.eq(now),
            handoffs::updated_at.eq(now),
        ))
        .execute(conn)?;
    Ok(())
}

pub fn fail(
    conn: &mut PgConnection,
    id: Uuid,
    status: &str,
    code: &str,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::update(
        handoffs::table
            .find(id)
            .filter(handoffs::status.ne("imported")),
    )
    .set((
        handoffs::status.eq(status),
        handoffs::failure_code.eq(code),
        handoffs::updated_at.eq(now),
    ))
    .execute(conn)?;
    Ok(())
}

pub fn import(conn: &mut PgConnection, id: Uuid, now: Timestamp) -> QueryResult<()> {
    diesel::update(handoffs::table.find(id))
        .set((
            handoffs::status.eq("imported"),
            handoffs::failure_code.eq(None::<&str>),
            handoffs::imported_at.eq(now),
            handoffs::updated_at.eq(now),
        ))
        .execute(conn)?;
    Ok(())
}

pub fn acknowledge(
    conn: &mut PgConnection,
    company: Uuid,
    commitment_id: &str,
    sku: Uuid,
    quantity: i32,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::insert_into(acknowledgements::table)
        .values((
            acknowledgements::id.eq(Uuid::new_v4()),
            acknowledgements::team_id.eq(company),
            acknowledgements::commitment_id.eq(commitment_id),
            acknowledgements::source_sku_id.eq(sku),
            acknowledgements::quantity.eq(quantity),
            acknowledgements::created_at.eq(now),
            acknowledgements::updated_at.eq(now),
        ))
        .execute(conn)?;
    Ok(())
}
