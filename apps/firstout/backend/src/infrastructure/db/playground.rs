//! Playground lookups and historical timestamps used only by the demo seed.

use chrono::{Days, NaiveDate};
use diesel::{
    OptionalExtension, PgConnection, QueryResult,
    dsl::{exists, select, sql},
    prelude::*,
    sql_types::{BigInt, Text},
};
use rust_decimal::Decimal;
use uuid::Uuid;

use crate::domain::{playground::OrderDates, time::Timestamp};

use super::schema::{
    bills, customers, invoice_lines, landing_bills, laybys, location_stock, locations, payments,
    proformas, purchase_orders, tax_invoices, transfers,
};

diesel::define_sql_function! {
    fn lower(value: Text) -> Text;
}

diesel::define_sql_function! {
    fn starts_with(value: Text, prefix: Text) -> Bool;
}

pub(crate) fn active_location(conn: &mut PgConnection, name: &str) -> QueryResult<Option<Uuid>> {
    locations::table
        .filter(lower(locations::name).eq(name.to_lowercase()))
        .filter(locations::is_archived.eq(false))
        .select(locations::id)
        .first(conn)
        .optional()
}

pub(crate) fn customer_by_name(conn: &mut PgConnection, name: &str) -> QueryResult<Option<Uuid>> {
    let ids = customers::table
        .filter(lower(customers::name).eq(name.to_lowercase()))
        .select(customers::id)
        .limit(2)
        .load::<Uuid>(conn)?;
    match ids.as_slice() {
        [] => Ok(None),
        [id] => Ok(Some(*id)),
        _ => Err(diesel::result::Error::QueryBuilderError(
            "Ambiguous playground customer name".into(),
        )),
    }
}

pub(crate) fn pdf_keys(conn: &mut PgConnection) -> QueryResult<Vec<String>> {
    let mut keys: Vec<String> = proformas::table
        .order((proformas::invoice_date.desc(), proformas::invoice_number))
        .select(proformas::pdf_storage_key)
        .load(conn)?;
    keys.extend(
        landing_bills::table
            .select(landing_bills::pdf_storage_key)
            .load::<String>(conn)?,
    );
    keys.extend(
        bills::table
            .order(bills::bill_number)
            .select(bills::pdf_storage_key)
            .load::<Option<String>>(conn)?
            .into_iter()
            .flatten(),
    );
    Ok(keys)
}

pub(crate) fn has_invoice_line(conn: &mut PgConnection, description: &str) -> QueryResult<bool> {
    select(exists(
        invoice_lines::table.filter(invoice_lines::description.eq(description)),
    ))
    .get_result(conn)
}

pub(crate) fn has_layby(conn: &mut PgConnection, notes: &str) -> QueryResult<bool> {
    select(exists(laybys::table.filter(laybys::notes.eq(notes)))).get_result(conn)
}

pub(crate) fn has_bill(conn: &mut PgConnection, reference: &str) -> QueryResult<bool> {
    select(exists(
        bills::table.filter(bills::supplier_ref.eq(reference)),
    ))
    .get_result(conn)
}

pub(crate) fn invoice_count(conn: &mut PgConnection, prefix: &str) -> QueryResult<i64> {
    invoice_lines::table
        .filter(starts_with(invoice_lines::description, prefix))
        .select(sql::<BigInt>("count(DISTINCT invoice_id)"))
        .first(conn)
}

pub(crate) fn invoice_ids(conn: &mut PgConnection, description: &str) -> QueryResult<Vec<Uuid>> {
    invoice_lines::table
        .filter(invoice_lines::description.eq(description))
        .select(invoice_lines::invoice_id)
        .distinct()
        .load(conn)
}

pub(crate) fn has_layby_prefix(conn: &mut PgConnection, prefix: &str) -> QueryResult<bool> {
    select(exists(
        laybys::table.filter(starts_with(laybys::notes.assume_not_null(), prefix)),
    ))
    .get_result(conn)
}

pub(crate) fn invoice_balance(
    conn: &mut PgConnection,
    id: Uuid,
) -> QueryResult<Option<(Decimal, Decimal, NaiveDate)>> {
    tax_invoices::table
        .find(id)
        .select((
            tax_invoices::total_inc_vat,
            tax_invoices::amount_paid,
            tax_invoices::issue_date,
        ))
        .for_update()
        .first(conn)
        .optional()
}

pub(crate) fn stamp_order(
    conn: &mut PgConnection,
    id: Uuid,
    dates: OrderDates,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::update(purchase_orders::table.find(id))
        .set((
            purchase_orders::ordered_at.eq(Some(dates.ordered)),
            purchase_orders::on_water_at.eq(Some(dates.on_water)),
            purchase_orders::landed_at.eq(Some(dates.landed)),
            purchase_orders::received_at.eq(Some(dates.received)),
            purchase_orders::updated_at.eq(*now),
        ))
        .execute(conn)?;
    Ok(())
}

pub(crate) fn stamp_transfer(
    conn: &mut PgConnection,
    id: Uuid,
    created: Timestamp,
    now: Timestamp,
) -> QueryResult<()> {
    let (dispatched, received): (Option<chrono::NaiveDateTime>, Option<chrono::NaiveDateTime>) =
        transfers::table
            .find(id)
            .select((transfers::dispatched_at, transfers::received_at))
            .first(conn)?;
    diesel::update(transfers::table.find(id))
        .set((
            transfers::created_at.eq(*created),
            dispatched.map(|_| transfers::dispatched_at.eq(*created + Days::new(1))),
            received.map(|_| transfers::received_at.eq(*created + Days::new(3))),
            transfers::updated_at.eq(*now),
        ))
        .execute(conn)?;
    Ok(())
}

pub(crate) fn stamp_invoice(
    conn: &mut PgConnection,
    id: Uuid,
    payment: Option<Uuid>,
    day: NaiveDate,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::update(
        tax_invoices::table
            .find(id)
            .filter(tax_invoices::issue_date.ne(day)),
    )
    .set((
        tax_invoices::issue_date.eq(day),
        tax_invoices::updated_at.eq(*now),
    ))
    .execute(conn)?;
    if let Some(id) = payment {
        diesel::update(payments::table.find(id).filter(payments::paid_on.ne(day)))
            .set((payments::paid_on.eq(day), payments::updated_at.eq(*now)))
            .execute(conn)?;
    }
    Ok(())
}

pub(crate) fn age_stock(
    conn: &mut PgConnection,
    warehouse: Uuid,
    skus: &[Uuid],
    aged: Timestamp,
) -> QueryResult<()> {
    diesel::update(
        location_stock::table
            .filter(location_stock::location_id.eq(warehouse))
            .filter(location_stock::sku_id.eq_any(skus)),
    )
    .set(location_stock::updated_at.eq(*aged))
    .execute(conn)?;
    Ok(())
}
