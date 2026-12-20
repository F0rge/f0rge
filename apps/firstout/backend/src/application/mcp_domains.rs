//! Compact, typed Firstout use cases for the hand-written MCP actions.

use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::Serialize;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{audit, inventory, journals, ledger, quotes, records, reports, till, transfers};
use crate::{
    domain::{
        catalogue_imports::parse_inventory,
        error::{Error, Found, Result},
        journals::{AccountAmount, JournalStatus, ManualJournal},
        mcp_tokens::Token,
        page::PageParams,
        quotes::{QuoteDraft, QuoteLineInput},
        records::HistoryDates,
        skus::SkuFilter,
        till::TillPrice,
        till_basket::TillBasketLine,
        transfers::{TransferDraft, TransferLineDraft, TransferResponse},
    },
    infrastructure::db::{
        Tx, customers, mcp_domains as db, reorder, skus, till as till_db, transfers as transfers_db,
    },
};

pub fn catalogue_search(
    tx: &mut Tx<'_>,
    query: &str,
    limit: i64,
    offset: i64,
    with_cost: Option<bool>,
) -> Result<Value> {
    let team = tx.team_id()?;
    let filter = SkuFilter {
        q: Some(query.to_owned()),
        ..SkuFilter::default()
    };
    let (found, total) = skus::list_page(tx, team, &filter, limit, offset)?;
    let costs = if with_cost == Some(true) {
        let ids = found.iter().map(|sku| sku.id).collect::<Vec<_>>();
        inventory::unit_costs(tx, &ids)?
    } else {
        Default::default()
    };
    let items = found
        .into_iter()
        .map(|sku| {
            let mut item =
                json!({"id":sku.id,"sku":sku.our_ref,"name":sku.name,"category":sku.category});
            if with_cost.is_some() {
                item["unit_cost_zar"] = json!(costs.get(&sku.id).copied().flatten());
            }
            item
        })
        .collect::<Vec<_>>();
    Ok(json!({"items":items,"total":total}))
}

