//! `bills`, `bill_lines` and `bill_attachments`. The only writer of them: `insert` and `save`
//! set `payment_status` from the amounts.

use std::collections::HashMap;

use chrono::NaiveDate;
use diesel::{
    dsl::{exists, not},
    prelude::*,
};
use rust_decimal::Decimal;
use uuid::Uuid;

use super::{
    functions::lower,
    rows::row,
    schema::{bill_attachments, bill_lines, bills, landing_bills, purchase_orders, suppliers},
};
use crate::domain::{
    bills::{Bill, BillApproval, BillAttachment, BillLine, LinkedOrder},
    page::{Page, PageParams},
    payments::{PaidBill, PaidDocumentKind, PaymentOpenDocument},
    quantity::Quantity,
    settlement::SettlementStatus,
    time::{Timestamp, UtcTimestamp},
};

row! {
    struct BillRow in bills for Bill {
        id: Uuid,
        bill_number: String,
        is_archive: bool,
        supplier_id: Uuid,
        supplier_ref: String,
        issue_date: NaiveDate,
        due_date: Option<NaiveDate>,
        currency: String,
        fx_to_zar: Decimal,
        fx_rate_known: bool,
        amount_foreign: Decimal,
        amount_zar: Decimal,
        amount_paid_zar: Decimal,
        amount_paid_foreign: Decimal,
        payment_status: SettlementStatus,
        pdf_storage_key: Option<String>,
        approval_status: BillApproval,
        archived_at: Option<UtcTimestamp>,
        archived_by_id: Option<Uuid>,
        voided_at: Option<UtcTimestamp>,
        voided_by_id: Option<Uuid>,
        notes: Option<String>,
        purchase_order_id: Option<Uuid>,
        created_at: Timestamp,
        updated_at: Timestamp,
    }
}

row! {
    struct LineRow in bill_lines for BillLine {
        id: Uuid,
        description: String,
        qty: Quantity,
        unit_amount: Decimal,
        amount_foreign: Decimal,
        account_code: String,
        vat_rate: Option<Decimal>,
        amount_vat: Decimal,
        sort_order: i32,
    }
}

row! {
    struct AttachmentRow in bill_attachments for BillAttachment {
        id: Uuid,
        storage_key: String,
        filename: String,
        content_type: String,
        uploaded_at: UtcTimestamp,
        uploaded_by_id: Option<Uuid>,
    }
}

/// With the supplier's name.
type NamedBill = (Bill, String);

fn named((row, supplier_name): (BillRow, String)) -> NamedBill {
    (row.into(), supplier_name)
}

pub fn by_id(conn: &mut PgConnection, id: Uuid) -> QueryResult<Option<Bill>> {
    let found = bills::table
        .find(id)
        .select(BillRow::as_select())
        .first(conn)
        .optional()?;
    Ok(found.map(Bill::from))
}

/// The bill as it is now, with its row locked. Payments and edits both take this lock.
pub fn lock(conn: &mut PgConnection, id: Uuid) -> QueryResult<Option<Bill>> {
    let found = bills::table
        .find(id)
        .select(BillRow::as_select())
        .for_update()
        .first(conn)
        .optional()?;
    Ok(found.map(Bill::from))
}

/// In the order of the document.
pub fn lines(conn: &mut PgConnection, bill_id: Uuid) -> QueryResult<Vec<BillLine>> {
    let rows = bill_lines::table
        .filter(bill_lines::bill_id.eq(bill_id))
        .order(bill_lines::sort_order)
        .select(LineRow::as_select())
        .load(conn)?;
    Ok(rows.into_iter().map(BillLine::from).collect())
}

