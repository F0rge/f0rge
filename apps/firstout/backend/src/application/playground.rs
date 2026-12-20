//! Optional home-business startup fixtures. Each pack uses the normal application use cases.

mod bi;

use std::{collections::BTreeMap, net::IpAddr};

use chrono::{NaiveDate, TimeDelta};
use reqwest::Url;
use rust_decimal::Decimal;
use uuid::Uuid;

use crate::{
    config::Config,
    domain::{
        accounts::CODE_INVENTORY,
        bank_imports::{BankStatementClosing, MatchTarget},
        bills::{BillApproval, BillLineVat, BillResponse, NewBill, NewBillLine},
        customers::{NewCustomer, PriceClassification},
        error::{Error, Found, Result},
        identity::StaffIdentity,
        laybys::{LaybyDraft, LaybyResponse, LaybyTender},
        locations::SEED_LOCATIONS,
        payments::{NewPayment, PaymentDirection, PaymentResponse},
        playground::{
            self, BI_MARKER, CATEGORIES, CHAIR, DEMO_MARKER, SOFA_MARKER, SUPPLIER, TABLE,
        },
        proformas::NewProforma,
        purchase_orders::{LandingBillKind, LandingUpload, LineWrite, NewPurchaseOrder},
        sku_changes::{
            CatalogueChange, NewSku, OpeningStock, PriceChange, PriceChanges, SkuChange,
        },
        stored_files::UPLOAD_LONGEST_EDGE,
        tax_invoices::{InvoiceRequest, InvoiceResponse, RequestedLine},
        till::{TillPrice, TillSale, TillSaleResponse, TillTender},
        till_basket::TillBasketLine,
        transfers::{TransferDraft, TransferLineDraft, TransferStatus},
        users::HOME_TEAM_SLUG,
    },
    infrastructure::{
        db::{Tx, directory, playground as db, skus as sku_rows, suppliers as supplier_rows},
        pdf::placeholder,
        playground_pdfs,
        playground_photos::Photos,
    },
};

use super::{
    bank_imports, bank_match, bills, customers, laybys, payments, permissions, ports::BoundedFile,
    proformas, purchase_orders, sku_classification, skus, suppliers, tax_invoices, till, transfers,
};

const PROFORMA: &str = "PF-PLAY-001";
const MINOTTI: &str = "Minotti Agency JHB";
const TRADE_LINE: &str = "Milano L-shape natural linen — trade specification";
const SOFA_LAYBY: &str = "VEL catalogue London sofa layby";
const SOFA_BILL: &str = "VEL-MINOTTI-001";
const FX_BILL: &str = "PG-FX-001";

/// Fail before startup can write to a remote database or use an object storage bucket.
pub(super) fn check_config(config: &Config) -> Result<()> {
    if !config.seed_playground {
        return Ok(());
    }
    let is_loopback = Url::parse(&config.libpq_url()).is_ok_and(|url| {
        url.scheme() == "postgresql"
            && url.host_str().is_some_and(|host| {
                host.eq_ignore_ascii_case("localhost")
                    || host
                        .trim_matches(['[', ']'])
                        .parse::<IpAddr>()
                        .is_ok_and(|ip| ip.is_loopback())
            })
            && !url
                .query_pairs()
                .any(|(key, _)| matches!(key.as_ref(), "host" | "hostaddr" | "service"))
    });
    if !is_loopback || !config.bucket_name.is_empty() {
        return Err(Error::forbidden(
            "Playground seed requires a local database and local storage",
        ));
    }
    Ok(())
}

