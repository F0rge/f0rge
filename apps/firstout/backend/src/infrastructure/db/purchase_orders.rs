//! Purchase-order headers, supplier documents and lines.

use std::collections::{HashMap, HashSet};

use bigdecimal::BigDecimal;
use diesel::{
    pg::Pg,
    prelude::*,
    sql_types::{Array, Nullable, Numeric, Uuid as SqlUuid},
};
use rust_decimal::Decimal;
use serde_json::Value;
use uuid::Uuid;

use super::{
    rows::row,
    schema::{
        landing_bills as b, po_lines as l, purchase_orders as p, skus as s, suppliers as supp,
    },
};
use crate::domain::{
    page::{Page, PageParams},
    purchase_orders::{
        LandingBillResponse, LandingUpload, LineWrite, NewPurchaseOrder, OrderLine, OrderSku,
        PoLine, PurchaseOrder, PurchaseOrderListItem, PurchaseOrderStatus, ReceivedDates,
        ReceivedSkuLine, ReceivedSupplierOrder, nonblank,
    },
    time::{Timestamp, UtcTimestamp},
};

row! {
    struct PurchaseOrderRow in p for PurchaseOrder {
        id: Uuid,
        po_number: String,
        supplier_id: Uuid,
        proforma_id: Option<Uuid>,
        supplier_ref: Option<String>,
        notes: Option<String>,
        status: PurchaseOrderStatus,
        fx_to_zar: Option<Decimal>,
        received_location_id: Option<Uuid>,
        ordered_at: Option<UtcTimestamp>,
        on_water_at: Option<UtcTimestamp>,
        landed_at: Option<UtcTimestamp>,
        received_at: Option<UtcTimestamp>,
        created_at: Timestamp,
        updated_at: Timestamp,
        is_archive: bool,
        cin7_source_payload: Option<Value>,
    }
}

row! {
    struct LineRow in l for PoLine {
        id: Uuid,
        po_id: Uuid,
        sku_id: Option<Uuid>,
        supplier_code: Option<String>,
        description: Option<String>,
        notes: Option<String>,
        qty: Decimal,
        factory_unit_amount: Option<Decimal>,
        unit_cost_zar: Option<Decimal>,
    }
}

row! {
    struct OrderSkuRow in s for OrderSku {
        #[diesel(column_name = id)]
        sku_id: Uuid,
        our_ref: String,
        our_barcode: String,
        name: String,
        fabric: String,
        carton_count: i32,
    }
}

pub fn get(conn: &mut PgConnection, id: Uuid, lock: bool) -> QueryResult<Option<PurchaseOrder>> {
    let query = p::table.find(id).select(PurchaseOrderRow::as_select());
    let row = if lock {
        query.for_update().first(conn).optional()?
    } else {
        query.first(conn).optional()?
    };
    Ok(row.map(PurchaseOrder::from))
}

pub fn lines(conn: &mut PgConnection, id: Uuid) -> QueryResult<Vec<OrderLine>> {
    let rows = l::table
        .left_join(s::table.on(s::id.nullable().eq(l::sku_id)))
        .filter(l::po_id.eq(id))
        .order((l::created_at, l::id))
        .select((LineRow::as_select(), Option::<OrderSkuRow>::as_select()))
        .load::<(LineRow, Option<OrderSkuRow>)>(conn)?;
    Ok(rows
        .into_iter()
        .map(|(row, sku)| OrderLine {
            row: row.into(),
            sku: sku.map(OrderSku::from),
        })
        .collect())
}