/// Each bill's files, oldest first. Bills without one are absent.
pub fn attachments(
    conn: &mut PgConnection,
    bill_ids: &[Uuid],
) -> QueryResult<HashMap<Uuid, Vec<BillAttachment>>> {
    let mut by_bill: HashMap<Uuid, Vec<BillAttachment>> = HashMap::new();
    if bill_ids.is_empty() {
        return Ok(by_bill);
    }
    let rows: Vec<(Uuid, AttachmentRow)> = bill_attachments::table
        .filter(bill_attachments::bill_id.eq_any(bill_ids))
        .order(bill_attachments::uploaded_at)
        .select((bill_attachments::bill_id, AttachmentRow::as_select()))
        .load(conn)?;
    for (bill_id, row) in rows {
        by_bill.entry(bill_id).or_default().push(row.into());
    }
    Ok(by_bill)
}

/// In no order.
pub fn list_by_ids(conn: &mut PgConnection, ids: &[Uuid]) -> QueryResult<Vec<NamedBill>> {
    let rows: Vec<(BillRow, String)> = bills::table
        .inner_join(suppliers::table.on(suppliers::id.eq(bills::supplier_id)))
        .filter(bills::id.eq_any(ids))
        .select((BillRow::as_select(), suppliers::name))
        .load(conn)?;
    Ok(rows.into_iter().map(named).collect())
}

/// Neither imported nor archived, for adding up.
pub fn list_active(conn: &mut PgConnection) -> QueryResult<Vec<Bill>> {
    let rows = bills::table
        .filter(bills::is_archive.eq(false))
        .filter(bills::archived_at.is_null())
        .select(BillRow::as_select())
        .load(conn)?;
    Ok(rows.into_iter().map(Bill::from).collect())
}

/// Latest first, without imports. The search text may hold `%` and `_` wildcards.
pub fn list_page(conn: &mut PgConnection, params: &PageParams) -> QueryResult<Page<NamedBill>> {
    let filtered = || {
        let mut query = bills::table
            .inner_join(suppliers::table.on(suppliers::id.eq(bills::supplier_id)))
            .filter(bills::is_archive.eq(false))
            .into_boxed();
        if let Some(q) = &params.q {
            let pattern = format!("%{q}%");
            query = query.filter(
                bills::bill_number
                    .ilike(pattern.clone())
                    .or(bills::supplier_ref.ilike(pattern.clone()))
                    .or(suppliers::name.ilike(pattern)),
            );
        }
        query
    };
    let total = filtered().count().get_result(conn)?;
    let rows: Vec<(BillRow, String)> = filtered()
        .order((bills::issue_date.desc(), bills::bill_number.desc()))
        .limit(params.limit)
        .offset(params.offset)
        .select((BillRow::as_select(), suppliers::name))
        .load(conn)?;
    Ok(Page {
        items: rows.into_iter().map(named).collect(),
        total,
    })
}

/// An archived bill that never reached the books gives its supplier reference back.
#[diesel::dsl::auto_type]
fn frees_supplier_ref() -> _ {
    let approved: BillApproval = BillApproval::Approved;
    bills::archived_at
        .is_not_null()
        .and(bills::approval_status.ne(approved))
}

/// Whether another bill of the supplier holds this number, whatever its capitals: the same
/// condition as the index `uq_bills_supplier_ref_ci`. `except` is the bill being edited.
pub fn supplier_ref_is_taken(
    conn: &mut PgConnection,
    supplier_id: Uuid,
    reference: &str,
    except: Option<Uuid>,
) -> QueryResult<bool> {
    let same = bills::table
        .filter(bills::is_archive.eq(false))
        .filter(not(frees_supplier_ref()))
        .filter(bills::supplier_id.eq(supplier_id))
        .filter(lower(bills::supplier_ref).eq(reference.to_lowercase()))
        // No bill has the nil ID.
        .filter(bills::id.ne(except.unwrap_or_default()));
    diesel::select(exists(same)).get_result(conn)
}

/// The bills that stand for a purchase order: not void, and no archived draft.
pub fn list_for_order(conn: &mut PgConnection, order_id: Uuid) -> QueryResult<Vec<NamedBill>> {
    let rows: Vec<(BillRow, String)> = bills::table
        .inner_join(suppliers::table.on(suppliers::id.eq(bills::supplier_id)))
        .filter(bills::purchase_order_id.eq(order_id))
        .filter(bills::voided_at.is_null())
        .filter(not(frees_supplier_ref()))
        .order(bills::bill_number)
        .select((BillRow::as_select(), suppliers::name))
        .load(conn)?;
    Ok(rows.into_iter().map(named).collect())
}

