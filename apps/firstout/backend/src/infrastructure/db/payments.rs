//! `payments` and `payment_allocations`.

use std::collections::HashMap;

use chrono::NaiveDate;
use diesel::{
    dsl::{case_when, count_star, exists, sum},
    pg::Pg,
    prelude::*,
    sql_types::{Bool, Nullable},
};
use rust_decimal::Decimal;
use uuid::Uuid;

use super::schema::{bills, customers, payment_allocations, payments, suppliers, tax_invoices};
use crate::domain::{
    page::{Page, PageParams},
    payments::{Payment, PaymentAllocation, PaymentDirection, PaymentFilter, PaymentTender},
    time::{Timestamp, UtcTimestamp},
};

#[derive(Queryable, Selectable)]
#[diesel(table_name = payments)]
#[diesel(check_for_backend(Pg))]
struct PaymentRow {
    id: Uuid,
    payment_number: String,
    direction: PaymentDirection,
    invoice_id: Option<Uuid>,
    bill_id: Option<Uuid>,
    customer_id: Option<Uuid>,
    supplier_id: Option<Uuid>,
    bank_account_code: Option<String>,
    amount: Decimal,
    currency: String,
    fx_to_zar: Decimal,
    amount_zar: Decimal,
    fx_gain_loss_zar: Decimal,
    paid_on: NaiveDate,
    tender: Option<PaymentTender>,
    reference: Option<String>,
    is_reconciled: bool,
    reconciled_at: Option<Timestamp>,
    voided_at: Option<UtcTimestamp>,
    voided_by_id: Option<Uuid>,
    void_reason: Option<String>,
    created_at: Timestamp,
    updated_at: Timestamp,
}

impl PaymentRow {
    fn with(self, allocations: Vec<PaymentAllocation>) -> Payment {
        Payment {
            id: self.id,
            payment_number: self.payment_number,
            direction: self.direction,
            invoice_id: self.invoice_id,
            bill_id: self.bill_id,
            customer_id: self.customer_id,
            supplier_id: self.supplier_id,
            bank_account_code: self.bank_account_code,
            amount: self.amount,
            currency: self.currency,
            fx_to_zar: self.fx_to_zar,
            amount_zar: self.amount_zar,
            fx_gain_loss_zar: self.fx_gain_loss_zar,
            paid_on: self.paid_on,
            tender: self.tender,
            reference: self.reference,
            is_reconciled: self.is_reconciled,
            reconciled_at: self.reconciled_at,
            voided_at: self.voided_at,
            voided_by_id: self.voided_by_id,
            void_reason: self.void_reason,
            created_at: self.created_at,
            updated_at: self.updated_at,
            allocations,
        }
    }
}

#[derive(Queryable, Selectable)]
#[diesel(table_name = payment_allocations)]
#[diesel(check_for_backend(Pg))]
struct AllocationRow {
    payment_id: Uuid,
    id: Uuid,
    invoice_id: Option<Uuid>,
    bill_id: Option<Uuid>,
    amount: Decimal,
    amount_zar: Decimal,
    cleared_zar: Decimal,
    applied_on: Option<NaiveDate>,
    reversed_at: Option<UtcTimestamp>,
}

impl From<AllocationRow> for PaymentAllocation {
    fn from(row: AllocationRow) -> Self {
        Self {
            id: row.id,
            invoice_id: row.invoice_id,
            bill_id: row.bill_id,
            amount: row.amount,
            amount_zar: row.amount_zar,
            cleared_zar: row.cleared_zar,
            applied_on: row.applied_on,
            reversed_at: row.reversed_at,
        }
    }
}

/// Adds the allocations, in the order of their IDs.
fn load(conn: &mut PgConnection, rows: Vec<PaymentRow>) -> QueryResult<Vec<Payment>> {
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    let ids: Vec<Uuid> = rows.iter().map(|row| row.id).collect();
    let found = payment_allocations::table
        .filter(payment_allocations::payment_id.eq_any(ids))
        .order(payment_allocations::id)
        .select(AllocationRow::as_select())
        .load(conn)?;
    let mut by_payment: HashMap<Uuid, Vec<PaymentAllocation>> = HashMap::new();
    for row in found {
        by_payment
            .entry(row.payment_id)
            .or_default()
            .push(row.into());
    }
    Ok(rows
        .into_iter()
        .map(|row| {
            let allocations = by_payment.remove(&row.id).unwrap_or_default();
            row.with(allocations)
        })
        .collect())
}

pub fn by_id(conn: &mut PgConnection, id: Uuid) -> QueryResult<Option<Payment>> {
    let found = payments::table
        .find(id)
        .select(PaymentRow::as_select())
        .load(conn)?;
    Ok(load(conn, found)?.pop())
}