pub fn read(tx: &mut Tx<'_>, token: &Token, name: &str, args: &Value) -> Result<Value> {
    let team = tx.team_id()?;
    let page = page_params(args);
    let response = match name {
        "catalogue_search" => catalogue_search(
            tx,
            text(args, "query").unwrap_or_default().trim(),
            page.limit,
            page.offset,
            None,
        )?,
        "home_summary" | "current_business" => {
            db::single(tx, team, name)?.found("Business not found")?
        }
        "business_settings" => {
            let settings = db::single(tx, team, name)?;
            json!({"configured":settings.is_some(),"settings":settings})
        }
        "current_token" => json!({
            "name":token.name,
            "expires_at": token.expires_at.format(
                if token.expires_at.timestamp_subsec_micros() == 0 { "%Y-%m-%dT%H:%M:%S+00:00" }
                else { "%Y-%m-%dT%H:%M:%S%.6f+00:00" }
            ).to_string(),
            "status":token.status(tx.now().and_utc()),
        }),
        "my_permissions" => json!({"permissions":tx.staff()?.permissions}),
        "team_members_find" => paged(db::team_members(tx, team, &page)?, &page),
        "bank_unmatched_counts" => paged(db::unmatched(tx, team, &page)?, &page),
        "location_bins_list" => paged(
            db::location_bins(tx, team, uuid(args, "location_id")?, &page)?,
            &page,
        ),
        "stock_on_hand" => paged(
            db::stock_on_hand(
                tx,
                team,
                uuid(args, "sku_id")?,
                optional_uuid(args, "location_id")?,
                &page,
            )?,
            &page,
        ),
        "stock_by_bin" => value(records::stock_by_bin(
            tx,
            Some(&page),
            optional_uuid(args, "location_id")?,
            optional_uuid(args, "sku_id")?,
        )?)?,
        "transfers_find" => paged(db::transfers(tx, team, &page, text(args, "status"))?, &page),
        "transfers_get" => {
            let (mut transfer, lines) = db::transfer(tx, team, uuid(args, "transfer_id")?, &page)?
                .found("Transfer not found")?;
            let result = paged(lines, &page);
            transfer["lines"] = result["items"].clone();
            transfer["next_offset"] = result["next_offset"].clone();
            transfer
        }
        "journals_find" => {
            let scope = ledger::journal_scope(tx);
            paged(db::journals(tx, team, &page, scope)?, &page)
        }
        "sales_history_find" => {
            let result = records::sales_history(
                tx,
                Some(&page),
                optional_uuid(args, "customer_id")?,
                optional_uuid(args, "sku_id")?,
                &HistoryDates::default(),
            )?;
            let items = result
                .items
                .into_iter()
                .map(value)
                .collect::<Result<Vec<_>>>()?;
            json!({"items":project(items, &["kind","document_id","document_number","issue_date","sku_id","our_ref","qty"]),"total":result.total})
        }
        "audit_events_find" => {
            let result = audit::list_events(tx, Some(&page), None)?;
            let items = result
                .items
                .into_iter()
                .map(value)
                .collect::<Result<Vec<_>>>()?;
            json!({"items":project(items, &["at","actor","summary","source","origin","operation_id"]),"total":result.total})
        }
        "reorder_shortages" => {
            let rows = reorder::list_page(tx, None, Some(page.limit + 1), page.offset)?;
            paged(rows.into_iter().map(|row| json!({
                "sku_id":row.sku_id,"our_ref":row.our_ref,"name":row.name,"reorder_min":row.reorder_min,
                "order_up_to":row.order_up_to,"on_hand":row.on_hand,"on_order":row.on_order,"need_qty":row.need_qty,
                "preferred_supplier_id":row.preferred_supplier_id,"min_order_qty":row.min_order_qty,"pack_multiple":row.pack_multiple
            })).collect(), &page)
        }
        "inventory_import_check_csv" => {
            let csv = text(args, "csv_text").unwrap_or_default();
            let parsed = parse_inventory(csv.as_bytes(), None)?;
            const FIELDS: [&str; 8] = [
                "our_ref",
                "name",
                "category",
                "sub_category",
                "retail_inc_vat",
                "barcode",
                "cost_zar",
                "carton_count",
            ];
            let first_errors = parsed.errors.iter().take(5).map(|issue| json!({
                "row":issue.row,
                "fields":FIELDS.iter().filter(|field| issue.message.contains(**field)).collect::<Vec<_>>(),
            })).collect::<Vec<_>>();
            json!({"rows_checked":parsed.preview.row_count,"error_count":parsed.errors.len(),"first_errors":first_errors})
        }
        "report_cash_summary" => {
            let (start, end) = (date(args, "from_date")?, date(args, "to_date")?);
            if !(0..=366).contains(&(end - start).num_days()) {
                return Err(Error::validation("Invalid arguments:  (value_error)"));
            }
            value(reports::cash_summary(
                tx,
                start,
                end,
                Some(uuid(args, "account_id")?),
            )?)?
        }
        "till_price_preview" => {
            let customer = match optional_uuid(args, "customer_id")? {
                Some(id) => customers::by_id(tx, team, id)?,
                None => till_db::walk_in_customer(tx, team)?,
            }
            .found("Customer not found")?;
            let request = TillPrice {
                customer_id: Some(customer.id),
                basket_id: None,
                quote_id: None,
                lines: vec![TillBasketLine {
                    sku_id: uuid(args, "sku_id")?,
                    qty: integer(args, "quantity")?,
                    discount_percent: Decimal::ZERO,
                }],
            };
            let preview = till::preview(tx, &request)?;
            json!({"subtotal_ex_vat":preview.subtotal_ex_vat,"vat_amount":preview.vat_amount,"total_inc_vat":preview.total_inc_vat})
        }
        _ => {
            let rows = db::directory(tx, team, name, &page)?
                .ok_or_else(|| Error::internal("MCP read has no handler"))?;
            paged(rows, &page)
        }
    };
    Ok(response)
}