pub fn linked_order(conn: &mut PgConnection, order_id: Uuid) -> QueryResult<Option<LinkedOrder>> {
    let found: Option<(String, Uuid)> = purchase_orders::table
        .find(order_id)
        .select((purchase_orders::po_number, purchase_orders::supplier_id))
        .first(conn)
        .optional()?;
    let Some((po_number, supplier_id)) = found else {
        return Ok(None);
    };
    let landing_references = landing_bills::table
        .filter(landing_bills::po_id.eq(order_id))
        .select(landing_bills::invoice_number)
        .load(conn)?;
    Ok(Some(LinkedOrder {
        po_number,
        supplier_id,
        landing_references,
    }))
}

/// Bills a payment can settle: approved, active and owing. In no order.
pub fn open_documents(conn: &mut PgConnection) -> QueryResult<Vec<PaymentOpenDocument>> {
    let rows: Vec<(BillRow, String)> = bills::table
        .inner_join(suppliers::table.on(suppliers::id.eq(bills::supplier_id)))
        .filter(bills::is_archive.eq(false))
        .filter(bills::approval_status.eq(BillApproval::Approved))
        .filter(bills::archived_at.is_null())
        .filter(bills::amount_zar.gt(bills::amount_paid_zar))
        .select((BillRow::as_select(), suppliers::name))
        .load(conn)?;
    let document = |row| {
        let (bill, contact_name) = named(row);
        PaymentOpenDocument {
            kind: PaidDocumentKind::Bill,
            document_id: bill.id,
            contact_name,
            party_id: Some(bill.supplier_id),
            issue_date: bill.issue_date,
            fx_to_zar: bill.fx_to_zar,
            outstanding_foreign: bill.amount_foreign - bill.amount_paid_foreign,
            outstanding_zar: bill.amount_zar - bill.amount_paid_zar,
            currency: bill.currency,
            number: bill.bill_number,
        }
    };
    Ok(rows.into_iter().map(document).collect())
}

/// Numbers and suppliers for payments that name these bills.
pub fn paid(conn: &mut PgConnection, ids: &[Uuid]) -> QueryResult<Vec<PaidBill>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let bill = |(bill, supplier_name): NamedBill| PaidBill {
        id: bill.id,
        number: bill.display_number().to_owned(),
        supplier_name,
    };
    Ok(list_by_ids(conn, ids)?.into_iter().map(bill).collect())
}

/// Adds a bill and its lines.
pub fn insert(conn: &mut PgConnection, bill: &Bill, lines: &[BillLine]) -> QueryResult<()> {
    diesel::insert_into(bills::table)
        .values((
            (
                bills::id.eq(bill.id),
                bills::bill_number.eq(&bill.bill_number),
                bills::is_archive.eq(bill.is_archive),
                bills::supplier_id.eq(bill.supplier_id),
                bills::supplier_ref.eq(&bill.supplier_ref),
                bills::issue_date.eq(bill.issue_date),
                bills::due_date.eq(bill.due_date),
                bills::currency.eq(&bill.currency),
                bills::fx_to_zar.eq(bill.fx_to_zar),
                bills::fx_rate_known.eq(bill.fx_rate_known),
                bills::amount_foreign.eq(bill.amount_foreign),
                bills::amount_zar.eq(bill.amount_zar),
            ),
            (
                bills::amount_paid_zar.eq(bill.amount_paid_zar),
                bills::amount_paid_foreign.eq(bill.amount_paid_foreign),
                bills::payment_status.eq(bill.settlement()),
                bills::approval_status.eq(bill.approval_status),
                bills::notes.eq(&bill.notes),
                bills::purchase_order_id.eq(bill.purchase_order_id),
                bills::created_at.eq(bill.created_at),
                bills::updated_at.eq(bill.updated_at),
            ),
        ))
        .execute(conn)?;
    insert_lines(conn, bill.id, lines)
}