pub(super) fn seed_if_enabled(tx: &mut Tx<'_>) -> Result<()> {
    if !tx.config().seed_playground {
        return Ok(());
    }
    let seed_base_needed = supplier_id(tx, SUPPLIER)?.is_none() && sku_id(tx, TABLE)?.is_none();
    let demo_needed = sku_id(tx, DEMO_MARKER)?.is_none();
    let sofa_needed = sku_id(tx, SOFA_MARKER)?.is_none();
    let first_pack = if seed_base_needed || demo_needed || sofa_needed {
        "seed"
    } else {
        "BI pack"
    };
    let actor = owner(tx, first_pack)?;
    let pdf = placeholder::build("Playground placeholder");
    let photos = Photos::from_working_directory();
    let actor = if seed_base_needed {
        seed_base(tx, actor, &pdf)?;
        owner(tx, first_pack)?
    } else {
        actor
    };
    repair_stub_pdfs(tx, &pdf)?;
    if demo_needed {
        seed_demo_pack(tx, actor, &photos)?;
    }
    if sofa_needed {
        seed_sofa_pack(tx, actor, &photos)?;
    }
    bi::seed(tx, actor, &photos, &pdf)
}

fn owner(tx: &mut Tx<'_>, pack: &str) -> Result<Uuid> {
    let team_id = tx.team_id()?;
    let email = tx.config().seed_owner_email.clone();
    let missing = || Error::not_found(format!("Owner user not found for playground {pack}"));
    let user = directory::user_by_email(tx, &email)?.ok_or_else(missing)?;
    let (user, member, _) =
        directory::colleague_by_id(tx, team_id, user.id)?.ok_or_else(missing)?;
    // The operator's primary team can differ from their Firstout membership.
    let team = directory::team_by_id(tx, member.team_id)?.found("Playground team not found")?;
    if team.slug != HOME_TEAM_SLUG || !team.is_active() {
        return Err(Error::forbidden(
            "Playground seed requires the active home business",
        ));
    }
    let role = member.role_of(&user).to_owned();
    if user.is_disabled
        || user.is_system()
        || member.is_disabled
        || !permissions::is_owner_role(tx, &role)?
    {
        return Err(Error::forbidden(
            "Playground seed requires an active home owner",
        ));
    }
    let held = permissions::role_keys(tx, &role)?;
    tx.enter_staff(StaffIdentity {
        user_id: user.id,
        team_id: team.id,
        team_name: team.name,
        team_slug: team.slug,
        role,
        default_location_id: member.default_location_of(&user),
        permissions: held,
    })?;
    Ok(user.id)
}

fn location(tx: &mut Tx<'_>, name: &str) -> Result<Uuid> {
    db::active_location(tx, name)?
        .ok_or_else(|| Error::not_found(format!("Location {name} not found")))
}

fn locations(tx: &mut Tx<'_>) -> Result<(Uuid, Uuid)> {
    Ok((
        location(tx, SEED_LOCATIONS[0].0)?,
        location(tx, SEED_LOCATIONS[1].0)?,
    ))
}

fn sku_id(tx: &mut Tx<'_>, our_ref: &str) -> Result<Option<Uuid>> {
    let team = tx.team_id()?;
    Ok(sku_rows::by_our_ref(tx, team, our_ref)?.map(|sku| sku.id))
}

fn supplier_id(tx: &mut Tx<'_>, name: &str) -> Result<Option<Uuid>> {
    let team = tx.team_id()?;
    Ok(supplier_rows::by_name(tx, team, name)?.map(|supplier| supplier.id))
}

fn create_supplier(tx: &mut Tx<'_>, name: &str, currency: &str) -> Result<Uuid> {
    let row = suppliers::create(
        tx,
        &crate::domain::suppliers::NewSupplier {
            name: name.into(),
            default_currency: Some(currency.into()),
            ..Default::default()
        },
    )?;
    tx.checkpoint()?;
    Ok(row.id)
}

fn ensure_supplier(tx: &mut Tx<'_>, name: &str, currency: &str) -> Result<Uuid> {
    match supplier_id(tx, name)? {
        Some(id) => Ok(id),
        None => create_supplier(tx, name, currency),
    }
}

fn create_customer(tx: &mut Tx<'_>, new: NewCustomer) -> Result<Uuid> {
    let row = customers::create(tx, &new)?;
    tx.checkpoint()?;
    Ok(row.customer.id)
}

fn ensure_customer(tx: &mut Tx<'_>, new: NewCustomer) -> Result<Uuid> {
    match db::customer_by_name(tx, &new.name)? {
        Some(id) => Ok(id),
        None => create_customer(tx, new),
    }
}

