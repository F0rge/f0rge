//! Business intelligence fixture pack: orders bring stock in, transfers move it, and real
//! checkout and layby use cases account for every sold unit.

use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
};

use chrono::{NaiveDate, TimeDelta};

use crate::{
    application::team_settings,
    domain::{
        playground::{
            BI_SUPPLIERS, BiSku, EUR_FX, Role, demo_cents, order_dates, sku_barcode, ticket_date,
        },
        vat::ex_to_inc,
    },
    infrastructure::db::location_stock,
};

use super::*;

const DINING_LINE: &str = "VEL-BI-V1 trade dining specification";

struct Stock {
    spec: BiSku,
    id: Uuid,
    warehouse: i32,
    showroom: i64,
    first_receive_ago: i64,
    floor_ago: Option<i64>,
}

impl Stock {
    fn new(spec: BiSku, id: Uuid) -> Self {
        Self {
            spec,
            id,
            warehouse: 0,
            showroom: 0,
            first_receive_ago: 0,
            floor_ago: None,
        }
    }
}

struct Customers {
    retail: Vec<Uuid>,
    trade: Vec<Uuid>,
}

pub(super) fn seed(tx: &mut Tx<'_>, actor: Uuid, photos: &Photos, pdf: &[u8]) -> Result<()> {
    let (warehouse, showroom) = locations(tx)?;
    let today = tx.today();
    let mut suppliers = BTreeMap::new();
    for spec in &BI_SUPPLIERS {
        suppliers.insert(spec.key, ensure_supplier(tx, spec.name, spec.currency)?);
    }
    let customers = ensure_customers(tx)?;
    let catalogue = playground::bi_skus()?;
    let mut stock = if sku_id(tx, BI_MARKER)?.is_none() {
        let mut stock = create_skus(tx, photos, actor, catalogue, &suppliers)?;
        receive_orders(tx, warehouse, &mut stock, &suppliers, pdf)?;
        seed_transfers(tx, warehouse, showroom, &mut stock)?;
        till_sales(tx, showroom, &customers, &mut stock, today)?;
        stock
    } else {
        let Some(existing) = reopen_stock(tx, showroom, catalogue)? else {
            // Python stops after ensuring parties when the marker exists but its catalogue
            // was only partially written.
            return Ok(());
        };
        existing
    };
    seed_invoices(tx, &customers, today)?;
    seed_laybys(tx, showroom, &customers, &mut stock, today)?;
    seed_bills(tx, &suppliers, today)?;
    let dead = stock
        .iter()
        .filter(|row| row.spec.role == Role::Dead)
        .map(|row| row.id)
        .collect::<Vec<_>>();
    let aged = (*tx.now() - TimeDelta::days(220)).into();
    db::age_stock(tx, warehouse, &dead, aged)?;
    Ok(())
}

fn ensure_customers(tx: &mut Tx<'_>) -> Result<Customers> {
    let mut customers = Customers {
        retail: Vec::new(),
        trade: Vec::new(),
    };
    for spec in playground::bi_customers()? {
        let classification = if spec.trade {
            PriceClassification::Wholesale
        } else {
            PriceClassification::Retail
        };
        let row = NewCustomer {
            email: Some(spec.email),
            phone: Some(spec.phone),
            vat_number: spec.vat_number,
            billing_address: Some(spec.billing_address),
            price_tier: spec.price_tier,
            price_classification: classification,
            ..NewCustomer::named(spec.name)
        };
        let id = ensure_customer(tx, row)?;
        if spec.trade {
            customers.trade.push(id);
        } else {
            customers.retail.push(id);
        }
    }
    Ok(customers)
}