pub fn landing_bills(conn: &mut PgConnection, id: Uuid) -> QueryResult<Vec<LandingBillResponse>> {
    let mut rows = b::table
        .filter(b::po_id.eq(id))
        .select((
            b::kind,
            b::invoice_number,
            b::amount,
            b::currency,
            b::created_at,
        ))
        .load::<(String, String, Decimal, String, Timestamp)>(conn)?;
    // Landing writes these three kinds in order, even when their timestamps tie.
    rows.sort_by_key(|(kind, _, _, _, stamp)| {
        let position = match kind.as_str() {
            "factory" => 0,
            "freight" => 1,
            _ => 2,
        };
        (*stamp, position)
    });
    Ok(rows
        .into_iter()
        .map(
            |(kind, invoice_number, amount, currency, _)| LandingBillResponse {
                kind,
                invoice_number,
                amount,
                currency,
                bill_id: None,
            },
        )
        .collect())
}

pub fn list(
    conn: &mut PgConnection,
    params: &PageParams,
    status: Option<PurchaseOrderStatus>,
    needs_skus: bool,
) -> QueryResult<Page<PurchaseOrderListItem>> {
    let query = || {
        let mut query = p::table
            .inner_join(supp::table.on(p::supplier_id.eq(supp::id)))
            .into_boxed::<Pg>();
        if let Some(q) = &params.q {
            let pattern = format!("%{q}%");
            query = query.filter(
                p::po_number
                    .ilike(pattern.clone())
                    .or(supp::name.ilike(pattern)),
            );
        }
        if let Some(status) = status {
            query = query.filter(p::status.eq(status));
        }
        if needs_skus {
            query =
                query.filter(p::id.eq_any(l::table.filter(l::sku_id.is_null()).select(l::po_id)));
        }
        query
    };
    let total = query().count().get_result(conn)?;
    let rows = query()
        .order((p::created_at.desc(), p::po_number.desc()))
        .limit(params.limit)
        .offset(params.offset)
        .select((PurchaseOrderRow::as_select(), supp::name))
        .load(conn)?;
    Ok(Page {
        items: list_items(conn, rows)?,
        total,
    })
}

pub fn by_ids(conn: &mut PgConnection, ids: &[Uuid]) -> QueryResult<Vec<PurchaseOrderListItem>> {
    let rows = p::table
        .inner_join(supp::table.on(p::supplier_id.eq(supp::id)))
        .filter(p::id.eq_any(ids))
        .select((PurchaseOrderRow::as_select(), supp::name))
        .load(conn)?;
    list_items(conn, rows)
}

fn list_items(
    conn: &mut PgConnection,
    rows: Vec<(PurchaseOrderRow, String)>,
) -> QueryResult<Vec<PurchaseOrderListItem>> {
    let ids: Vec<_> = rows.iter().map(|(row, _)| row.id).collect();
    let mut counts = HashMap::<_, (usize, usize)>::new();
    for (po_id, sku_id) in l::table
        .filter(l::po_id.eq_any(ids))
        .select((l::po_id, l::sku_id))
        .load::<(Uuid, Option<Uuid>)>(conn)?
    {
        let (count, missing) = counts.entry(po_id).or_default();
        *count += 1;
        *missing += usize::from(sku_id.is_none());
    }
    Ok(rows
        .into_iter()
        .map(|(row, supplier)| {
            let (count, missing) = counts.get(&row.id).copied().unwrap_or_default();
            PurchaseOrder::from(row).into_item(supplier, count, missing)
        })
        .collect())
}

pub fn insert(
    conn: &mut PgConnection,
    id: Uuid,
    number: &str,
    data: &NewPurchaseOrder,
    status: PurchaseOrderStatus,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::insert_into(p::table)
        .values((
            p::id.eq(id),
            p::po_number.eq(number),
            p::supplier_id.eq(data.supplier_id),
            p::proforma_id.eq(data.proforma_id),
            p::supplier_ref.eq(nonblank(data.supplier_ref.as_deref())),
            p::notes.eq(nonblank(data.notes.as_deref())),
            p::status.eq(status),
            p::created_at.eq(now),
            p::updated_at.eq(now),
            p::ordered_at.eq(now.and_utc()),
        ))
        .execute(conn)?;
    Ok(())
}