fn customer(name: &str, email: &str, phone: &str, vat: Option<&str>) -> NewCustomer {
    let mut row = NewCustomer::named(name);
    row.email = Some(email.into());
    row.phone = Some(phone.into());
    if let Some(vat) = vat {
        row.vat_number = Some(vat.into());
        row.price_classification = PriceClassification::Wholesale;
        row.price_tier = "trade".into();
    }
    row
}

fn new_sku(our_ref: &str, name: &str, design: &str, fabric: &str, barcode: String) -> NewSku {
    let mut row = NewSku::new(our_ref, name, design);
    row.our_barcode = Some(barcode);
    row.catalogue.fabric = Some(Some(fabric.into()));
    row
}

fn prices(retail: Decimal, wholesale: Decimal) -> PriceChanges {
    let ex_vat = |value| PriceChange {
        ex_vat: Some(Some(value)),
        inc_vat: None,
    };
    PriceChanges {
        retail: ex_vat(retail),
        wholesale: ex_vat(wholesale),
        ..Default::default()
    }
}

fn change_category(category: &str) -> CatalogueChange {
    CatalogueChange {
        category: Some(Some(category.into())),
        ..Default::default()
    }
}

fn repair_stub_pdfs(tx: &mut Tx<'_>, pdf: &[u8]) -> Result<()> {
    for (id, key) in db::proforma_pdfs(tx, SUPPLIER, PROFORMA)? {
        repair_pdf(tx, &format!("proformas/{id}.pdf"), &key, pdf)?;
    }

    let catalogue = playground::bi_skus()?;
    let refs: Vec<_> = catalogue
        .iter()
        .map(|sku| sku.item.our_ref.as_str())
        .collect();
    let suppliers: Vec<_> = playground::BI_SUPPLIERS
        .iter()
        .map(|supplier| supplier.name)
        .collect();
    for row in db::landing_pdfs(tx, SUPPLIER, PROFORMA, &suppliers, &refs)? {
        let Some(file_id) = row
            .storage_key
            .rsplit('/')
            .next()
            .and_then(|filename| filename.strip_prefix(&format!("{}-", row.kind)))
            .and_then(|name| name.strip_suffix(".pdf"))
            .and_then(|id| Uuid::parse_str(id).ok())
        else {
            continue;
        };
        let relative = format!("landing-bills/{}/{}-{file_id}.pdf", row.order_id, row.kind);
        repair_pdf(tx, &relative, &row.storage_key, pdf)?;
    }
    Ok(())
}

fn repair_pdf(tx: &Tx<'_>, relative: &str, key: &str, pdf: &[u8]) -> Result<()> {
    const FIXTURE_PDF_READ_LIMIT: usize = 8 * 1024 * 1024;
    let team = tx.team_id()?;
    let storage = &tx.ports().storage;
    if storage.reference(team, relative)? == key
        && playground_pdfs::is_local_fixture(key, team, relative)
        && let BoundedFile::Bytes(bytes) =
            storage.read_bounded(team, key, FIXTURE_PDF_READ_LIMIT)?
        && !placeholder::is_openable(&bytes)
    {
        storage.overwrite(team, key, pdf)?;
    }
    Ok(())
}

fn attach_photo(tx: &mut Tx<'_>, sku: Uuid, bytes: &[u8]) -> Result<()> {
    let before = skus::lock_photo_upload(tx, sku)?;
    if before.photo_storage_key.is_none() {
        let job = tx
            .ports()
            .images
            .try_start()
            .ok_or_else(|| Error::unavailable("Playground image processor is busy"))?;
        let jpeg = job
            .resize(bytes, UPLOAD_LONGEST_EDGE)
            .map_err(|error| Error::internal(error.to_string()))?;
        skus::save_photo(tx, before, &jpeg)?;
        tx.checkpoint()?;
    }
    Ok(())
}