fn create_skus(
    tx: &mut Tx<'_>,
    photos: &Photos,
    actor: Uuid,
    catalogue: Vec<BiSku>,
    suppliers: &BTreeMap<&str, Uuid>,
) -> Result<Vec<Stock>> {
    let categories = catalogue
        .iter()
        .map(|sku| sku.item.category.as_str())
        .collect::<BTreeSet<_>>();
    sku_classification::seed_categories(tx, &categories.into_iter().collect::<Vec<_>>())?;
    let mut stock = Vec::new();
    for (index, spec) in catalogue.into_iter().enumerate() {
        let item = &spec.item;
        let (wholesale, _) = spec.role.pricing(item.retail);
        let mut new = new_sku(
            &item.our_ref,
            &item.name,
            &item.design,
            &item.fabric,
            sku_barcode(index + 1),
        );
        new.catalogue.category = Some(Some(item.category.clone()));
        new.supplier_ref = Some(spec.supplier_ref.clone());
        let id = skus::create_and_reload(tx, &new, actor)?.id;
        skus::update_and_reload(
            tx,
            id,
            &SkuChange {
                prices: prices(item.retail, wholesale),
                catalogue: CatalogueChange {
                    reorder_min: spec.role.reorder_min().map(Some),
                    ..change_category(&item.category)
                },
                preferred_supplier_id: Some(Some(suppliers[spec.supplier.key])),
                lead_time_days: Some(Some(spec.supplier.lead_days(&item.category))),
                supplier_ref: Some(Some(spec.supplier_ref.clone())),
                ..Default::default()
            },
        )?;
        if let Some(photo) = photos.preferred_or_fallback(item.photo.as_deref())? {
            attach_photo(tx, id, &photo)?;
        }
        stock.push(Stock::new(spec, id));
    }
    Ok(stock)
}

fn reopen_stock(
    tx: &mut Tx<'_>,
    showroom: Uuid,
    catalogue: Vec<BiSku>,
) -> Result<Option<Vec<Stock>>> {
    use rust_decimal::prelude::ToPrimitive;
    let mut stock = Vec::new();
    for spec in catalogue {
        let Some(id) = sku_id(tx, &spec.item.our_ref)? else {
            return Ok(None);
        };
        let on_hand = location_stock::by_sku_and_location(tx, id, showroom)?
            .and_then(|row| row.on_hand.to_i64())
            .unwrap_or_default();
        stock.push(Stock {
            showroom: on_hand,
            ..Stock::new(spec, id)
        });
    }
    Ok(Some(stock))
}

struct Wave {
    supplier: &'static playground::Supplier,
    receive_ago: i64,
    items: Vec<(usize, i64)>,
}

fn purchase_waves<'a>(items: impl Iterator<Item = &'a BiSku>) -> Vec<Wave> {
    // The Python dict keeps first occurrence order, including within a supplier's waves.
    let mut waves: Vec<Wave> = Vec::new();
    for (index, row) in items.enumerate() {
        let supplier = row.supplier;
        for (qty, receive_ago) in row.role.purchase_waves() {
            if let Some(group) = waves
                .iter_mut()
                .find(|wave| wave.supplier.key == supplier.key && wave.receive_ago == receive_ago)
            {
                group.items.push((index, qty));
            } else {
                waves.push(Wave {
                    supplier,
                    receive_ago,
                    items: vec![(index, qty)],
                });
            }
        }
    }
    waves
}

// Keep the bill suffix and its contents tied to the same catalogue order as the seed.
pub(super) fn landing_fixtures() -> Result<Vec<db::BiLanding>> {
    let catalogue = playground::bi_skus()?;
    Ok(purchase_waves(catalogue.iter())
        .into_iter()
        .enumerate()
        .map(|(index, wave)| {
            let mut lines: Vec<_> = wave
                .items
                .into_iter()
                .map(|(row, qty)| (catalogue[row].item.our_ref.clone(), qty))
                .collect();
            lines.sort_unstable();
            db::BiLanding {
                suffix: format!("{:03}", index + 1),
                supplier: wave.supplier.name.to_lowercase(),
                lines,
            }
        })
        .collect())
}