/// The payment as it is now, with its row locked.
pub fn lock(conn: &mut PgConnection, id: Uuid) -> QueryResult<Option<Payment>> {
    let found = payments::table
        .find(id)
        .select(PaymentRow::as_select())
        .for_update()
        .load(conn)?;
    Ok(load(conn, found)?.pop())
}

/// In no order.
pub fn list_by_ids(conn: &mut PgConnection, ids: &[Uuid]) -> QueryResult<Vec<Payment>> {
    let found = payments::table
        .filter(payments::id.eq_any(ids))
        .select(PaymentRow::as_select())
        .load(conn)?;
    load(conn, found)
}

type Condition = Box<dyn BoxableExpression<payments::table, Pg, SqlType = Nullable<Bool>>>;

/// Paid directly, or by an allocation that stands.
fn pays_invoice(id: Uuid) -> Condition {
    let allocated = payment_allocations::table
        .filter(payment_allocations::payment_id.eq(payments::id))
        .filter(payment_allocations::invoice_id.eq(id))
        .filter(payment_allocations::reversed_at.is_null());
    Box::new(payments::invoice_id.eq(id).or(exists(allocated)))
}

fn pays_bill(id: Uuid) -> Condition {
    let allocated = payment_allocations::table
        .filter(payment_allocations::payment_id.eq(payments::id))
        .filter(payment_allocations::bill_id.eq(id));
    Box::new(payments::bill_id.eq(id).or(exists(allocated)))
}

fn is_from(customer_id: Uuid) -> Condition {
    let invoiced = tax_invoices::table
        .filter(payments::invoice_id.eq(tax_invoices::id.nullable()))
        .filter(tax_invoices::customer_id.eq(customer_id));
    Box::new(payments::customer_id.eq(customer_id).or(exists(invoiced)))
}

/// Part of the payment's number, or of its customer's or supplier's name. The text may hold
/// `%` and `_` wildcards.
fn mentions(text: &str) -> Condition {
    let pattern = format!("%{text}%");
    let customer = customers::table
        .filter(payments::customer_id.eq(customers::id.nullable()))
        .filter(customers::name.ilike(pattern.clone()));
    let supplier = suppliers::table
        .filter(payments::supplier_id.eq(suppliers::id.nullable()))
        .filter(suppliers::name.ilike(pattern.clone()));
    let invoiced = tax_invoices::table
        .inner_join(customers::table.on(customers::id.eq(tax_invoices::customer_id)))
        .filter(payments::invoice_id.eq(tax_invoices::id.nullable()))
        .filter(customers::name.ilike(pattern.clone()));
    let billed = bills::table
        .inner_join(suppliers::table.on(suppliers::id.eq(bills::supplier_id)))
        .filter(payments::bill_id.eq(bills::id.nullable()))
        .filter(suppliers::name.ilike(pattern.clone()));
    Box::new(
        payments::payment_number
            .ilike(pattern)
            .or(exists(customer))
            .or(exists(supplier))
            .or(exists(invoiced))
            .or(exists(billed))
            .nullable(),
    )
}

/// Latest first.
pub fn list_page(
    conn: &mut PgConnection,
    params: &PageParams,
    filter: PaymentFilter,
) -> QueryResult<Page<Payment>> {
    let filtered = || {
        let conditions = [
            filter.invoice_id.map(pays_invoice),
            filter.bill_id.map(pays_bill),
            filter.customer_id.map(is_from),
            params.q.as_deref().map(mentions),
        ];
        let query = payments::table.into_boxed();
        conditions
            .into_iter()
            .flatten()
            .fold(query, |query, condition| query.filter(condition))
    };
    let total = filtered().count().get_result(conn)?;
    let found = filtered()
        .order((payments::paid_on.desc(), payments::payment_number.desc()))
        .limit(params.limit)
        .offset(params.offset)
        .select(PaymentRow::as_select())
        .load(conn)?;
    Ok(Page {
        items: load(conn, found)?,
        total,
    })
}

/// What was paid on or after `start` and before `end` per direction, without voided payments.
pub fn totals_by_direction(
    conn: &mut PgConnection,
    start: NaiveDate,
    end: NaiveDate,
) -> QueryResult<Vec<(PaymentDirection, i64, Option<Decimal>)>> {
    payments::table
        .filter(payments::voided_at.is_null())
        .filter(payments::paid_on.ge(start))
        .filter(payments::paid_on.lt(end))
        .group_by(payments::direction)
        .select((payments::direction, count_star(), sum(payments::amount_zar)))
        .load(conn)
}