fn invoice(
    tx: &mut Tx<'_>,
    customer: Uuid,
    date: NaiveDate,
    description: &str,
    qty: i32,
    unit: Decimal,
) -> Result<InvoiceResponse> {
    let row = tax_invoices::stage_create(
        tx,
        &InvoiceRequest::new(
            customer,
            date,
            vec![RequestedLine {
                description: description.into(),
                qty,
                unit_ex_vat: Some(unit),
                sku_id: None,
                discount_percent: Decimal::ZERO,
            }],
        ),
        None,
    )?;
    tx.checkpoint()?;
    tax_invoices::get(tx, row.id, None)
}

fn record_payment(tx: &mut Tx<'_>, new: NewPayment) -> Result<PaymentResponse> {
    let id = payments::stage_create(tx, &new, None, None)?;
    tx.checkpoint()?;
    payments::get(tx, id)
}

fn bill_payment(
    tx: &mut Tx<'_>,
    bill: &BillResponse,
    date: NaiveDate,
    currency: &str,
    fx: Decimal,
) -> Result<PaymentResponse> {
    record_payment(
        tx,
        NewPayment {
            bill_id: Some(bill.id),
            fx_to_zar: Some(fx),
            ..NewPayment::new(PaymentDirection::Out, bill.amount_foreign, currency, date)
        },
    )
}

fn bill(
    tx: &mut Tx<'_>,
    supplier: Uuid,
    date: NaiveDate,
    reference: &str,
    description: &str,
    amount: Decimal,
    currency_fx: (&str, Decimal),
) -> Result<BillResponse> {
    let (currency, fx) = currency_fx;
    let id = bills::stage_create(
        tx,
        &NewBill {
            supplier_id: supplier,
            supplier_ref: reference.into(),
            issue_date: date,
            due_date: None,
            currency: currency.into(),
            fx_to_zar: Some(fx),
            notes: None,
            approval_status: BillApproval::Approved,
            purchase_order_id: None,
            lines: vec![NewBillLine {
                description: description.into(),
                qty: 1,
                unit_amount: amount,
                account_code: CODE_INVENTORY.into(),
                vat: BillLineVat::None,
            }],
        },
        None,
        None,
    )?;
    tx.checkpoint()?;
    bills::get(tx, id)
}

fn layby(tx: &mut Tx<'_>, draft: LaybyDraft) -> Result<LaybyResponse> {
    let actor = tx.user_id()?;
    let id = laybys::stage_create(tx, draft, actor)?;
    tx.checkpoint()?;
    laybys::get(tx, id)
}

fn purchase_line(sku_id: Uuid, qty: i64, factory_unit_amount: Decimal) -> LineWrite {
    LineWrite {
        id: None,
        sku_id: Some(sku_id),
        supplier_code: None,
        description: None,
        notes: None,
        qty,
        factory_unit_amount,
    }
}

fn order(
    tx: &mut Tx<'_>,
    supplier_id: Uuid,
    proforma_id: Option<Uuid>,
    lines: Vec<LineWrite>,
) -> Result<Uuid> {
    Ok(purchase_orders::create(
        tx,
        NewPurchaseOrder {
            supplier_id,
            proforma_id,
            supplier_ref: None,
            notes: None,
            submit_for_approval: false,
            lines,
        },
    )?
    .id)
}

fn land_order(
    tx: &mut Tx<'_>,
    order: Uuid,
    fx: Decimal,
    pdf: &[u8],
    factory: (&str, Decimal, &str),
    freight: (&str, Decimal),
    clearance: (&str, Decimal),
) -> Result<()> {
    use LandingBillKind::{Clearance, Factory, Freight};
    let upload = |kind, (number, amount, currency): (&str, Decimal, &str)| LandingUpload {
        kind,
        invoice_number: number.into(),
        amount,
        currency: Some(currency.into()),
        pdf: pdf.to_vec(),
    };
    purchase_orders::mark_on_water(tx, order)?;
    purchase_orders::land(
        tx,
        order,
        fx,
        &[
            upload(Factory, factory),
            upload(Freight, (freight.0, freight.1, "ZAR")),
            upload(Clearance, (clearance.0, clearance.1, "ZAR")),
        ],
    )?;
    Ok(())
}