fn receive_orders(
    tx: &mut Tx<'_>,
    warehouse: Uuid,
    stock: &mut [Stock],
    suppliers: &BTreeMap<&str, Uuid>,
    pdf: &[u8],
) -> Result<()> {
    let waves = purchase_waves(stock.iter().map(|row| &row.spec));
    for (index, wave) in waves.into_iter().enumerate() {
        let number = index + 1;
        let currency = wave.supplier.currency;
        let fx = if currency == "ZAR" {
            Decimal::ONE
        } else {
            EUR_FX
        };
        let (mut max_lead, mut total) = (0, Decimal::ZERO);
        let mut lines = Vec::new();
        for &(index, qty) in &wave.items {
            let row = &stock[index];
            max_lead = max_lead.max(wave.supplier.lead_days(&row.spec.item.category));
            let (_, cost) = row.spec.role.pricing(row.spec.item.retail);
            let unit = if currency == "ZAR" {
                cost
            } else {
                demo_cents(cost / fx).max(Decimal::ONE)
            };
            total += unit * Decimal::from(qty);
            lines.push(purchase_line(row.id, qty, unit));
        }
        let order = order(tx, suppliers[wave.supplier.key], None, lines)?;
        let freight = demo_cents(total * Decimal::new(8, 2)).max(800.into());
        let clearance = demo_cents(total * Decimal::new(3, 2)).max(300.into());
        land_order(
            tx,
            order,
            fx,
            pdf,
            (&format!("BI-FAC-{number:03}"), total, currency),
            (&format!("BI-FRT-{number:03}"), freight),
            (&format!("BI-CLR-{number:03}"), clearance),
        )?;
        purchase_orders::receive(tx, order, warehouse, None)?;
        for (index, qty) in wave.items {
            stock[index].warehouse += i32::try_from(qty)
                .map_err(|_| Error::internal("Invalid playground receive quantity"))?;
            stock[index].first_receive_ago = stock[index].first_receive_ago.max(wave.receive_ago);
        }
        let now = tx.ports().clock.now();
        db::stamp_order(
            tx,
            order,
            order_dates(now, wave.receive_ago, i64::from(max_lead)),
            now.into(),
        )?;
        tx.checkpoint()?;
    }
    Ok(())
}

fn seed_transfers(
    tx: &mut Tx<'_>,
    warehouse: Uuid,
    showroom: Uuid,
    stock: &mut [Stock],
) -> Result<()> {
    use TransferStatus::{Draft, InTransit, Received};

    let mut batches: BTreeMap<Reverse<i64>, Vec<(usize, i32)>> = BTreeMap::new();
    let mut leftover = Vec::new();
    let mut overstock = Vec::new();
    for (index, row) in stock.iter().enumerate() {
        let (po, transfer, _) = row.spec.role.quantities();
        if transfer > 0 {
            if row.warehouse < transfer {
                return Err(Error::internal(
                    "Playground transfer exceeds received stock",
                ));
            }
            batches
                .entry(Reverse(row.first_receive_ago))
                .or_default()
                .push((index, transfer));
        }
        if po > i64::from(transfer) {
            leftover.push(index);
        }
        if row.spec.role == Role::Overstock && transfer > 0 {
            overstock.push(index);
        }
    }

    for (Reverse(receive_ago), batch) in batches {
        let transfer_ago = if receive_ago - 12 < 4 {
            3
        } else {
            receive_ago - 12
        };
        let items: Vec<_> = batch.iter().map(|&(i, qty)| (stock[i].id, qty)).collect();
        let id = transfer(
            tx,
            warehouse,
            showroom,
            &items,
            Some(format!("{BI_MARKER} received K-to-B {receive_ago}d")),
            Received,
        )?;
        stamp_transfer(tx, id, transfer_ago)?;
        for (i, qty) in batch {
            let row = &mut stock[i];
            row.warehouse -= qty;
            row.showroom += i64::from(qty);
            row.floor_ago = Some(transfer_ago);
        }
    }

    let transit: Vec<_> = leftover
        .iter()
        .copied()
        .filter(|&i| stock[i].spec.role != Role::Dead && stock[i].warehouse >= 1)
        .take(5)
        .collect();
    for (chunk, notes, days) in [
        (&transit[..transit.len().min(3)], "in-transit K-to-B", 9),
        (&transit[transit.len().min(3)..], "in-transit K-to-B 2", 4),
    ] {
        if let Some(id) = one_each(tx, warehouse, showroom, stock, chunk, notes, InTransit)? {
            stamp_transfer(tx, id, days)?;
            for &i in chunk {
                stock[i].warehouse -= 1;
            }
        }
    }
    let drafted: Vec<_> = leftover
        .into_iter()
        .filter(|&i| stock[i].spec.role == Role::Normal && stock[i].warehouse >= 1)
        .take(3)
        .collect();
    one_each(
        tx,
        warehouse,
        showroom,
        stock,
        &drafted,
        "draft K-to-B",
        Draft,
    )?;

    let reverse: Vec<_> = overstock
        .iter()
        .copied()
        .filter(|&i| stock[i].showroom >= 1)
        .take(2)
        .collect();
    if let Some(id) = one_each(
        tx,
        showroom,
        warehouse,
        stock,
        &reverse,
        "received B-to-K",
        Received,
    )? {
        stamp_transfer(tx, id, 20)?;
        for i in reverse {
            stock[i].showroom -= 1;
            stock[i].warehouse += 1;
        }
    }
    let draft_reverse: Vec<_> = overstock
        .into_iter()
        .skip(2)
        .take(2)
        .filter(|&i| stock[i].showroom >= 1)
        .collect();
    one_each(
        tx,
        showroom,
        warehouse,
        stock,
        &draft_reverse,
        "draft B-to-K",
        Draft,
    )?;
    Ok(())
}

