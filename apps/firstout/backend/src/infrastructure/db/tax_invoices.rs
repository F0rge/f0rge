//! `tax_invoices` and `invoice_lines`. The only writer of both: every write goes through
//! `insert` or `save`, so `payment_status` always follows the amounts.

use std::collections::HashMap;

use chrono::NaiveDate;
use diesel::{
    dsl::{count, sum},
    prelude::*,
};
use rust_decimal::Decimal;
use serde_json::Value;
use uuid::Uuid;

use super::{
    payment_terms::invoice_balance,
    rows::row,
    schema::{customers, invoice_lines, sales_staff, skus, tax_invoices},
};
use crate::domain::{
    page::{Page, PageParams},
    payments::{PaidDocumentKind, PaidInvoice, PaymentOpenDocument},
    settlement::SettlementStatus,
    tax_invoices::{InvoiceLine, InvoiceSource, KitFulfillment, NewInvoiceLine, TaxInvoice},
    time::{Timestamp, UtcTimestamp},
};

row! {
    struct InvoiceRow in tax_invoices for TaxInvoice {
        id: Uuid,
        invoice_number: String,
        customer_id: Uuid,
        issue_date: NaiveDate,
        due_date: Option<NaiveDate>,
        subtotal_ex_vat: Decimal,
        vat_amount: Decimal,
        total_inc_vat: Decimal,
        vat_rate: Decimal,
        amount_paid: Decimal,
        amount_credited: Decimal,
        payment_status: SettlementStatus,
        prices_include_vat: bool,
        is_archive: bool,
        on_account: bool,
        note_printed: Option<String>,
        note_internal: Option<String>,
        sales_staff_id: Option<Uuid>,
        source: InvoiceSource,
        archived_at: Option<UtcTimestamp>,
        archived_by_id: Option<Uuid>,
        created_at: Timestamp,
        updated_at: Timestamp,
    }
}

#[derive(Queryable, Selectable)]
#[diesel(table_name = invoice_lines)]
#[diesel(check_for_backend(diesel::pg::Pg))]
struct LineRow {
    id: Uuid,
    description: String,
    qty: i32,
    unit_ex_vat: Decimal,
    discount_percent: Option<Decimal>,
    ex_vat: Decimal,
    inc_vat: Decimal,
    vat_amount: Decimal,
    sort_order: i32,
    sku_id: Option<Uuid>,
    price_warning: Option<String>,
    unit_cost_zar: Option<Decimal>,
    kit_fulfillment: Option<Value>,
    till_no_stock_required: bool,
    exclude_from_commission: bool,
}

impl TryFrom<LineRow> for InvoiceLine {
    type Error = diesel::result::Error;

    fn try_from(row: LineRow) -> QueryResult<Self> {
        let kit_fulfillment = row
            .kit_fulfillment
            .filter(|stored| !stored.is_null())
            .map(serde_json::from_value)
            .transpose()
            .map_err(|cause| diesel::result::Error::DeserializationError(cause.into()))?;
        Ok(Self {
            id: row.id,
            description: row.description,
            qty: row.qty,
            unit_ex_vat: row.unit_ex_vat,
            discount_percent: row.discount_percent,
            ex_vat: row.ex_vat,
            inc_vat: row.inc_vat,
            vat_amount: row.vat_amount,
            sort_order: row.sort_order,
            sku_id: row.sku_id,
            price_warning: row.price_warning,
            unit_cost_zar: row.unit_cost_zar,
            kit_fulfillment,
            till_no_stock_required: row.till_no_stock_required,
            exclude_from_commission: row.exclude_from_commission,
        })
    }
}

pub fn by_id(conn: &mut PgConnection, id: Uuid) -> QueryResult<Option<TaxInvoice>> {
    let found = tax_invoices::table
        .find(id)
        .select(InvoiceRow::as_select())
        .first(conn)
        .optional()?;
    Ok(found.map(TaxInvoice::from))
}

/// The invoice as it is now, with its row locked. Payments, credit notes and returns all take
/// this lock before they change what is owed.
pub fn lock(conn: &mut PgConnection, id: Uuid) -> QueryResult<Option<TaxInvoice>> {
    let found = tax_invoices::table
        .find(id)
        .select(InvoiceRow::as_select())
        .for_update()
        .first(conn)
        .optional()?;
    Ok(found.map(TaxInvoice::from))
}