pub fn insert_lines(
    conn: &mut PgConnection,
    order: Uuid,
    writes: &[LineWrite],
    now: Timestamp,
) -> QueryResult<Vec<Uuid>> {
    let ids: Vec<_> = writes.iter().map(|_| Uuid::new_v4()).collect();
    let rows: Vec<_> = writes
        .iter()
        .zip(&ids)
        .enumerate()
        .map(|(index, (line, id))| {
            // Preserve write order even when the request uses a frozen clock.
            let stamp = Timestamp::from(*now + chrono::TimeDelta::microseconds(index as i64));
            (
                l::id.eq(*id),
                l::po_id.eq(order),
                l::sku_id.eq(line.sku_id),
                l::supplier_code.eq(&line.supplier_code),
                l::description.eq(nonblank(line.description.as_deref())),
                l::notes.eq(nonblank(line.notes.as_deref())),
                l::qty.eq(Decimal::from(line.qty)),
                l::factory_unit_amount.eq(line.factory_unit_amount),
                l::created_at.eq(stamp),
                l::updated_at.eq(stamp),
            )
        })
        .collect();
    diesel::insert_into(l::table).values(rows).execute(conn)?;
    Ok(ids)
}

pub fn edit_header(
    conn: &mut PgConnection,
    order: &PurchaseOrder,
    supplier_ref: Option<Option<String>>,
    notes: Option<Option<String>>,
    now: Timestamp,
) -> QueryResult<()> {
    let supplier_ref = supplier_ref.filter(|value| *value != order.supplier_ref);
    let notes = notes.filter(|value| *value != order.notes);
    if supplier_ref.is_some() || notes.is_some() {
        diesel::update(p::table.find(order.id))
            .set((
                supplier_ref.map(|value| p::supplier_ref.eq(value)),
                notes.map(|value| p::notes.eq(value)),
                p::updated_at.eq(now),
            ))
            .execute(conn)?;
    }
    Ok(())
}

pub fn delete_lines(conn: &mut PgConnection, order: Uuid, keep: &HashSet<Uuid>) -> QueryResult<()> {
    let keep: Vec<_> = keep.iter().copied().collect();
    diesel::delete(
        l::table
            .filter(l::po_id.eq(order))
            .filter(l::id.ne_all(keep)),
    )
    .execute(conn)?;
    Ok(())
}

pub fn edit_line(
    conn: &mut PgConnection,
    before: &PoLine,
    data: &LineWrite,
    now: Timestamp,
) -> QueryResult<PoLine> {
    let qty = Decimal::from(data.qty);
    let description = nonblank(data.description.as_deref());
    let notes = nonblank(data.notes.as_deref());
    if before.sku_id == data.sku_id
        && before.supplier_code == data.supplier_code
        && before.qty == qty
        && before.description == description
        && before.notes == notes
        && before.factory_unit_amount == Some(data.factory_unit_amount)
    {
        return Ok(before.clone());
    }
    diesel::update(l::table.find(before.id))
        .set((
            (before.sku_id != data.sku_id).then(|| l::sku_id.eq(data.sku_id)),
            (before.supplier_code != data.supplier_code)
                .then(|| l::supplier_code.eq(&data.supplier_code)),
            (before.description != description).then(|| l::description.eq(description)),
            (before.notes != notes).then(|| l::notes.eq(notes)),
            (before.qty != qty).then(|| l::qty.eq(qty)),
            (before.factory_unit_amount != Some(data.factory_unit_amount))
                .then(|| l::factory_unit_amount.eq(data.factory_unit_amount)),
            l::updated_at.eq(now),
        ))
        .returning(LineRow::as_returning())
        .get_result::<LineRow>(conn)
        .map(PoLine::from)
}

pub fn assign_sku(
    conn: &mut PgConnection,
    line: Uuid,
    sku: Uuid,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::update(l::table.find(line))
        .set((l::sku_id.eq(sku), l::updated_at.eq(now)))
        .execute(conn)?;
    Ok(())
}