fn one_each(
    tx: &mut Tx<'_>,
    from: Uuid,
    to: Uuid,
    stock: &[Stock],
    items: &[usize],
    notes: &str,
    status: TransferStatus,
) -> Result<Option<Uuid>> {
    if items.is_empty() {
        return Ok(None);
    }
    let lines: Vec<_> = items.iter().map(|&i| (stock[i].id, 1)).collect();
    transfer(
        tx,
        from,
        to,
        &lines,
        Some(format!("{BI_MARKER} {notes}")),
        status,
    )
    .map(Some)
}

fn stamp_transfer(tx: &mut Tx<'_>, id: Uuid, days_ago: i64) -> Result<()> {
    let now = tx.now();
    db::stamp_transfer(tx, id, (*now - TimeDelta::days(days_ago)).into(), now)?;
    tx.checkpoint()
}

fn stamp_invoice(tx: &mut Tx<'_>, id: Uuid, payment: Option<Uuid>, day: NaiveDate) -> Result<()> {
    let now = tx.now();
    db::stamp_invoice(tx, id, payment, day, now)?;
    tx.checkpoint()
}

fn till_sales(
    tx: &mut Tx<'_>,
    showroom: Uuid,
    customers: &Customers,
    stock: &mut [Stock],
    today: NaiveDate,
) -> Result<()> {
    let mut units = Vec::new();
    for (i, row) in stock.iter().enumerate() {
        let (_, transfer_qty, sell) = row.spec.role.quantities();
        if !matches!(row.spec.role, Role::Fast | Role::Cheap) || sell <= 0 || transfer_qty <= 0 {
            continue;
        }
        if row.showroom < i64::from(sell) {
            return Err(Error::internal("Playground sale exceeds showroom stock"));
        }
        units.extend((0..sell).map(|_| i));
    }
    for (index, refs) in units.chunks(2).enumerate() {
        let customer = (index.is_multiple_of(3) && !customers.retail.is_empty())
            .then(|| customers.retail[index % customers.retail.len()]);
        let lines: Vec<_> = refs.iter().map(|&i| stock[i].id).collect();
        let tender = [TillTender::Cash, TillTender::Card][index % 2];
        let sale = till_sale(tx, showroom, customer, &lines, tender)?;
        let mut floor_ago = i64::MAX;
        for &i in refs {
            stock[i].showroom -= 1;
            floor_ago = floor_ago.min(
                stock[i]
                    .floor_ago
                    .ok_or_else(|| Error::internal("Playground sale has no showroom arrival"))?,
            );
        }
        stamp_invoice(
            tx,
            sale.invoice_id,
            sale.payment_id,
            ticket_date(today, floor_ago, index as i64),
        )?;
    }
    Ok(())
}

fn seed_invoices(tx: &mut Tx<'_>, customers: &Customers, today: NaiveDate) -> Result<()> {
    let existing = db::invoice_count(tx, BI_MARKER)?;
    for index in existing..24 {
        let retail = index < 8 && index % 2 == 0;
        let party = if retail {
            &customers.retail
        } else {
            &customers.trade
        };
        let customer = party[index as usize % party.len()];
        let (days, description, unit) = match index {
            0..8 => (
                10 + index * 12,
                "VEL-BI-V1 design consultation / freight",
                2500,
            ),
            8..16 => (18 + index * 8, DINING_LINE, 9800),
            _ => (
                45 + index * 6,
                "VEL-BI-V1 trade seating specification",
                18500,
            ),
        };
        let issue = today - TimeDelta::days(days);
        let row = invoice(tx, customer, issue, description, 1, unit.into())?;
        if index < 8 {
            record_payment(
                tx,
                NewPayment::for_invoice(row.id, row.total_inc_vat, issue + TimeDelta::days(5)),
            )?;
        } else if index < 16 {
            stamp_partial_balance(tx, row.id)?;
        }
    }
    for id in db::invoice_ids(tx, DINING_LINE)? {
        stamp_partial_balance(tx, id)?;
    }
    Ok(())
}