/// How many payments no bank line explains yet, and money in less money out of them.
pub fn unreconciled(conn: &mut PgConnection) -> QueryResult<(i64, Option<Decimal>)> {
    let nothing = Decimal::ZERO;
    let signed = case_when(
        payments::direction.eq(PaymentDirection::In),
        payments::amount_zar,
    )
    .otherwise(nothing.into_sql::<diesel::sql_types::Numeric>() - payments::amount_zar);
    payments::table
        .filter(payments::voided_at.is_null())
        .filter(payments::is_reconciled.eq(false))
        .select((count_star(), sum(signed)))
        .first(conn)
}

/// Whether any payment, also a voided one, was made on this bill alone.
pub fn bill_has_payment(
    conn: &mut PgConnection,
    bill_id: Uuid,
    with_voided: bool,
) -> QueryResult<bool> {
    let paid = payments::table.filter(payments::bill_id.eq(bill_id));
    let live = paid.filter(payments::voided_at.is_null());
    if with_voided {
        diesel::select(exists(paid)).get_result(conn)
    } else {
        diesel::select(exists(live)).get_result(conn)
    }
}

/// Adds a payment with its allocations. Returns it as stored.
pub fn insert(conn: &mut PgConnection, payment: &Payment) -> QueryResult<Payment> {
    let stored = diesel::insert_into(payments::table)
        .values((
            (
                payments::id.eq(payment.id),
                payments::payment_number.eq(&payment.payment_number),
                payments::direction.eq(payment.direction),
                payments::invoice_id.eq(payment.invoice_id),
                payments::bill_id.eq(payment.bill_id),
                payments::customer_id.eq(payment.customer_id),
                payments::supplier_id.eq(payment.supplier_id),
                payments::bank_account_code.eq(&payment.bank_account_code),
                payments::amount.eq(payment.amount),
                payments::currency.eq(&payment.currency),
                payments::fx_to_zar.eq(payment.fx_to_zar),
                payments::amount_zar.eq(payment.amount_zar),
            ),
            (
                payments::fx_gain_loss_zar.eq(payment.fx_gain_loss_zar),
                payments::paid_on.eq(payment.paid_on),
                payments::tender.eq(payment.tender),
                payments::reference.eq(&payment.reference),
                payments::is_reconciled.eq(payment.is_reconciled),
                payments::reconciled_at.eq(payment.reconciled_at),
                payments::created_at.eq(payment.created_at),
                payments::updated_at.eq(payment.updated_at),
            ),
        ))
        .returning(PaymentRow::as_returning())
        .get_result(conn)?;
    // Keep the stored scales and the same order as load(), without a response
    // query inside the posting transaction. A single-document receipt has no rows.
    let mut allocations = Vec::with_capacity(payment.allocations.len());
    for allocation in &payment.allocations {
        allocations.push(insert_allocation(conn, payment.id, allocation)?);
    }
    allocations.sort_unstable_by_key(|row| row.id);
    Ok(stored.with(allocations))
}

pub fn insert_allocation(
    conn: &mut PgConnection,
    payment_id: Uuid,
    allocation: &PaymentAllocation,
) -> QueryResult<PaymentAllocation> {
    diesel::insert_into(payment_allocations::table)
        .values((
            payment_allocations::id.eq(allocation.id),
            payment_allocations::payment_id.eq(payment_id),
            payment_allocations::invoice_id.eq(allocation.invoice_id),
            payment_allocations::bill_id.eq(allocation.bill_id),
            payment_allocations::amount.eq(allocation.amount),
            payment_allocations::amount_zar.eq(allocation.amount_zar),
            payment_allocations::cleared_zar.eq(allocation.cleared_zar),
            payment_allocations::applied_on.eq(allocation.applied_on),
        ))
        .returning(AllocationRow::as_returning())
        .get_result(conn)
        .map(Into::into)
}

pub fn set_allocation_reversed(
    conn: &mut PgConnection,
    id: Uuid,
    at: UtcTimestamp,
) -> QueryResult<()> {
    diesel::update(payment_allocations::table.find(id))
        .set(payment_allocations::reversed_at.eq(at))
        .execute(conn)
        .map(|_| ())
}

/// Writes the fields that differ from `before`, and no other: voiding, reconciling, and the
/// rand amount a bank line turns out to have. Allocations are not touched.
pub fn save(
    conn: &mut PgConnection,
    before: &Payment,
    payment: &Payment,
    now: Timestamp,
) -> QueryResult<()> {
    if before == payment {
        return Ok(());
    }
    macro_rules! changed {
        ($field:ident) => {
            (before.$field != payment.$field).then(|| payments::$field.eq(payment.$field.clone()))
        };
    }
    diesel::update(payments::table.find(payment.id))
        .set((
            changed!(amount_zar),
            changed!(fx_gain_loss_zar),
            changed!(is_reconciled),
            changed!(reconciled_at),
            changed!(voided_at),
            changed!(voided_by_id),
            changed!(void_reason),
            payments::updated_at.eq(now),
        ))
        .execute(conn)
        .map(|_| ())
}
