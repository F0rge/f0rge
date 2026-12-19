//! Python's `seed` of `test_record_workspace_index.py`: 24 records of every kind the record
//! workspace lists, written as rows.

use std::collections::HashSet;

use chrono::{Days, NaiveDate, TimeDelta};
use serde_json::{Value, json};
use uuid::Uuid;

use super::{rows::owner_id, values::day};
use crate::support::TestApp;

pub const N: usize = 24;

/// Python's `cycle`.
pub fn cycle<T: Clone>(values: &[T], index: usize) -> T {
    values[index % values.len()].clone()
}

/// Rows of any table in one statement, their IDs back in order. Fills in `id`, and
/// `created_at` and `updated_at` where the table has them. A column some rows leave out is
/// NULL there. `rows::insert_all` is stricter and needs both times.
pub fn add_rows(app: &TestApp, table: &str, rows: Vec<Value>) -> Vec<String> {
    add(app, table, rows, "origin")
}

/// The same without foreign keys, for rows that point at another business: Python's test
/// database allows that, production's does not.
pub fn add_unchecked_rows(app: &TestApp, table: &str, rows: Vec<Value>) -> Vec<String> {
    add(app, table, rows, "replica")
}

fn add(app: &TestApp, table: &str, mut rows: Vec<Value>, role: &str) -> Vec<String> {
    use diesel::{RunQueryDsl, sql_query, sql_types::Text};

    let known = app.rows(
        "SELECT column_name AS name FROM information_schema.columns
         WHERE table_schema = 'public' AND table_name = $1",
        &[table],
    );
    let known: HashSet<&str> = known
        .iter()
        .filter_map(|row| row["name"].as_str())
        .collect();
    let mut columns: Vec<String> = Vec::new();
    let mut ids = Vec::new();
    for row in &mut rows {
        let row = row.as_object_mut().unwrap();
        let id = row.entry("id").or_insert_with(|| json!(Uuid::new_v4()));
        ids.push(id.as_str().unwrap().to_owned());
        for column in ["created_at", "updated_at"] {
            if known.contains(column) {
                row.entry(column).or_insert_with(|| json!("now"));
            }
        }
        for column in row.keys() {
            assert!(known.contains(column.as_str()), "no {table}.{column}");
            if !columns.contains(column) {
                columns.push(column.clone());
            }
        }
    }
    let columns = columns.join("\", \"");
    let mut admin = app.admin();
    sql_query("SELECT set_config('session_replication_role', $1, false)")
        .bind::<Text, _>(role)
        .execute(&mut admin)
        .unwrap();
    sql_query(format!(
        "INSERT INTO {table} (\"{columns}\")
         SELECT \"{columns}\" FROM jsonb_populate_recordset(NULL::{table}, $1::jsonb)"
    ))
    .bind::<Text, _>(Value::Array(rows).to_string())
    .execute(&mut admin)
    .unwrap_or_else(|cause| panic!("{table}: {cause}"));
    ids
}

/// `extra` on top of `base`, Python's `{**base, **extra}`.
pub fn merged(mut base: Value, extra: &Value) -> Value {
    for (key, value) in extra.as_object().unwrap() {
        base[key] = value.clone();
    }
    base
}

/// Days and times that tie, straddle midnight and differ only by microseconds.
pub fn stamps(i: usize) -> Value {
    let date = NaiveDate::from_ymd_opt(2026, 11, 1).unwrap() + Days::new(i as u64 % 5);
    let created = date
        .and_hms_opt(cycle(&[0, 9, 23], i), 59 * (i as u32 % 2), 0)
        .unwrap();
    let updated = created + TimeDelta::days(i as i64 % 3) + TimeDelta::microseconds(i as i64 % 4);
    json!({"created_at": created, "updated_at": updated})
}

/// A time with a zone, or none for every `missing`-th record.
fn aware(i: usize, missing: usize) -> Value {
    if missing > 0 && i.is_multiple_of(missing) {
        return Value::Null;
    }
    json!(format!("2026-10-{:02}T{}:00:00Z", 1 + i % 6, 22 + i % 2))
}