pub fn write(tx: &mut Tx<'_>, token: &Token, name: &str, args: &Value) -> Result<Value> {
    match name {
        "quotes_create_draft" => {
            let lines = lines(args)?
                .iter()
                .map(|line| {
                    Ok(QuoteLineInput {
                        sku_id: uuid(line, "sku_id")?,
                        qty: integer(line, "qty")?,
                        notes: None,
                        unit_ex_vat: None,
                        discount_percent: Decimal::ZERO,
                    })
                })
                .collect::<Result<_>>()?;
            let draft = QuoteDraft {
                customer_id: uuid(args, "customer_id")?,
                lines,
                notes: string(args, "notes"),
                internal_note: None,
                valid_until: None,
                sales_staff_id: None,
            };
            let quote = quotes::create(tx, draft, token.user_id)?;
            Ok(
                json!({"id":quote.id,"number":quote.quote_number,"status":quote.status,"href":"/quotes"}),
            )
        }
        "journals_create_draft" => {
            let lines = lines(args)?
                .iter()
                .map(|line| {
                    Ok(AccountAmount {
                        account_id: uuid(line, "account_id")?,
                        debit: decimal(line, "debit_zar")?,
                        credit: decimal(line, "credit_zar")?,
                    })
                })
                .collect::<Result<_>>()?;
            let draft = ManualJournal {
                entry_date: date(args, "entry_date")?,
                lines,
                memo: string(args, "memo"),
                status: JournalStatus::Draft,
                source: "mcp".to_owned(),
            };
            let journal = journals::create(tx, &draft, token.user_id)?;
            Ok(
                json!({"id":journal.id,"number":journal.journal_number,"status":journal.status,"href":format!("/ledger?record={}",journal.id)}),
            )
        }
        "transfers_create_draft" => {
            let lines = lines(args)?
                .iter()
                .map(|line| {
                    Ok(TransferLineDraft {
                        sku_id: uuid(line, "sku_id")?,
                        qty: decimal(line, "qty")?,
                        from_bin_id: optional_uuid(line, "from_bin_id")?,
                        to_bin_id: optional_uuid(line, "to_bin_id")?,
                    })
                })
                .collect::<Result<_>>()?;
            let draft = TransferDraft {
                from_location_id: uuid(args, "from_location_id")?,
                to_location_id: uuid(args, "to_location_id")?,
                notes: string(args, "notes"),
                pick_id: None,
                lines,
            };
            Ok(transfer_receipt(transfers::stage_draft(
                tx,
                draft,
                token.user_id,
            )?))
        }
        "transfers_dispatch" => {
            dispatch(tx, token.team_id, token.user_id, uuid(args, "transfer_id")?)
        }
        "transfers_receive" => {
            let id = uuid(args, "transfer_id")?;
            check_movement(tx, token.team_id, id)?;
            let counted = lines(args)?
                .iter()
                .map(|line| Ok((uuid(line, "line_id")?, decimal(line, "qty_received")?)))
                .collect::<Result<_>>()?;
            Ok(transfer_receipt(transfers::stage_receipt(
                tx,
                id,
                counted,
                token.user_id,
            )?))
        }
        "transfers_cancel_draft" => cancel_draft(tx, token.team_id, uuid(args, "transfer_id")?),
        _ => Err(Error::internal("MCP write has no handler")),
    }
}

/// Keep the explicit token scope check even when the transaction can already see the transfer.
pub fn cancel_draft(tx: &mut Tx<'_>, token_team: Uuid, id: Uuid) -> Result<Value> {
    standalone_transfer(tx, token_team, id)?;
    Ok(transfer_receipt(transfers::stage_cancel_draft(tx, id)?))
}

pub fn dispatch(tx: &mut Tx<'_>, token_team: Uuid, user: Uuid, id: Uuid) -> Result<Value> {
    check_movement(tx, token_team, id)?;
    Ok(transfer_receipt(transfers::stage_dispatch(
        tx, id, user, true,
    )?))
}

fn standalone_transfer(tx: &mut Tx<'_>, token_team: Uuid, id: Uuid) -> Result<TransferResponse> {
    let actual_team = tx.team_id()?;
    let transfer = transfers_db::by_id(tx, actual_team, id, true)?
        .filter(|_| actual_team == token_team)
        .found("Transfer not found")?;
    if transfer.pick_id.is_some() {
        return Err(Error::conflict(
            "Complete transfers linked to a pick in the warehouse",
        ));
    }
    Ok(transfer)
}