pub fn set_status(
    conn: &mut PgConnection,
    order: &PurchaseOrder,
    status: PurchaseOrderStatus,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::update(p::table.find(order.id))
        .set((
            p::status.eq(status),
            p::updated_at.eq(now),
            (status == PurchaseOrderStatus::OnWater && order.on_water_at.is_none())
                .then(|| p::on_water_at.eq(now.and_utc())),
        ))
        .execute(conn)?;
    Ok(())
}

pub fn land(
    conn: &mut PgConnection,
    order: &PurchaseOrder,
    fx: &BigDecimal,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::update(p::table.find(order.id))
        .set((
            p::status.eq(PurchaseOrderStatus::Landed),
            p::fx_to_zar.eq(fx),
            p::updated_at.eq(now),
            order
                .landed_at
                .is_none()
                .then(|| p::landed_at.eq(now.and_utc())),
        ))
        .execute(conn)?;
    Ok(())
}

pub fn receive(
    conn: &mut PgConnection,
    order: &PurchaseOrder,
    location_id: Uuid,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::update(p::table.find(order.id))
        .set((
            p::status.eq(PurchaseOrderStatus::Received),
            p::received_location_id.eq(location_id),
            p::updated_at.eq(now),
            order
                .received_at
                .is_none()
                .then(|| p::received_at.eq(now.and_utc())),
        ))
        .execute(conn)?;
    Ok(())
}

pub fn cost_line(
    conn: &mut PgConnection,
    line: Uuid,
    cost: Decimal,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::update(l::table.find(line))
        .set((l::unit_cost_zar.eq(cost), l::updated_at.eq(now)))
        .execute(conn)?;
    Ok(())
}

pub fn insert_bill(
    conn: &mut PgConnection,
    order: Uuid,
    bill: &LandingUpload,
    currency: &str,
    key: &str,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::insert_into(b::table)
        .values((
            b::id.eq(Uuid::new_v4()),
            b::po_id.eq(order),
            b::kind.eq(bill.kind),
            b::invoice_number.eq(&bill.invoice_number),
            b::amount.eq(&bill.amount),
            b::currency.eq(currency),
            b::pdf_storage_key.eq(key),
            b::created_at.eq(now),
            b::updated_at.eq(now),
        ))
        .execute(conn)?;
    Ok(())
}

pub fn save_intake_snapshot(
    conn: &mut PgConnection,
    order: Uuid,
    snapshot: &Value,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::update(p::table.find(order))
        .set((p::intake_snapshot.eq(snapshot), p::updated_at.eq(now)))
        .execute(conn)?;
    Ok(())
}

pub fn latest_fx(conn: &mut PgConnection, supplier: Uuid) -> QueryResult<Option<Decimal>> {
    Ok(p::table
        .filter(p::supplier_id.eq(supplier))
        .filter(p::fx_to_zar.gt(Decimal::ZERO))
        .order((p::landed_at.desc().nulls_last(), p::updated_at.desc()))
        .select(p::fx_to_zar)
        .first::<Option<Decimal>>(conn)
        .optional()?
        .flatten())
}