/// In the order of the document.
pub fn lines(conn: &mut PgConnection, invoice_id: Uuid) -> QueryResult<Vec<InvoiceLine>> {
    let rows = invoice_lines::table
        .filter(invoice_lines::invoice_id.eq(invoice_id))
        .order(invoice_lines::sort_order)
        .select(LineRow::as_select())
        .load(conn)?;
    rows.into_iter().map(InvoiceLine::try_from).collect()
}

/// With each customer's name, in no order.
pub fn list_by_ids(
    conn: &mut PgConnection,
    ids: &[Uuid],
) -> QueryResult<Vec<(TaxInvoice, String)>> {
    let rows: Vec<(InvoiceRow, String)> = tax_invoices::table
        .inner_join(customers::table.on(customers::id.eq(tax_invoices::customer_id)))
        .filter(tax_invoices::id.eq_any(ids))
        .select((InvoiceRow::as_select(), customers::name))
        .load(conn)?;
    Ok(rows.into_iter().map(named).collect())
}

fn named((row, customer_name): (InvoiceRow, String)) -> (TaxInvoice, String) {
    (row.into(), customer_name)
}

/// Latest first, with each customer's name and without imports. The search text may hold `%`
/// and `_` wildcards.
pub fn list_page(
    conn: &mut PgConnection,
    params: &PageParams,
) -> QueryResult<Page<(TaxInvoice, String)>> {
    let filtered = || {
        let mut query = tax_invoices::table
            .inner_join(customers::table.on(customers::id.eq(tax_invoices::customer_id)))
            .filter(tax_invoices::is_archive.eq(false))
            .into_boxed();
        if let Some(q) = &params.q {
            let pattern = format!("%{q}%");
            query = query.filter(
                tax_invoices::invoice_number
                    .ilike(pattern.clone())
                    .or(customers::name.ilike(pattern)),
            );
        }
        query
    };
    let total = filtered().count().get_result(conn)?;
    let rows: Vec<(InvoiceRow, String)> = filtered()
        .order((
            tax_invoices::issue_date.desc(),
            tax_invoices::invoice_number.desc(),
        ))
        .limit(params.limit)
        .offset(params.offset)
        .select((InvoiceRow::as_select(), customers::name))
        .load(conn)?;
    Ok(Page {
        items: rows.into_iter().map(named).collect(),
        total,
    })
}

/// The names of sales colleagues, active or not.
pub fn staff_names(
    conn: &mut PgConnection,
    mut ids: Vec<Uuid>,
) -> QueryResult<HashMap<Uuid, String>> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    ids.sort_unstable();
    ids.dedup();
    let rows: Vec<(Uuid, String)> = sales_staff::table
        .filter(sales_staff::id.eq_any(ids))
        .select((sales_staff::id, sales_staff::name))
        .load(conn)?;
    Ok(rows.into_iter().collect())
}

/// A sum in rand and how many invoices it is of.
type Bucket = (Option<Decimal>, i64);

/// Owing, overdue and on statement: `TaxInvoice::status` in SQL, without imports.
pub fn totals(conn: &mut PgConnection, today: NaiveDate) -> QueryResult<[Bucket; 3]> {
    let owing = || invoice_balance().gt(Decimal::ZERO);
    let overdue = || {
        tax_invoices::payment_status
            .ne(SettlementStatus::Paid)
            .and(tax_invoices::due_date.lt(today))
            .assume_not_null()
    };
    let on_statement = || {
        let not_due = tax_invoices::due_date
            .is_null()
            .or(tax_invoices::due_date.ge(today));
        tax_invoices::payment_status
            .eq(SettlementStatus::Unpaid)
            .and(tax_invoices::on_account)
            .and(not_due)
            .assume_not_null()
    };
    let (owing, overdue, on_statement) = tax_invoices::table
        .filter(tax_invoices::is_archive.eq(false))
        .select((
            (
                sum(invoice_balance()).aggregate_filter(owing()),
                count(tax_invoices::id).aggregate_filter(owing()),
            ),
            (
                sum(invoice_balance()).aggregate_filter(overdue()),
                count(tax_invoices::id).aggregate_filter(overdue()),
            ),
            (
                sum(invoice_balance()).aggregate_filter(on_statement()),
                count(tax_invoices::id).aggregate_filter(on_statement()),
            ),
        ))
        .first(conn)?;
    Ok([owing, overdue, on_statement])
}