fn check_movement(tx: &mut Tx<'_>, team: Uuid, id: Uuid) -> Result<()> {
    let transfer = standalone_transfer(tx, team, id)?;
    if transfer.lines.len() > 50 {
        return Err(Error::validation(
            "Process transfers with more than 50 lines in the warehouse",
        ));
    }
    let ids = transfer
        .lines
        .iter()
        .flat_map(|line| [line.from_bin_id, line.to_bin_id])
        .flatten()
        .collect::<Vec<_>>();
    let bins = db::movement_bins(
        tx,
        team,
        [transfer.from_location_id, transfer.to_location_id],
        &ids,
    )?;
    let resolve = |location, requested| {
        bins.iter()
            .find(|(id, at, is_default, archived)| match requested {
                Some(wanted) => *id == wanted,
                None => *at == location && *is_default && !*archived,
            })
    };
    for line in &transfer.lines {
        let source = resolve(transfer.from_location_id, line.from_bin_id);
        let destination = resolve(transfer.to_location_id, line.to_bin_id);
        if source.is_none() || destination.is_none_or(|(_, _, _, archived)| *archived) {
            return Err(Error::conflict(
                "Select active destination and available source bins in the warehouse",
            ));
        }
    }
    Ok(())
}

fn transfer_receipt(transfer: TransferResponse) -> Value {
    json!({"transfer_id":transfer.id,"transfer_number":transfer.transfer_number,"status":transfer.status,"href":"/transfers"})
}

fn text<'a>(args: &'a Value, name: &str) -> Option<&'a str> {
    args[name].as_str()
}

fn string(args: &Value, name: &str) -> Option<String> {
    text(args, name).map(str::to_owned)
}

pub fn uuid(args: &Value, name: &str) -> Result<Uuid> {
    optional_uuid(args, name)?
        .ok_or_else(|| Error::validation(format!("Invalid arguments: {name} (missing)")))
}

fn optional_uuid(args: &Value, name: &str) -> Result<Option<Uuid>> {
    text(args, name)
        .map(|text| {
            Uuid::parse_str(text)
                .map_err(|_| Error::validation(format!("Invalid arguments: {name} (uuid_parsing)")))
        })
        .transpose()
}

fn integer(args: &Value, name: &str) -> Result<i32> {
    args[name]
        .as_i64()
        .and_then(|n| i32::try_from(n).ok())
        .ok_or_else(|| Error::validation(format!("Invalid arguments: {name} (int_type)")))
}

fn decimal(args: &Value, name: &str) -> Result<Decimal> {
    let input = &args[name];
    let encoded = input.to_string();
    let raw = input.as_str().unwrap_or(&encoded);
    raw.parse()
        .or_else(|_| Decimal::from_scientific(raw))
        .map_err(|_| Error::validation(format!("Invalid arguments: {name} (decimal_parsing)")))
}

fn date(args: &Value, name: &str) -> Result<NaiveDate> {
    text(args, name)
        .and_then(|value| value.parse().ok())
        .ok_or_else(|| {
            Error::validation(format!(
                "Invalid arguments: {name} (date_from_datetime_parsing)"
            ))
        })
}

fn lines(args: &Value) -> Result<&[Value]> {
    args["lines"]
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| Error::validation("Invalid arguments: lines (list_type)"))
}

fn page_params(args: &Value) -> PageParams {
    PageParams {
        q: text(args, "query").map(str::trim).map(str::to_owned),
        limit: args["limit"].as_i64().unwrap_or(10),
        offset: args["offset"].as_i64().unwrap_or(0),
    }
}

fn paged(mut items: Vec<Value>, page: &PageParams) -> Value {
    let more = items.len() as i64 > page.limit;
    items.truncate(page.limit as usize);
    json!({"items":items, "next_offset":more.then_some(page.offset + page.limit)})
}

fn value<T: Serialize>(value: T) -> Result<Value> {
    serde_json::to_value(value).map_err(Error::internal)
}

fn project(items: Vec<Value>, fields: &[&str]) -> Vec<Value> {
    items
        .into_iter()
        .map(|item| {
            Value::Object(
                item.as_object()
                    .into_iter()
                    .flatten()
                    .filter(|(key, _)| fields.contains(&key.as_str()))
                    .map(|(key, value)| (key.clone(), value.clone()))
                    .collect(),
            )
        })
        .collect()
}