fn transfer(
    tx: &mut Tx<'_>,
    from: Uuid,
    to: Uuid,
    lines: &[(Uuid, i32)],
    notes: Option<String>,
    status: TransferStatus,
) -> Result<Uuid> {
    let actor = tx.user_id()?;
    let draft = transfers::create(
        tx,
        TransferDraft {
            from_location_id: from,
            to_location_id: to,
            notes,
            pick_id: None,
            lines: lines
                .iter()
                .map(|&(sku_id, qty)| TransferLineDraft {
                    sku_id,
                    qty: Decimal::from(qty),
                    from_bin_id: None,
                    to_bin_id: None,
                })
                .collect(),
        },
        actor,
    )?;
    tx.checkpoint()?;
    if matches!(status, TransferStatus::InTransit | TransferStatus::Received) {
        let dispatched = transfers::stage_dispatch(tx, draft.id, actor, true)?;
        tx.checkpoint()?;
        if status == TransferStatus::Received {
            let inputs = dispatched
                .lines
                .into_iter()
                .map(|line| (line.id, line.qty_dispatched.0))
                .collect();
            transfers::stage_receipt(tx, draft.id, inputs, actor)?;
            tx.checkpoint()?;
        }
    }
    Ok(draft.id)
}

fn till_sale(
    tx: &mut Tx<'_>,
    showroom: Uuid,
    customer_id: Option<Uuid>,
    skus: &[Uuid],
    tender: TillTender,
) -> Result<TillSaleResponse> {
    till::create_playground_sale(
        tx,
        TillSale {
            price: TillPrice {
                lines: skus
                    .iter()
                    .map(|&sku_id| TillBasketLine {
                        sku_id,
                        qty: 1,
                        discount_percent: Decimal::ZERO,
                    })
                    .collect(),
                customer_id,
                basket_id: None,
                quote_id: None,
            },
            location_id: showroom,
            tender,
            due_date: None,
            price_revision: None,
            pick_ids: Vec::new(),
            credit_override: false,
            credit_override_reason: None,
            basket_version: None,
            note_printed: None,
            note_internal: None,
            sales_staff_id: None,
        },
    )
}