fn money(i: usize) -> Value {
    json!({
        "subtotal_ex_vat": cycle(&["100.00", "8.70"], i),
        "vat_amount": cycle(&["15.00", "1.31"], i),
        "total_inc_vat": cycle(&["115.00", "10.01"], i),
        "vat_rate": "0.15",
    })
}

/// N rows from one function of the index.
fn each(row: impl Fn(usize) -> Value) -> Vec<Value> {
    (0..N).map(row).collect()
}

/// The lines of N documents: `count(i)` of them for document `i`, built by `line(i, j)`.
fn lines(count: impl Fn(usize) -> usize, line: impl Fn(usize, usize) -> Value) -> Vec<Value> {
    (0..N)
        .flat_map(|i| (0..count(i)).map(move |j| (i, j)))
        .map(|(i, j)| line(i, j))
        .collect()
}

/// N records of every resource: missing values, ties, mixed case, every status, imported
/// history, half-cent amounts, stock at several locations, kits and multi-line documents.
pub fn seed_workspace(app: &TestApp) {
    const NONE: Value = Value::Null;
    let owner = owner_id(app);
    let add = |table: &str, rows: Vec<Value>| add_rows(app, table, rows);
    let s = |text: String| json!(text);
    // None, yesterday, today, tomorrow.
    let due = [NONE, s(day(-1)), s(day(0)), s(day(1))];

    let suppliers = add(
        "suppliers",
        each(|i| {
            let row = json!({
                "name": format!("{} Supplier {i:02}", cycle(&["Ikusasa", "élan", "acme"], i)),
                "default_currency": cycle(&["USD", "ZAR", "EUR"], i),
                "vat_number": cycle(&[NONE, s(format!("4{i:09}"))], i),
                "address": cycle(&[NONE, json!(""), json!("12 Straße, Bedfordview")], i),
                "is_archived": i % 5 == 0,
            });
            merged(row, &stamps(i))
        }),
    );
    let customers = add(
        "customers",
        each(|i| {
            let row = json!({
                "name": format!("{} Customer {i:02}", cycle(&["Zola", "adams", "Émile"], i)),
                "email": cycle(&[NONE, s(format!("person{i}@example.com")), json!("")], i),
                "phone": cycle(&[NONE, s(format!("011 555 {i:04}"))], i),
                "customer_type": cycle(&["retail", "trade"], i),
                "price_classification": cycle(&["Retail", "Stockist", "Wholesale", "Decorator"], i),
                "price_tier": cycle(&["standard", "Gold"], i),
                "on_hold": i % 4 == 0,
                "payment_terms_days": cycle(&[NONE, json!(0), json!(30), json!(60)], i),
                "billing_address": cycle(&[NONE, s(format!("{i} Example Street"))], i),
                "is_archived": i % 6 == 0,
            });
            merged(row, &stamps(i))
        }),
    );
    let staff = add(
        "sales_staff",
        vec![
            json!({"name": "Index Thandi"}),
            json!({"name": "index Anna"}),
        ],
    );
    let locations = add(
        "locations",
        (0..4)
            .map(|i| {
                let kind = cycle(&["warehouse", "showroom"], i);
                json!({"name": format!("Index {kind} {i}"), "type": kind, "is_archived": i == 3})
            })
            .collect(),
    );
    let categories = add(
        "sku_categories",
        vec![
            json!({"name": "Index Sofas"}),
            json!({"name": "Index tables"}),
        ],
    );
    let subcategories = add(
        "sku_categories",
        (0..4)
            .map(|i| json!({"name": format!("Index sub {i}"), "parent_id": categories[i % 2]}))
            .collect(),
    );
    let materials = add(
        "materials",
        [("Velvet", "fabric"), ("oak", "wood"), ("Brass", "metal")]
            .map(|(name, family)| json!({"name": format!("Index {name}"), "family": family}))
            .to_vec(),
    );
    let or_none = |values: &[&String], i: usize| {
        let mut choices = vec![NONE];
        choices.extend(values.iter().map(|value| json!(value)));
        cycle(&choices, i)
    };
    let skus = add(
        "skus",
        each(|i| {
            let subcategory = match i % 6 {
                5 => json!(subcategories[1]),
                1 | 4 => json!(subcategories[0]),
                _ => NONE,
            };
            let row = json!({
                "our_ref": cycle(&[format!("IDX-{i:02}"), format!("idx-{i:02}")], i),
                "our_barcode": format!("600{i:05}"),
                "name": format!("{} {}", cycle(&["Sofa", "sofa", "Chair"], i), i % 7),
                "design": format!("Index design {i}"),
                "fabric": format!("Index fabric {i}"),
                "category": cycle(&[NONE, json!("Index Sofas"), json!("Index tables")], i),
                "category_id": or_none(&[&categories[0], &categories[1]], i),
                "subcategory_id": subcategory,
                "colour_name": cycle(&[NONE, json!("Oat"), json!("charcoal")], i),
                "main_material_id": or_none(&[&materials[0], &materials[1], &materials[2]], i),
                "preferred_supplier_id": or_none(&[&suppliers[1], &suppliers[2]], i),
                "is_sellable": i % 5 != 0,
                "do_not_reorder": i % 7 == 0,
                "reorder_min": cycle(&[NONE, json!(3), json!(100)], i),
                "retail_ex_vat": cycle(&[NONE, json!("100.0050"), json!("8.7000")], i),
                "stockist_ex_vat": cycle(&[NONE, json!("1.00")], i),
                "photo_storage_key": cycle(&[NONE, s(format!("sku-{i}.jpg"))], i),
                "is_archived": i % 6 == 0,
                // The model's defaults, which a listed column does not take from the table.
                "carton_count": 1, "sell_multiple": 1, "min_sell_qty": 1,
            });
            merged(row, &stamps(i))
        }),
    );
    add(
        "sku_materials",
        lines(
            |i| if i % 2 == 0 { 1 + i % 4 / 2 } else { 0 },
            |i, j| json!({"sku_id": skus[i], "material_id": materials[(i + j) % 3], "position": 1 - j}),
        ),
    );
    add(
        "sku_bom_lines",
        [8, 9]
            .map(|i| json!({"parent_sku_id": skus[i], "component_sku_id": skus[i + 1], "qty": 2}))
            .to_vec(),
    );
    add(
        "location_stock",
        lines(
            |i| if i % 3 == 0 { 3 } else { 0 },
            |i, j| {
                json!({
                    "sku_id": skus[i],
                    "location_id": locations[(i + j) % 4],
                    "on_hand": cycle(&["2.5", "0", "7", "0.25"], i + j),
                    "unit_cost_zar": cycle(&[NONE, json!("55.5")], i + j),
                })
            },
        ),
    );
    add(
        "sku_stock",
        each(|i| json!({"sku_id": skus[i], "on_order": i % 4})),
    );
    let price_lists = add(
        "price_lists",
        each(|i| {
            let name = format!("{} list {i:02}", cycle(&["Trade", "retail"], i));
            merged(json!({"name": name, "is_archived": i % 4 == 0}), &stamps(i))
        }),
    );
    add(
        "price_list_items",
        lines(
            |i| i % 4,
            |i, j| json!({"price_list_id": price_lists[i], "sku_id": skus[j], "unit_ex_vat": 10 + i}),
        ),
    );
    add(
        "proformas",
        each(|i| {
            let row = json!({
                "supplier_id": suppliers[i % 5],
                "invoice_number": format!("{}-{i:02}", cycle(&["PF", "pf"], i)),
                "invoice_date": format!("2026-10-{:02}", 1 + i % 4),
                "currency": cycle(&["USD", "EUR"], i),
                "pdf_storage_key": format!("proforma-{i}.pdf"),
                "is_archived": i % 5 == 0,
            });
            merged(row, &stamps(i))
        }),
    );
    let schedules = add(
        "repeating_invoices",
        each(|i| {
            let monthly = s(format!("Monthly {}", i % 9));
            let row = json!({
                "customer_id": customers[i % 7],
                "name": cycle(&[NONE, monthly, json!(""), json!("weekly")], i),
                "day_of_month": 1 + i % 6,
                "next_date": day(i as i64 % 5),
                "end_date": cycle(&[NONE, s(day(0)), s(day(30))], i),
                "is_active": i % 4 != 0,
            });
            merged(row, &stamps(i))
        }),
    );
    add(
        "repeating_invoice_lines",
        lines(
            |i| 1 + i % 2,
            |i, j| {
                json!({"schedule_id": schedules[i], "description": "Line", "qty": 1,
                       "unit_ex_vat": 9, "sort_order": j})
            },
        ),
    );

    let invoices = add(
        "tax_invoices",
        each(|i| {
            let row = json!({
                "invoice_number": format!("{}-IDX-{i:02}", cycle(&["INV", "inv"], i)),
                "customer_id": customers[i % 9],
                "issue_date": day(-(i as i64 % 8)),
                "due_date": cycle(&due, i),
                "amount_paid": cycle(&["0", "0", "115.02", "50", "0"], i),
                "amount_credited": cycle(&["0", "0", "0", "0", "0", "0", "115.02", "10"], i),
                "is_archive": i % 11 == 10,
                "on_account": i % 3 == 0,
                "source": cycle(&["manual", "till"], i),
                "sales_staff_id": or_none(&[&staff[0], &staff[1]], i),
                "archived_at": if i % 6 == 5 { aware(i, 0) } else { NONE },
                "payment_status": "unpaid",
                "prices_include_vat": true,
                "reminders_paused": false,
            });
            // Half-cent ties: live invoices show cents, imported ones keep four decimals.
            let half_cents = json!({
                "vat_amount": cycle(&["15.0050", "15.0150", "0"], i),
                "total_inc_vat": cycle(&["115.0050", "115.0150"], i),
            });
            merged(merged(merged(row, &money(i)), &half_cents), &stamps(i))
        }),
    );
    // The model works this out before every insert: `services/settlement.py`.
    app.sql(
        "UPDATE tax_invoices SET payment_status = CASE
             WHEN amount_credited > 0 AND round(total_inc_vat, 2) <= amount_credited THEN 'paid'
             WHEN amount_paid <= 0 THEN 'unpaid'
             WHEN amount_paid >= round(total_inc_vat, 2) - amount_credited THEN 'paid'
             ELSE 'partially_paid' END
         WHERE invoice_number ILIKE 'INV-IDX-%'",
        &[],
    );
    let quote_statuses = [
        "draft",
        "sent",
        "accepted",
        "expired",
        "cancelled",
        "converted",
    ];
    let quotes = add(
        "quotes",
        each(|i| {
            let row = json!({
                "quote_number": format!("QTE-IDX-{i:02}"),
                "customer_id": customers[i % 9],
                "status": cycle(&quote_statuses, i),
                "valid_until": cycle(&due, i / 2),
                "sales_staff_id": or_none(&[&staff[0], &staff[1]], i),
                "created_by_user_id": owner,
                "prices_include_vat": true,
            });
            merged(merged(row, &money(i)), &stamps(i))
        }),
    );
    add(
        "quote_lines",
        lines(
            |i| i % 4,
            |i, j| {
                json!({"quote_id": quotes[i], "sku_id": skus[j], "qty": 1 + i % 3,
                       "unit_ex_vat": 10, "description": "x"})
            },
        ),
    );
    let orders = add(
        "sales_orders",
        each(|i| {
            let quote = if cycle(&quote_statuses, i) == "accepted" {
                json!(quotes[i])
            } else {
                NONE
            };
            let statuses = ["draft", "open", "awaiting_stock", "invoiced", "cancelled"];
            // Python's clock moves on a little for each of them.
            let created = format!("2026-11-30T10:00:00.{i:06}");
            let row = json!({
                "so_number": format!("SO-IDX-{i:02}"),
                "customer_id": customers[i % 9],
                "quote_id": quote,
                "status": cycle(&statuses, i),
                "location_id": or_none(&[&locations[0], &locations[1]], i),
                "hold_stock": i % 2 == 0,
                "awaiting_stock": i % 3 == 0,
                "is_archive": i % 5 == 4,
                "amount_paid": cycle(&["0", "1", "10.01"], i),
                "prices_include_vat": true,
                "created_at": created,
                "updated_at": created,
            });
            merged(row, &money(i))
        }),
    );
    add(
        "sales_order_lines",
        each(|i| {
            json!({"sales_order_id": orders[i], "sku_id": skus[i], "qty": 2, "held_qty": i % 3,
                   "unit_ex_vat": 1, "description": "x"})
        }),
    );
    let laybys = add(
        "laybys",
        each(|i| {
            let row = json!({
                "layby_number": format!("LAY-IDX-{i:02}"),
                "customer_id": customers[i % 9],
                "location_id": locations[i % 2],
                "due_date": day(i as i64 % 3 - 1),
                "hold_stock": i % 2 == 0,
                "status": cycle(&["open", "ready", "completed", "cancelled"], i),
                "amount_paid": i % 3,
                "created_by_user_id": owner,
            });
            merged(merged(row, &money(i)), &stamps(i))
        }),
    );
    add(
        "layby_lines",
        each(|i| json!({"layby_id": laybys[i], "sku_id": skus[i], "qty": 1, "unit_ex_vat": 1})),
    );
    add(
        "stock_returns",
        each(|i| {
            let row = json!({
                "return_number": format!("{}-IDX-{i:02}", cycle(&["RET", "ret"], i)),
                "invoice_id": invoices[i],
                "location_id": locations[i % 3],
                "reason": cycle(&["damaged", "unwanted", "wrong_item", "other"], i),
                "disposition": cycle(&["restock", "write_off"], i),
                "status": cycle(&["draft", "completed", "cancelled"], i),
                "created_by_user_id": owner,
            });
            merged(row, &stamps(i))
        }),
    );
    add(
        "credit_notes",
        each(|i| {
            let row = json!({
                "credit_note_number": format!("{}-IDX-{i:02}", cycle(&["CN", "cn"], i)),
                "invoice_id": invoices[i],
                "reason": cycle(&[NONE, json!("Damaged"), json!(""), json!("wrong colour")], i),
                "issue_date": day(-(i as i64 % 4)),
            });
            merged(merged(row, &money(i)), &stamps(i))
        }),
    );
    let document_types = [
        "invoice",
        "credit_note",
        "bill",
        "payment",
        "stock_adjustment",
        "manual",
    ];
    let journals = add(
        "journal_entries",
        each(|i| {
            json!({
                "document_type": cycle(&document_types, i),
                "document_id": Uuid::new_v4(),
                "memo": cycle(&[NONE, s(format!("Accrual {i}")), json!(""), json!("rent")], i),
                "status": cycle(&["draft", "posted", "voided"], i),
                "entry_date": day(-(i as i64 % 5)),
                "source": cycle(&[NONE, json!("manual"), json!("import:simplepay")], i),
                "journal_number": cycle(&[NONE, s(format!("JNL-IDX-{i:02}"))], i),
                "created_at": stamps(i)["created_at"],
            })
        }),
    );
    let accounts = app.rows("SELECT id FROM accounts ORDER BY code LIMIT 2", &[]);
    add(
        "journal_lines",
        lines(
            |i| i % 3,
            |i, j| {
                let (debit, credit) = if j == 0 { (10 + i, 0) } else { (0, 10 + i) };
                json!({"entry_id": journals[i], "account_id": accounts[j]["id"],
                       "debit_zar": debit, "credit_zar": credit})
            },
        ),
    );
    let bills = add(
        "bills",
        each(|i| {
            let (rate, foreign) = (cycle(&[1, 18], i), 100 + i % 3);
            let row = json!({
                "bill_number": format!("BILL-IDX-{i:02}"),
                "supplier_id": suppliers[i % 5],
                "supplier_ref": format!("{}-{i}", cycle(&["REF", "ref"], i)),
                "issue_date": day(-(i as i64 % 6)),
                "due_date": cycle(&due, i),
                "currency": cycle(&["ZAR", "USD"], i),
                "fx_to_zar": rate,
                "fx_rate_known": true,
                "amount_foreign": foreign,
                "amount_zar": foreign * rate,
                "amount_paid_foreign": cycle(&[0, 40, 0, foreign], i),
                "amount_paid_zar": cycle(&[0, 720, 0, foreign * 18], i),
                "approval_status": cycle(&["draft", "awaiting_approval", "approved", "approved"], i / 2),
                // The model works this out before every insert.
                "payment_status": cycle(&["unpaid", "partially_paid", "unpaid", "paid"], i),
                // The last release's single file: alone, beside its copied row, or blank.
                "pdf_storage_key": cycle(
                    &[NONE, s(format!(" bill-{i}-0.pdf\t")), s(format!("old-{i}.pdf")), json!("\r\n")],
                    i,
                ),
                "is_archive": i % 8 == 7,
                "archived_at": if i % 6 == 5 { aware(i, 0) } else { NONE },
            });
            merged(row, &stamps(i))
        }),
    );
    add(
        "bill_attachments",
        lines(
            |i| i % 3,
            |i, j| {
                json!({"bill_id": bills[i], "storage_key": format!("bill-{i}-{j}.pdf"),
                       "filename": "f.pdf", "content_type": "application/pdf",
                       "uploaded_at": "now"})
            },
        ),
    );
    let payments = add(
        "payments",
        each(|i| {
            let on_account = i % 6 == 2;
            let amount = 10 + i % 4;
            let row = json!({
                "payment_number": format!("PAY-IDX-{i:02}"),
                "bank_account_code": cycle(&[NONE, json!("1100"), json!("1110"), json!("1120")], i),
                "direction": cycle(&["in", "out"], i),
                "invoice_id": if i % 2 == 0 && !on_account { json!(invoices[i]) } else { NONE },
                "customer_id": if on_account { json!(customers[i % 9]) } else { NONE },
                // Odd bills include an imported one, shown by its supplier's number.
                "bill_id": if i % 2 == 1 { json!(bills[i]) } else { NONE },
                "amount": amount,
                "currency": cycle(&["ZAR", "USD"], i),
                "fx_to_zar": 1,
                "amount_zar": amount * cycle(&[1, 18], i),
                "fx_gain_loss_zar": cycle(&["0", "-3.5", "2"], i),
                "paid_on": day(-(i as i64 % 5)),
                "tender": cycle(&[NONE, json!("cash"), json!("eft")], i),
                "reference": cycle(&[NONE, s(format!("ref {}", i % 4)), json!("")], i),
                "is_reconciled": i % 3 == 0,
                "voided_at": if i % 7 == 0 { aware(i, 0) } else { NONE },
            });
            merged(row, &stamps(i))
        }),
    );
    add(
        "payment_allocations",
        lines(
            |i| usize::from(i % 6 == 2),
            |i, _| {
                json!({"payment_id": payments[i], "invoice_id": invoices[i], "amount": 2,
                       "amount_zar": 2, "cleared_zar": 2})
            },
        ),
    );
    let transfers = add(
        "transfers",
        each(|i| {
            let at = stamps(i);
            let row = json!({
                "transfer_number": format!("TRF-IDX-{i:02}"),
                "status": cycle(&["draft", "in_transit", "received", "cancelled"], i),
                "from_location_id": locations[i % 4],
                "to_location_id": locations[(i + 1 + i % 2) % 4],
                "created_by_user_id": owner,
                "dispatched_at": cycle(&[NONE, at["created_at"].clone()], i),
                "received_at": cycle(&[NONE, NONE, at["updated_at"].clone()], i),
                "received_display_name": cycle(&[NONE, json!("Sam"), json!("anna")], i),
            });
            merged(row, &at)
        }),
    );
    add(
        "transfer_lines",
        lines(
            |i| i % 4,
            |i, j| {
                json!({"transfer_id": transfers[i], "sku_id": skus[j],
                       "qty_dispatched": format!("{}.5", 1 + j), "unit_cost_zar": 9})
            },
        ),
    );
    let picks = add(
        "picks",
        each(|i| {
            let kit = i % 3 == 0;
            let row = json!({
                "number": format!("PCK-IDX-{i:02}"),
                "source_type": cycle(&["invoice", "layby", "till", "sales_order"], i),
                "kit_sku_id": if kit { json!(skus[8 + i % 2]) } else { NONE },
                "kit_qty": if kit { json!(1 + i % 2) } else { NONE },
                "status": cycle(&["draft", "confirmed", "picking", "staged", "cancelled"], i),
                "customer_id": or_none(&[&customers[i % 9]], i),
                "staging_location_id": or_none(&[&locations[0], &locations[1]], i),
            });
            merged(row, &stamps(i))
        }),
    );
    let pick_lines = add(
        "pick_lines",
        lines(
            |i| i % 4,
            |i, j| json!({"pick_id": picks[i], "sku_id": skus[(i + 5 * j) % N], "qty_needed": 2}),
        ),
    );
    let allocations = lines(
        |i| i % 4,
        |_, j| json!({"location_id": locations[j], "qty": 1}),
    );
    add(
        "pick_allocations",
        allocations
            .into_iter()
            .zip(&pick_lines)
            .map(|(allocation, line)| merged(allocation, &json!({"pick_line_id": line})))
            .collect(),
    );
    add(
        "deliveries",
        each(|i| {
            let statuses = ["draft", "packed", "loaded", "delivered", "cancelled"];
            let source = |kind: usize, documents: &[String]| {
                if i % 3 == kind {
                    json!(documents[i])
                } else {
                    NONE
                }
            };
            let row = json!({
                "delivery_number": format!("DEL-IDX-{i:02}"),
                "source_type": cycle(&["invoice", "layby", "sales_order"], i),
                "invoice_id": source(0, &invoices),
                "layby_id": source(1, &laybys),
                "sales_order_id": source(2, &orders),
                "location_id": locations[i % 4],
                "status": cycle(&statuses, i),
                "delivery_date": cycle(&[NONE, s(day(0)), s(day(-2))], i),
                "carrier": cycle(&[NONE, json!("Courier"), json!("courier two")], i),
                "tracking_number": cycle(&[NONE, s(format!("TRK{i}"))], i),
                "carton_count": cycle(&[NONE, json!(0), json!(3)], i),
                "created_by_user_id": owner,
            });
            merged(row, &stamps(i))
        }),
    );
    let purchase_orders = add(
        "purchase_orders",
        each(|i| {
            let statuses = ["received", "landed", "on_water", "open", "rejected"];
            let known = if i % 2 == 1 { 5 } else { 3 };
            let row = json!({
                "po_number": format!("PO-IDX-{i:02}"),
                "supplier_id": suppliers[i % 5],
                "status": cycle(&statuses[..known], i),
                "supplier_ref": cycle(&[NONE, s(format!("PI {i}"))], i),
                "ordered_at": aware(i, 4),
                "on_water_at": aware(i + 1, 5),
                "landed_at": aware(i + 2, 3),
                "received_at": aware(i + 3, 2),
                "received_location_id": or_none(&[&locations[0], &locations[1]], i),
                "is_archive": i % 12 == 11,
            });
            merged(row, &stamps(i))
        }),
    );
    add(
        "po_lines",
        lines(
            |i| i % 4,
            // A third line still needs its SKU.
            |i, j| {
                let sku = if j == 2 { NONE } else { json!(skus[j]) };
                json!({"po_id": purchase_orders[i], "sku_id": sku, "qty": 2})
            },
        ),
    );
}