fn insert_lines(conn: &mut PgConnection, bill_id: Uuid, lines: &[BillLine]) -> QueryResult<()> {
    let rows: Vec<_> = lines
        .iter()
        .map(|line| {
            (
                bill_lines::id.eq(line.id),
                bill_lines::bill_id.eq(bill_id),
                bill_lines::description.eq(&line.description),
                bill_lines::qty.eq(line.qty),
                bill_lines::unit_amount.eq(line.unit_amount),
                bill_lines::amount_foreign.eq(line.amount_foreign),
                bill_lines::account_code.eq(&line.account_code),
                bill_lines::vat_rate.eq(line.vat_rate),
                bill_lines::amount_vat.eq(line.amount_vat),
                bill_lines::sort_order.eq(line.sort_order),
            )
        })
        .collect();
    diesel::insert_into(bill_lines::table)
        .values(rows)
        .execute(conn)
        .map(|_| ())
}

/// Gives a draft other lines; each gets a new ID.
pub fn replace_lines(
    conn: &mut PgConnection,
    bill_id: Uuid,
    lines: &[BillLine],
) -> QueryResult<()> {
    diesel::delete(bill_lines::table.filter(bill_lines::bill_id.eq(bill_id))).execute(conn)?;
    insert_lines(conn, bill_id, lines)
}

/// Writes the fields that differ from `before`, and no other, with the payment status the
/// amounts give. Change the amounts only under `lock`.
pub fn save(
    conn: &mut PgConnection,
    before: &Bill,
    bill: &Bill,
    now: Timestamp,
) -> QueryResult<()> {
    macro_rules! changed {
        ($field:ident) => {
            (before.$field != bill.$field).then(|| bills::$field.eq(bill.$field.clone()))
        };
    }
    let status = bill.settlement();
    if before == bill && before.payment_status == status {
        return Ok(());
    }
    diesel::update(bills::table.find(bill.id))
        .set((
            (
                changed!(supplier_ref),
                changed!(issue_date),
                changed!(due_date),
                changed!(currency),
                changed!(fx_to_zar),
                changed!(amount_foreign),
                changed!(amount_zar),
                changed!(amount_paid_zar),
                changed!(amount_paid_foreign),
            ),
            (
                (before.payment_status != status).then(|| bills::payment_status.eq(status)),
                changed!(pdf_storage_key),
                changed!(approval_status),
                changed!(archived_at),
                changed!(archived_by_id),
                changed!(voided_at),
                changed!(voided_by_id),
                changed!(notes),
                changed!(purchase_order_id),
            ),
            bills::updated_at.eq(now),
        ))
        .execute(conn)
        .map(|_| ())
}

/// Deletes a bill; its lines and attachment rows go with it.
pub fn delete(conn: &mut PgConnection, id: Uuid) -> QueryResult<()> {
    diesel::delete(bills::table.find(id))
        .execute(conn)
        .map(|_| ())
}

pub fn insert_attachment(
    conn: &mut PgConnection,
    bill_id: Uuid,
    attachment: &BillAttachment,
) -> QueryResult<()> {
    diesel::insert_into(bill_attachments::table)
        .values((
            bill_attachments::id.eq(attachment.id),
            bill_attachments::bill_id.eq(bill_id),
            bill_attachments::storage_key.eq(&attachment.storage_key),
            bill_attachments::filename.eq(&attachment.filename),
            bill_attachments::content_type.eq(&attachment.content_type),
            bill_attachments::uploaded_at.eq(attachment.uploaded_at),
            bill_attachments::uploaded_by_id.eq(attachment.uploaded_by_id),
        ))
        .execute(conn)
        .map(|_| ())
}

pub fn delete_attachment(conn: &mut PgConnection, id: Uuid) -> QueryResult<()> {
    diesel::delete(bill_attachments::table.find(id))
        .execute(conn)
        .map(|_| ())
}