/// Invoices a payment can settle, in no order.
pub fn open_documents(conn: &mut PgConnection) -> QueryResult<Vec<PaymentOpenDocument>> {
    let rows: Vec<(InvoiceRow, String)> = tax_invoices::table
        .inner_join(customers::table.on(customers::id.eq(tax_invoices::customer_id)))
        .filter(tax_invoices::is_archive.eq(false))
        .filter(invoice_balance().gt(Decimal::ZERO))
        .select((InvoiceRow::as_select(), customers::name))
        .load(conn)?;
    let document = |row| {
        let (invoice, contact_name) = named(row);
        PaymentOpenDocument {
            kind: PaidDocumentKind::Invoice,
            document_id: invoice.id,
            contact_name,
            party_id: Some(invoice.customer_id),
            issue_date: invoice.issue_date,
            currency: "ZAR".into(),
            fx_to_zar: Decimal::ONE,
            outstanding_foreign: invoice.balance(),
            outstanding_zar: invoice.balance(),
            number: invoice.invoice_number,
        }
    };
    Ok(rows.into_iter().map(document).collect())
}

/// Numbers and customers for payments that name these invoices.
pub fn paid(conn: &mut PgConnection, ids: &[Uuid]) -> QueryResult<Vec<PaidInvoice>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let rows: Vec<(Uuid, String, String)> = tax_invoices::table
        .inner_join(customers::table.on(customers::id.eq(tax_invoices::customer_id)))
        .filter(tax_invoices::id.eq_any(ids))
        .select((
            tax_invoices::id,
            tax_invoices::invoice_number,
            customers::name,
        ))
        .load(conn)?;
    let invoice = |(id, number, customer_name)| PaidInvoice {
        id,
        number,
        customer_name,
    };
    Ok(rows.into_iter().map(invoice).collect())
}

/// Adds an invoice and its lines. `payment_status` is worked out, and each line keeps its
/// SKU's commission flag as it is now. Returns both as stored.
pub fn insert(
    conn: &mut PgConnection,
    invoice: &TaxInvoice,
    lines: &[NewInvoiceLine],
) -> QueryResult<(TaxInvoice, Vec<InvoiceLine>)> {
    let stored = diesel::insert_into(tax_invoices::table)
        .values((
            (
                tax_invoices::id.eq(invoice.id),
                tax_invoices::invoice_number.eq(&invoice.invoice_number),
                tax_invoices::customer_id.eq(invoice.customer_id),
                tax_invoices::issue_date.eq(invoice.issue_date),
                tax_invoices::due_date.eq(invoice.due_date),
                tax_invoices::subtotal_ex_vat.eq(invoice.subtotal_ex_vat),
                tax_invoices::vat_amount.eq(invoice.vat_amount),
                tax_invoices::total_inc_vat.eq(invoice.total_inc_vat),
                tax_invoices::vat_rate.eq(invoice.vat_rate),
                tax_invoices::amount_paid.eq(invoice.amount_paid),
                tax_invoices::amount_credited.eq(invoice.amount_credited),
                tax_invoices::payment_status.eq(invoice.settlement()),
            ),
            (
                tax_invoices::prices_include_vat.eq(invoice.prices_include_vat),
                tax_invoices::is_archive.eq(invoice.is_archive),
                tax_invoices::on_account.eq(invoice.on_account),
                tax_invoices::note_printed.eq(&invoice.note_printed),
                tax_invoices::note_internal.eq(&invoice.note_internal),
                tax_invoices::sales_staff_id.eq(invoice.sales_staff_id),
                tax_invoices::source.eq(invoice.source),
                tax_invoices::created_at.eq(invoice.created_at),
                tax_invoices::updated_at.eq(invoice.updated_at),
            ),
        ))
        .returning(InvoiceRow::as_returning())
        .get_result(conn)?;
    let sku_ids: Vec<Uuid> = lines.iter().filter_map(|line| line.sku_id).collect();
    let excluded: Vec<Uuid> = skus::table
        .filter(skus::id.eq_any(sku_ids))
        .filter(skus::exclude_from_commission)
        .select(skus::id)
        .load(conn)?;
    let rows: Vec<_> = (0_i32..)
        .zip(lines)
        .map(|(sort_order, line)| {
            (
                invoice_lines::id.eq(Uuid::new_v4()),
                invoice_lines::invoice_id.eq(invoice.id),
                invoice_lines::description.eq(&line.description),
                invoice_lines::qty.eq(line.qty),
                invoice_lines::unit_ex_vat.eq(line.unit_ex_vat),
                invoice_lines::discount_percent.eq(line.discount_percent),
                invoice_lines::ex_vat.eq(line.ex_vat),
                invoice_lines::inc_vat.eq(line.inc_vat),
                invoice_lines::vat_amount.eq(line.vat_amount),
                invoice_lines::sort_order.eq(sort_order),
                invoice_lines::sku_id.eq(line.sku_id),
                invoice_lines::price_warning.eq(&line.price_warning),
                invoice_lines::till_no_stock_required.eq(line.till_no_stock_required),
                invoice_lines::exclude_from_commission
                    .eq(line.sku_id.is_some_and(|id| excluded.contains(&id))),
            )
        })
        .collect();
    diesel::insert_into(invoice_lines::table)
        .values(rows)
        .execute(conn)?;
    Ok((stored.into(), self::lines(conn, invoice.id)?))
}