fn seed_base(tx: &mut Tx<'_>, actor: Uuid, pdf: &[u8]) -> Result<()> {
    let today = tx.today();
    let supplier = create_supplier(tx, SUPPLIER, "ZAR")?;
    let create_item =
        |tx: &mut Tx<'_>, reference, name, design, fabric, retail: i32, wholesale: i32| {
            let sku = skus::create_and_reload(
                tx,
                &new_sku(reference, name, design, fabric, format!("{reference}-1")),
                actor,
            )?;
            skus::update_and_reload(
                tx,
                sku.id,
                &SkuChange {
                    prices: prices(retail.into(), wholesale.into()),
                    ..Default::default()
                },
            )?;
            Ok::<_, Error>(sku.id)
        };
    let table = create_item(
        tx,
        TABLE,
        "Playground dining table",
        "Playground table design",
        "Playground oak",
        10000,
        7000,
    )?;
    let chair = create_item(
        tx,
        CHAIR,
        "Playground dining chair",
        "Playground chair design",
        "Playground fabric",
        2000,
        1400,
    )?;
    let proforma = proformas::create(
        tx,
        NewProforma {
            supplier_id: supplier,
            invoice_number: PROFORMA,
            invoice_date: today,
            currency: "ZAR",
        },
        pdf,
    )?;
    let order = order(
        tx,
        supplier,
        Some(proforma.id),
        vec![
            purchase_line(table, 2, 400.into()),
            purchase_line(chair, 2, 80.into()),
        ],
    )?;
    land_order(
        tx,
        order,
        Decimal::ONE,
        pdf,
        ("PG-FACTORY-001", 960.into(), "ZAR"),
        ("PG-FREIGHT-001", 200.into()),
        ("PG-CLEARANCE-001", 100.into()),
    )?;
    let (warehouse, showroom) = locations(tx)?;
    purchase_orders::receive(tx, order, warehouse, None)?;
    transfer(
        tx,
        warehouse,
        showroom,
        &[(table, 1)],
        None,
        TransferStatus::Received,
    )?;

    let customer = create_customer(tx, NewCustomer::named("Playground Customer"))?;
    let invoice = invoice(
        tx,
        customer,
        today,
        "Playground dining chair",
        1,
        2000.into(),
    )?;
    let incoming = record_payment(
        tx,
        NewPayment::for_invoice(invoice.id, invoice.total_inc_vat, today),
    )?;
    till_sale(tx, showroom, None, &[table], TillTender::Cash)?;
    let fx = Decimal::new(1850, 2);
    let bill = bill(
        tx,
        supplier,
        today,
        FX_BILL,
        "Playground FX freight",
        100.into(),
        ("USD", fx),
    )?;
    let outgoing = bill_payment(tx, &bill, today, "USD", fx)?;

    let csv = format!(
        "Date,Description,Reference,Amount\n{today},Customer payment playground,REF-PG-INV,{}\n{today},Supplier payment playground,REF-PG-BILL,-{}\n{today},Unmatched deposit,REF-PG-UNMATCHED,500.00\n",
        incoming.amount_zar, outgoing.amount_zar,
    );
    let imported = bank_imports::stage_import(
        tx,
        "playground-bank.csv",
        csv.as_bytes(),
        None,
        BankStatementClosing::default(),
    )?;
    tx.checkpoint()?;
    let import = bank_imports::imported_response(tx, imported)?;
    for (amount, payment) in [
        (incoming.amount_zar, incoming.id),
        (-outgoing.amount_zar, outgoing.id),
    ] {
        let line = import
            .lines
            .iter()
            .find(|line| line.amount_zar == amount)
            .ok_or_else(|| Error::internal("Playground bank import lost its payment line"))?;
        bank_match::stage_match_line(tx, import.id, line.id, MatchTarget::Payment(payment))?;
        tx.checkpoint()?;
    }
    Ok(())
}

fn create_opening_skus(
    tx: &mut Tx<'_>,
    actor: Uuid,
    photos: &Photos,
    sofas: bool,
) -> Result<BTreeMap<String, Uuid>> {
    let rows = playground::opening_skus(sofas)?;
    let mut places = BTreeMap::new();
    for row in &rows {
        if !places.contains_key(&row.location) {
            places.insert(row.location.clone(), location(tx, &row.location)?);
        }
    }
    let mut ids = BTreeMap::new();
    for row in rows {
        let item = row.item;
        let mut new = new_sku(
            &item.our_ref,
            &item.name,
            &item.design,
            &item.fabric,
            row.barcode,
        );
        new.catalogue.category = Some(Some(item.category.clone()));
        new.opening = Some(OpeningStock {
            location_id: places[&row.location],
            qty: row.qty,
            unit_cost_zar: row.unit_cost,
            date: None,
        });
        let sku = skus::create_and_reload(tx, &new, actor)?;
        skus::update_and_reload(
            tx,
            sku.id,
            &SkuChange {
                catalogue: change_category(&item.category),
                prices: prices(item.retail, row.wholesale),
                ..Default::default()
            },
        )?;
        if let Some(name) = item.photo {
            attach_photo(tx, sku.id, &photos.read(&name)?)?;
        }
        ids.insert(item.our_ref, sku.id);
    }
    Ok(ids)
}