fn stamp_partial_balance(tx: &mut Tx<'_>, invoice_id: Uuid) -> Result<()> {
    if let Some((total, paid, issue_date)) = db::invoice_balance(tx, invoice_id)?
        && paid.is_zero()
    {
        let part = demo_cents(total * Decimal::new(40, 2));
        if part > Decimal::ZERO && part < total {
            record_payment(tx, NewPayment::for_invoice(invoice_id, part, issue_date))?;
        }
    }
    Ok(())
}

fn seed_laybys(
    tx: &mut Tx<'_>,
    showroom: Uuid,
    customers: &Customers,
    stock: &mut [Stock],
    today: NaiveDate,
) -> Result<()> {
    if db::has_layby_prefix(tx, BI_MARKER)? {
        return Ok(());
    }
    let actor = tx.user_id()?;
    let vat = team_settings::current_vat_rate(tx)?;
    let plans = [
        ("open", true, 20, 60),
        ("open", true, 25, 60),
        ("partial", true, 30, 30),
        ("partial", false, 35, 30),
        ("completed", true, 100, -10),
        ("completed", true, 100, -10),
    ];
    let candidates = stock.iter_mut().filter(|row| {
        row.spec.role == Role::Fast
            && row.showroom >= 1
            && matches!(
                row.spec.item.category.as_str(),
                "Seating" | "Dining" | "Bedroom"
            )
    });
    for (index, (row, (kind, held, percent, days))) in candidates.zip(plans).enumerate() {
        let total = ex_to_inc(row.spec.item.retail, vat);
        let mut deposit = demo_cents(total * Decimal::new(percent, 2));
        if deposit <= Decimal::ZERO {
            deposit = 500.into();
        }
        if kind == "completed" {
            deposit = total;
        } else if deposit >= total {
            deposit = demo_cents(total * Decimal::new(25, 2));
        }
        let opened = layby(
            tx,
            LaybyDraft {
                customer_id: customers.retail[index % customers.retail.len()],
                location_id: showroom,
                due_date: today + TimeDelta::days(days),
                hold_stock: held,
                deposit_amount: deposit,
                tender: [LaybyTender::Cash, LaybyTender::Card][index % 2],
                lines: vec![(row.id, 1)],
                notes: Some(format!("{BI_MARKER} layby {kind} {}", index + 1)),
            },
        )?;
        if held {
            row.showroom -= 1;
        }
        if kind == "partial" {
            let extra = demo_cents(opened.total_inc_vat * Decimal::new(25, 2));
            if extra > Decimal::ZERO && opened.amount_paid + extra < opened.total_inc_vat {
                laybys::stage_add_payment(tx, opened.id, extra, LaybyTender::Cash)?;
                tx.checkpoint()?;
            }
        }
        if kind == "completed" {
            laybys::stage_complete(tx, opened.id, actor)?;
            tx.checkpoint()?;
            let completed = laybys::get(tx, opened.id)?;
            let ago = (12 + index as i64)
                .min(row.floor_ago.unwrap_or(20) - 3)
                .max(4);
            if let Some(id) = completed.invoice_id {
                stamp_invoice(tx, id, None, today - TimeDelta::days(ago))?;
            }
        }
    }
    Ok(())
}

fn seed_bills(tx: &mut Tx<'_>, suppliers: &BTreeMap<&str, Uuid>, today: NaiveDate) -> Result<()> {
    for (supplier, reference, amount, days_ago, paid) in [
        ("ethnicraft", "BI-BILL-ETH-01", 18500, 80, true),
        ("kramlight", "BI-BILL-KL-01", 6400, 40, true),
        ("patio", "BI-BILL-PL-01", 22300, 55, false),
        ("weylandts", "BI-BILL-WY-01", 9800, 25, true),
    ] {
        if db::has_bill(tx, reference)? {
            continue;
        }
        let issue = today - TimeDelta::days(days_ago);
        let row = bill(
            tx,
            suppliers[supplier],
            issue,
            reference,
            &format!("{BI_MARKER} {reference}"),
            amount.into(),
            ("ZAR", Decimal::ONE),
        )?;
        if paid {
            bill_payment(tx, &row, issue + TimeDelta::days(10), "ZAR", Decimal::ONE)?;
        }
    }
    Ok(())
}