/// The latest proven factory amount for each SKU and supplier, excluding old fallback prices.
pub fn latest_factory_amounts(
    conn: &mut PgConnection,
    pairs: &[(Uuid, Uuid)],
) -> QueryResult<HashMap<(Uuid, Uuid), Decimal>> {
    #[derive(QueryableByName)]
    struct FactoryAmount {
        #[diesel(sql_type = SqlUuid)]
        sku_id: Uuid,
        #[diesel(sql_type = SqlUuid)]
        supplier_id: Uuid,
        #[diesel(sql_type = Numeric)]
        factory_unit_amount: Decimal,
        #[diesel(sql_type = Nullable<SqlUuid>)]
        proforma_id: Option<Uuid>,
    }
    if pairs.is_empty() {
        return Ok(HashMap::new());
    }
    let (skus, suppliers): (Vec<_>, Vec<_>) = pairs.iter().copied().unzip();
    let rows = diesel::sql_query("SELECT DISTINCT ON (l.sku_id, p.supplier_id) l.sku_id, p.supplier_id, l.factory_unit_amount, p.proforma_id
         FROM po_lines l JOIN purchase_orders p ON p.id = l.po_id
         JOIN unnest($1::uuid[], $2::uuid[]) AS wanted(sku_id, supplier_id)
           ON wanted.sku_id = l.sku_id AND wanted.supplier_id = p.supplier_id
         WHERE l.factory_unit_amount > 0 AND NOT p.is_archive AND p.status NOT IN ('pending_approval', 'rejected')
         ORDER BY l.sku_id, p.supplier_id, p.created_at DESC, l.id")
        .bind::<Array<SqlUuid>, _>(skus).bind::<Array<SqlUuid>, _>(suppliers).load::<FactoryAmount>(conn)?;
    Ok(rows
        .into_iter()
        .filter(|row| row.factory_unit_amount != Decimal::ONE || row.proforma_id.is_some())
        .map(|row| ((row.sku_id, row.supplier_id), row.factory_unit_amount))
        .collect())
}

/// The complete supplier samples for lead-time reporting, oldest receipt first.
pub fn list_received_dated(conn: &mut PgConnection) -> QueryResult<Vec<ReceivedSupplierOrder>> {
    p::table
        .inner_join(supp::table.on(p::supplier_id.eq(supp::id)))
        .filter(p::status.eq(PurchaseOrderStatus::Received))
        .filter(
            p::ordered_at
                .is_not_null()
                .and(p::received_at.is_not_null()),
        )
        .order((p::received_at, p::po_number))
        .select((
            p::supplier_id,
            supp::name,
            p::ordered_at.assume_not_null(),
            p::on_water_at,
            p::received_at.assume_not_null(),
        ))
        .load(conn)
        .map(|rows| {
            rows.into_iter()
                .map(
                    |(supplier_id, supplier_name, ordered_at, on_water_at, received_at)| {
                        ReceivedSupplierOrder {
                            supplier_id,
                            supplier_name,
                            dates: ReceivedDates {
                                ordered_at,
                                on_water_at,
                                received_at,
                            },
                        }
                    },
                )
                .collect()
        })
}

/// The complete SKU samples for lead-time reporting. Unresolved order lines are excluded.
pub fn list_received_sku_lines(
    conn: &mut PgConnection,
    sku_id: Option<Uuid>,
) -> QueryResult<Vec<ReceivedSkuLine>> {
    let mut query = l::table
        .inner_join(p::table.on(p::id.eq(l::po_id)))
        .inner_join(s::table.on(s::id.nullable().eq(l::sku_id)))
        .filter(p::status.eq(PurchaseOrderStatus::Received))
        .filter(
            p::ordered_at
                .is_not_null()
                .and(p::received_at.is_not_null()),
        )
        .into_boxed();
    if let Some(id) = sku_id {
        query = query.filter(s::id.eq(id));
    }
    query
        .order((p::received_at, p::po_number))
        .select((
            s::id,
            s::our_ref,
            s::name,
            s::lead_time_days,
            p::ordered_at.assume_not_null(),
            p::on_water_at,
            p::received_at.assume_not_null(),
        ))
        .load(conn)
        .map(|rows| {
            rows.into_iter()
                .map(
                    |(
                        sku_id,
                        our_ref,
                        name,
                        lead_time_days,
                        ordered_at,
                        on_water_at,
                        received_at,
                    )| ReceivedSkuLine {
                        sku_id,
                        our_ref,
                        name,
                        lead_time_days,
                        dates: ReceivedDates {
                            ordered_at,
                            on_water_at,
                            received_at,
                        },
                    },
                )
                .collect()
        })
}