fn seed_demo_pack(tx: &mut Tx<'_>, actor: Uuid, photos: &Photos) -> Result<()> {
    let (_, showroom) = locations(tx)?;
    let today = tx.today();
    sku_classification::seed_categories(tx, CATEGORIES)?;
    for (reference, category) in [(TABLE, "Tables"), (CHAIR, "Seating")] {
        if let Some(id) = sku_id(tx, reference)? {
            skus::update_and_reload(
                tx,
                id,
                &SkuChange {
                    catalogue: change_category(category),
                    ..Default::default()
                },
            )?;
        }
    }
    let skus = create_opening_skus(tx, actor, photos, false)?;

    let naledi = create_customer(
        tx,
        customer("Naledi Mokoena", "naledi@example.com", "0820001001", None),
    )?;
    let pieter = create_customer(
        tx,
        customer("Pieter van Wyk", "pieter@example.com", "0820001002", None),
    )?;
    let studio = create_customer(
        tx,
        customer(
            "Studio K Interiors",
            "accounts@studiok.example.com",
            "0110001003",
            Some("4123456789"),
        ),
    )?;
    let thandi = create_customer(
        tx,
        customer("Thandi Dlamini", "thandi@example.com", "0820001004", None),
    )?;
    let ottoman = skus["PG-OTTOMAN"];
    let ottoman_total = laybys::preview(tx, studio, &[(ottoman, 1)], actor)?.total_inc_vat;
    use LaybyTender::{Card, Cash};
    for (customer_id, sku, days, held, deposit, tender, notes) in [
        (
            naledi,
            skus[DEMO_MARKER],
            90,
            true,
            2000.into(),
            Cash,
            "Playground open sofa layby",
        ),
        (
            pieter,
            skus["PG-ARMCHAIR"],
            -14,
            true,
            1000.into(),
            Card,
            "Playground overdue armchair layby",
        ),
        (
            studio,
            ottoman,
            21,
            true,
            ottoman_total,
            Cash,
            "Playground ready ottoman layby",
        ),
        (
            thandi,
            skus[DEMO_MARKER],
            60,
            false,
            1500.into(),
            Card,
            "Playground unheld sofa layby",
        ),
    ] {
        layby(
            tx,
            LaybyDraft {
                customer_id,
                location_id: showroom,
                due_date: today + TimeDelta::days(days),
                hold_stock: held,
                deposit_amount: deposit,
                tender,
                lines: vec![(sku, 1)],
                notes: Some(notes.into()),
            },
        )?;
    }
    invoice(
        tx,
        studio,
        today,
        "Playground trade seating",
        2,
        2450.into(),
    )?;
    invoice(
        tx,
        naledi,
        today - TimeDelta::days(40),
        "Playground open balance",
        1,
        1800.into(),
    )?;
    Ok(())
}

fn seed_sofa_pack(tx: &mut Tx<'_>, actor: Uuid, photos: &Photos) -> Result<()> {
    let (_, showroom) = locations(tx)?;
    let today = tx.today();
    sku_classification::seed_categories(tx, CATEGORIES)?;
    let skus = create_opening_skus(tx, actor, photos, true)?;
    let minotti = ensure_supplier(tx, MINOTTI, "EUR")?;
    let hyde_park = ensure_customer(
        tx,
        customer(
            "Hyde Park Living",
            "studio@hydeparkliving.example.com",
            "0110002001",
            None,
        ),
    )?;
    let sandton = ensure_customer(
        tx,
        customer(
            "Atelier Sandton Interiors",
            "accounts@ateliersandton.example.com",
            "0110002002",
            Some("4987654321"),
        ),
    )?;
    ensure_customer(
        tx,
        customer(
            "Camps Bay Home",
            "hello@campsbayhome.example.com",
            "0210002003",
            None,
        ),
    )?;

    if !db::has_invoice_line(tx, TRADE_LINE)? {
        invoice(tx, sandton, today, TRADE_LINE, 1, 54950.into())?;
    }
    if !db::has_layby(tx, SOFA_LAYBY)? {
        layby(
            tx,
            LaybyDraft {
                customer_id: hyde_park,
                location_id: showroom,
                due_date: today + TimeDelta::days(120),
                hold_stock: true,
                deposit_amount: 15000.into(),
                tender: LaybyTender::Card,
                lines: vec![(skus[SOFA_MARKER], 1)],
                notes: Some(SOFA_LAYBY.into()),
            },
        )?;
    }
    if !db::has_bill(tx, SOFA_BILL)? {
        bill(
            tx,
            minotti,
            today,
            SOFA_BILL,
            "Minotti container freight JHB",
            18500.into(),
            ("ZAR", Decimal::ONE),
        )?;
    }
    Ok(())
}