/// Writes the fields that differ from `before`, and no other, with the payment status the
/// amounts give. Returns the invoice as stored. Change the amounts only under `lock`.
pub fn save(
    conn: &mut PgConnection,
    before: &TaxInvoice,
    invoice: &TaxInvoice,
    now: Timestamp,
) -> QueryResult<TaxInvoice> {
    macro_rules! changed {
        ($field:ident) => {
            (before.$field != invoice.$field)
                .then(|| tax_invoices::$field.eq(invoice.$field.clone()))
        };
    }
    let status = invoice.settlement();
    if before == invoice && before.payment_status == status {
        return Ok(invoice.clone());
    }
    diesel::update(tax_invoices::table.find(invoice.id))
        .set((
            changed!(amount_paid),
            changed!(amount_credited),
            (before.payment_status != status).then(|| tax_invoices::payment_status.eq(status)),
            changed!(note_internal),
            changed!(sales_staff_id),
            changed!(archived_at),
            changed!(archived_by_id),
            tax_invoices::updated_at.eq(now),
        ))
        .returning(InvoiceRow::as_returning())
        .get_result(conn)
        .map(TaxInvoice::from)
}

/// Records the unit cost a sale booked for a line.
pub fn set_line_cost(
    conn: &mut PgConnection,
    line_id: Uuid,
    unit_cost_zar: Decimal,
) -> QueryResult<()> {
    diesel::update(invoice_lines::table.find(line_id))
        .set(invoice_lines::unit_cost_zar.eq(unit_cost_zar))
        .execute(conn)
        .map(|_| ())
}

/// Records what a kit's sale took from stock.
pub fn set_line_kit(
    conn: &mut PgConnection,
    line_id: Uuid,
    taken: &KitFulfillment,
) -> QueryResult<()> {
    let taken = serde_json::to_value(taken)
        .map_err(|cause| diesel::result::Error::SerializationError(cause.into()))?;
    diesel::update(invoice_lines::table.find(line_id))
        .set(invoice_lines::kit_fulfillment.eq(taken))
        .execute(conn)
        .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::tax_invoices::tests::invoice;

    /// The total keeps four decimals; what is left below a cent is not owing.
    #[test]
    fn test_balance_is_in_cents_in_python_and_sql() {
        assert_eq!(invoice("38.3249", "0", "38.32").balance(), Decimal::ZERO);
        let query = tax_invoices::table
            .filter(invoice_balance().gt(Decimal::ZERO))
            .select(tax_invoices::id);
        let sql = diesel::debug_query::<diesel::pg::Pg, _>(&query).to_string();
        assert!(sql.contains("round("), "{sql}");
    }
}
