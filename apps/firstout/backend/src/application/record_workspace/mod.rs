//! Complete scoped queries and reviewed, replay-safe record workspace actions.

mod actions;
mod execute;
mod stock;

pub use actions::{Edit, PatchDecoder};
pub use execute::{Execution, FailedRecord};

use std::collections::{BTreeMap, BTreeSet};

use rust_decimal::Decimal;
use serde::Serialize;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{
    audit, bills, credit_notes, customers, deliveries, laybys, payments, picks, proformas,
    purchase_orders, quotes, record_tokens, records, repeating_invoices, sales_orders, sku_archive,
    skus, stock_returns, suppliers, tax_invoices, transfers, users,
};
use crate::{
    domain::{
        customers::{CREDIT_OVERRIDE_KEYS, CustomerAccount},
        error::{Error, Found, Result},
        journals::JournalListItem,
        permissions::{SALES_CUSTOMERS, STOCK_COST_VIEW},
        price_lists::PricedList,
        record_workspace::*,
        suppliers::Supplier,
        users::StaffRecord,
    },
    infrastructure::db::{Tx, journals, price_lists, record_workspace as db},
};

use WorkspaceResource::*;

const MAX_SELECTION: usize = 500;
const NO_PERMISSION: &str = "You do not have permission to perform this action";

/// These endpoint DTOs also serve the workspace. The API supplies their existing mappings.
pub struct Render {
    pub customer: fn(CustomerAccount) -> Result<Fields>,
    pub supplier: fn(Supplier) -> Result<Fields>,
    pub price_list: fn(PricedList) -> Result<Fields>,
    pub user: fn(StaffRecord) -> Result<Fields>,
}

#[derive(Serialize)]
pub struct QueryPage {
    pub items: Vec<Fields>,
    pub total: usize,
    pub counts: WorkspaceCounts,
    pub revisions: Revisions,
    pub selection_token: Option<String>,
    pub selection_ids: Vec<Uuid>,
    pub selection_count: usize,
    pub bulk_available: bool,
}

pub fn query(
    tx: &mut Tx<'_>,
    resource: WorkspaceResource,
    query: Query,
    render: &Render,
) -> Result<QueryPage> {
    require_access(resource, None, &Fields::new(), |key| tx.may(key))?;
    let requested = query.requested_fields();
    if resource == Customers
        && requested.contains("on_hold")
        && !CREDIT_OVERRIDE_KEYS.iter().any(|key| tx.may(key))
    {
        return Err(Error::forbidden(
            "Credit fields require additional permission",
        ));
    }
    let report = report_rows(tx, resource)?;
    let catalogue = resource == Skus && query.projection == Some(Projection::Catalogue);
    let mut stock = stock::Figures::default();
    let mut index = if let Some(report) = &report {
        report.clone()
    } else {
        index_rows(tx, resource, &query.index_fields(resource), None)?
    };
    if resource == Skus {
        stock.fill_index(tx, &mut index, &requested, catalogue)?;
    }
    let ordered = report.is_some();
    let (counts, ids) = query.matching(resource, index, ordered)?;
    let page: Vec<_> = ids
        .iter()
        .skip(query.offset)
        .take(query.limit)
        .copied()
        .collect();
    let bulk_available =
        !resource.definition().actions.is_empty() && tx.config().signing_key().is_some();
    let selectable = ids.len() <= MAX_SELECTION && bulk_available;
    let needed = if selectable { &ids } else { &page };
    let (mut rows, mut revisions) = if resource == PriceLists && !query.include_items {
        price_summaries(tx, needed, render)?
    } else {
        let rows: Rows = if let Some(report) = report {
            let needed: BTreeSet<_> = needed.iter().collect();
            report
                .into_iter()
                .filter(|(id, _)| needed.contains(id))
                .collect()
        } else {
            responses(tx, resource, needed, render)?
        };
        let revisions = rows
            .iter()
            .map(|(id, row)| (id.to_string(), revision(resource, row)))
            .collect();
        (rows, revisions)
    };
    let selection_token = if selectable {
        Some(record_tokens::issue(
            tx,
            "selection",
            &resource.to_string(),
            tx.user_id()?,
            object(json!({"ids": ids, "revisions": revisions}))?,
        )?)
    } else {
        None
    };
    let mut items = page
        .iter()
        .map(|id| rows.remove(id).found("Record not found"))
        .collect::<Result<Vec<_>>>()?;
    if resource == Skus {
        stock.add_page(tx, &page, &mut items, catalogue)?;
    }
    if resource == PriceLists && query.include_items {
        for row in &mut items {
            let count = row
                .get("items")
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            row.insert("item_count".into(), count.into());
        }
    }
    let page_revisions = page
        .iter()
        .map(|id| {
            let key = id.to_string();
            let revision = revisions
                .remove(&key)
                .ok_or_else(|| Error::internal("Workspace page revision missing"))?;
            Ok((key, revision))
        })
        .collect::<Result<_>>()?;
    let total = ids.len();
    Ok(QueryPage {
        items,
        total,
        counts,
        revisions: page_revisions,
        selection_token,
        selection_ids: if selectable { ids } else { Vec::new() },
        selection_count: total,
        bulk_available,
    })
}

pub fn preflight(
    tx: &mut Tx<'_>,
    resource: WorkspaceResource,
    body: Preflight,
    render: &Render,
    decode: PatchDecoder,
) -> Result<WorkspacePreflightResponse> {
    let actor = tx.user_id()?;
    require_access(resource, Some(body.action), &body.patch, |key| tx.may(key))?;
    require_access(resource, None, &body.patch, |key| tx.may(key))?;
    require_key(tx)?;
    let patch = if body.action == WorkspaceAction::Edit {
        actions::validate_patch(resource, body.patch, decode)?.0
    } else {
        Fields::new()
    };
    let (ids, known) = selection(
        tx,
        resource,
        body.ids,
        body.selection_token,
        body.excluded_ids,
        body.revisions,
    )?;
    if ids.is_empty() || ids.len() > MAX_SELECTION {
        return Err(Error::validation(
            "Choose between 1 and 500 records; refine filters for a larger result",
        ));
    }
    let patch_repr = serde_json::value::to_raw_value(&patch).map_err(Error::internal)?;
    if crate::domain::python_text::json_column_text(&patch_repr)
        .map_err(Error::internal)?
        .chars()
        .count()
        > 16000
    {
        return Err(Error::validation("The bulk changes are too large"));
    }
    let records = load(tx, resource, &ids, render)?;
    let mut eligible = Vec::new();
    let mut blocked = Vec::new();
    let mut expected = Revisions::new();
    let mut dependencies = BTreeMap::new();
    for id in ids.iter().copied() {
        let key = id.to_string();
        let Some(row) = records.get(&id) else {
            blocked.push(WorkspaceBlocked {
                id,
                label: "Unavailable record".into(),
                reason: "Record is no longer available".into(),
                warnings: Vec::new(),
                dependencies: Vec::new(),
            });
            continue;
        };
        let current = revision(resource, row);
        let mut reason = if known.get(&key).is_some_and(|known| *known != current) {
            Some("Record changed since selection; refresh and review again".into())
        } else if resource == Skus {
            actions::lifecycle_refusal(resource, body.action, row).map(str::to_owned)
        } else {
            actions::eligibility(tx, resource, body.action, id, row, ids.len(), &patch)?
        };
        let impact = (resource == Skus)
            .then(|| sku_archive::impact(tx, id, body.action == WorkspaceAction::Archive))
            .transpose()?;
        if reason.is_none() {
            reason = impact.as_ref().and_then(|impact| impact.reason.clone());
        }
        let warnings = impact
            .as_ref()
            .map(|impact| impact.warnings.clone())
            .unwrap_or_default();
        let label = label(id, row);
        if let Some(reason) = reason {
            blocked.push(WorkspaceBlocked {
                id,
                label,
                warnings,
                reason,
                dependencies: impact
                    .map(|impact| {
                        impact
                            .dependencies
                            .into_iter()
                            .map(|dependency| WorkspaceDependency {
                                id: dependency.id,
                                label: dependency.label,
                            })
                            .collect()
                    })
                    .unwrap_or_default(),
            });
        } else {
            eligible.push(WorkspaceEligible {
                id,
                label,
                warnings,
                dependencies: Vec::new(),
            });
            if let Some(impact) = impact {
                dependencies.insert(key.clone(), impact.fingerprint);
            }
            expected.insert(key, current);
        }
    }
    let ids: Vec<_> = eligible.iter().map(|row| row.id).collect();
    let preflight_token = record_tokens::issue(
        tx,
        "preflight",
        &resource.to_string(),
        actor,
        object(json!({"action": body.action, "patch": patch, "ids": ids,
            "revisions": expected, "dependencies": dependencies}))?,
    )?;
    Ok(WorkspacePreflightResponse {
        preflight_token,
        eligible_count: eligible.len(),
        blocked_count: blocked.len(),
        eligible,
        blocked,
    })
}

fn selection(
    tx: &Tx<'_>,
    resource: WorkspaceResource,
    ids: Vec<Uuid>,
    token: Option<String>,
    excluded: Vec<Uuid>,
    revisions: Revisions,
) -> Result<(Vec<Uuid>, Revisions)> {
    let Some(token) = token.filter(|token| !token.is_empty()) else {
        let mut seen = BTreeSet::new();
        return Ok((
            ids.into_iter().filter(|id| seen.insert(*id)).collect(),
            revisions,
        ));
    };
    let claims = record_tokens::read(
        tx,
        &token,
        "selection",
        &resource.to_string(),
        tx.user_id()?,
    )?;
    let ids: Vec<Uuid> = claim(&claims, "ids")?;
    let excluded: BTreeSet<_> = excluded.into_iter().collect();
    Ok((
        ids.into_iter()
            .filter(|id| !excluded.contains(id))
            .collect(),
        claim(&claims, "revisions")?,
    ))
}

fn claim<T: serde::de::DeserializeOwned>(claims: &Fields, name: &str) -> Result<T> {
    serde_json::from_value(claims.get(name).cloned().unwrap_or(Value::Null)).map_err(|_| {
        Error::conflict("Selection expired or is invalid. Refresh the table and review again.")
    })
}

fn require_key(tx: &Tx<'_>) -> Result<()> {
    tx.config().signing_key().map(|_| ()).ok_or_else(|| {
        Error::unavailable("Bulk actions are unavailable. Configure RECORD_WORKSPACE_SIGNING_KEY with at least 32 characters on the API, then review the selection again.")
    })
}

fn require_access(
    resource: WorkspaceResource,
    action: Option<WorkspaceAction>,
    patch: &Fields,
    may: impl Fn(&str) -> bool,
) -> Result<()> {
    let definition = resource.definition();
    let permission = if action.is_some() {
        definition.permission
    } else {
        definition.read_permission
    };
    if resource == Customers && action == Some(WorkspaceAction::Edit) {
        if actions::touches_profile(patch) && !may(SALES_CUSTOMERS) {
            return Err(Error::forbidden("Customer profile permission required"));
        }
        if actions::touches_credit(patch) && !CREDIT_OVERRIDE_KEYS.iter().any(|key| may(key)) {
            return Err(Error::forbidden(
                "Credit fields require additional permission",
            ));
        }
    } else if !permission.is_empty() && !may(permission) {
        return Err(Error::forbidden(NO_PERMISSION));
    }
    if action.is_some_and(|action| !definition.actions.contains(&action)) {
        return Err(Error::validation(
            "This action is not supported for these records",
        ));
    }
    Ok(())
}

pub fn object(value: Value) -> Result<Fields> {
    match value {
        Value::Object(fields) => Ok(fields),
        _ => Err(Error::internal("Workspace response is not an object")),
    }
}

pub fn serialize(row: impl Serialize) -> Result<Fields> {
    object(serde_json::to_value(row).map_err(Error::internal)?)
}

fn collect<T: Serialize>(rows: Vec<T>) -> Result<Rows> {
    rows.into_iter()
        .map(|row| {
            let fields = serialize(row)?;
            Ok((row_id(&fields)?, fields))
        })
        .collect()
}

fn row_id(fields: &Fields) -> Result<Uuid> {
    let id = fields
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| Error::internal("Workspace response has no ID"))?;
    id.parse().map_err(Error::internal)
}

fn report_rows(
    tx: &mut Tx<'_>,
    resource: WorkspaceResource,
) -> Result<Option<Vec<(Uuid, Fields)>>> {
    fn ordered<T: Serialize>(items: Vec<T>) -> Result<Option<Vec<(Uuid, Fields)>>> {
        let parsed = items
            .into_iter()
            .map(|item| {
                let fields = serialize(item)?;
                Ok((row_id(&fields)?, fields))
            })
            .collect::<Result<_>>()?;
        Ok(Some(parsed))
    }
    match resource {
        AuditEvents => ordered(audit::list_events(tx, None, None)?.items),
        StockByBin => ordered(records::stock_by_bin(tx, None, None, None)?.items),
        SalesHistory => {
            ordered(records::sales_history(tx, None, None, None, &Default::default())?.items)
        }
        PurchaseHistory => {
            ordered(records::purchase_history(tx, None, None, &Default::default())?.items)
        }
        SupplierPrices => ordered(records::supplier_prices(tx, None, None, None)?.items),
        _ => Ok(None),
    }
}

fn index_rows(
    tx: &mut Tx<'_>,
    resource: WorkspaceResource,
    fields: &BTreeSet<&str>,
    ids: Option<&[Uuid]>,
) -> Result<Vec<(Uuid, Fields)>> {
    let context = db::IndexContext {
        team: tx.team_id()?,
        today: tx.today(),
        show_cost: tx.may(STOCK_COST_VIEW),
    };
    let mut index = db::indexed(tx, &context, resource, fields, ids)?;
    if index.is_empty() {
        return Ok(index);
    }
    match resource {
        Users if fields.contains("email") => {
            for (_, row) in &mut index {
                if let Some(email) = row.get("email").and_then(Value::as_str) {
                    let email = crate::domain::email::normalize_email(email)
                        .unwrap_or_else(|_| email.to_owned());
                    row.insert("email".into(), email.into());
                }
            }
        }
        Skus if fields.contains("retail_inc_vat") => {
            let rate = super::team_settings::current_vat_rate(tx)?;
            for (_, row) in &mut index {
                if let Some(net) = row.get("retail_inc_vat").and_then(decimal_value) {
                    let gross = crate::domain::vat::ex_to_inc(net, rate);
                    row.insert("retail_inc_vat".into(), json!(gross));
                }
            }
        }
        Picks => {
            let staged: Vec<_> = index
                .iter()
                .filter(|(_, row)| row.get("status").and_then(Value::as_str) == Some("staged"))
                .map(|(id, _)| *id)
                .collect();
            let statuses = if staged.is_empty() {
                Default::default()
            } else {
                picks::reported_staged_statuses(tx, &staged)?
            };
            let lines = if fields.contains("item_label") {
                db::pick_lines(tx, context.team)?
            } else {
                Default::default()
            };
            for (id, row) in &mut index {
                if let Some(status) = statuses.get(id) {
                    row.insert("status".into(), json!(status));
                }
                let text = |name| row.get(name).and_then(Value::as_str);
                let closed = matches!(text("status"), Some("staged" | "cancelled"));
                if fields.contains("item_label") {
                    let parts = lines
                        .get(id)
                        .into_iter()
                        .flatten()
                        .map(|(reference, name)| (reference.as_str(), name.as_str()))
                        .collect::<Vec<_>>();
                    let label = pick_item_label(
                        text("number").unwrap_or_default(),
                        text("kit_sku_our_ref"),
                        text("kit_sku_name"),
                        parts,
                    );
                    row.insert("item_label".into(), label.into());
                }
                row.insert("is_closed".into(), closed.into());
            }
        }
        Invoices => {
            for (_, row) in &mut index {
                if row.get("is_archive") != Some(&Value::Bool(true)) {
                    for field in ["vat_amount", "total_inc_vat"] {
                        if let Some(amount) = row.get(field).and_then(decimal_value) {
                            row.insert(field.into(), json!(amount.round_dp(2)));
                        }
                    }
                }
            }
        }
        _ => (),
    }
    Ok(index)
}

fn decimal_value(value: &Value) -> Option<Decimal> {
    value
        .as_str()
        .map_or_else(|| value.to_string().parse().ok(), |text| text.parse().ok())
}

fn load(
    tx: &mut Tx<'_>,
    resource: WorkspaceResource,
    ids: &[Uuid],
    render: &Render,
) -> Result<Rows> {
    let scoped: Vec<_> = index_rows(tx, resource, &BTreeSet::new(), Some(ids))?
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    responses(tx, resource, &scoped, render)
}

fn responses(
    tx: &mut Tx<'_>,
    resource: WorkspaceResource,
    ids: &[Uuid],
    render: &Render,
) -> Result<Rows> {
    if ids.is_empty() {
        return Ok(Rows::new());
    }
    fn mapped<T>(items: Vec<T>, map: fn(T) -> Result<Fields>) -> Result<Rows> {
        items
            .into_iter()
            .map(|item| {
                let row = map(item)?;
                Ok((row_id(&row)?, row))
            })
            .collect()
    }
    let actor = tx.user_id()?;
    match resource {
        Skus => collect(skus::list_by_ids(tx, ids)?),
        Customers => mapped(customers::list_by_ids(tx, ids)?, render.customer),
        Suppliers => mapped(suppliers::list_by_ids(tx, ids)?, render.supplier),
        PriceLists => mapped(super::price_lists::list_by_ids(tx, ids)?, render.price_list),
        Users => mapped(users::list_by_ids(tx, ids)?, render.user),
        Accounts | Locations | Roles => simple_responses(tx, resource, ids),
        Proformas => collect(proformas::list_by_ids(tx, ids)?),
        Bills => collect(bills::list_by_ids(tx, ids)?),
        Quotes => collect(quotes::list_by_ids(tx, ids)?),
        Payments => collect(payments::list_by_ids(tx, ids)?),
        Invoices => collect(tax_invoices::list_by_ids(tx, ids)?),
        RepeatingInvoices => collect(repeating_invoices::list_by_ids(tx, ids)?),
        InboundOrders | PurchaseOrders => {
            let mut rows = collect(purchase_orders::list_by_ids(tx, ids)?)?;
            for row in rows.values_mut() {
                let received = row.get("status").and_then(Value::as_str) == Some("received");
                row.insert("is_received".into(), received.into());
            }
            Ok(rows)
        }
        Transfers => {
            let mut rows = Rows::new();
            for transfer in transfers::list_by_ids(tx, ids, actor)? {
                let id = transfer.id;
                let count = transfer.lines.len();
                let total: Decimal = transfer
                    .lines
                    .iter()
                    .map(|line| line.qty_dispatched.0)
                    .sum();
                let closed = matches!(
                    transfer.status,
                    crate::domain::transfers::TransferStatus::Received
                        | crate::domain::transfers::TransferStatus::Cancelled
                );
                let mut row = serialize(transfer)?;
                row.insert("is_closed".into(), closed.into());
                row.insert(
                    "total_qty".into(),
                    crate::domain::quantity::quantity_text(total).into(),
                );
                row.insert("line_count".into(), count.into());
                rows.insert(id, row);
            }
            Ok(rows)
        }
        Picks => {
            let mut rows = Rows::new();
            for pick in picks::list_by_ids(tx, ids)? {
                let id = pick.id;
                let closed = matches!(
                    pick.status,
                    crate::domain::picks::PickStatus::Staged
                        | crate::domain::picks::PickStatus::Cancelled
                );
                let label = pick_item_label(
                    &pick.number,
                    pick.kit_sku_our_ref.as_deref(),
                    pick.kit_sku_name.as_deref(),
                    pick.lines
                        .iter()
                        .map(|line| (line.sku_our_ref.as_str(), line.sku_name.as_str())),
                );
                let mut row = serialize(pick)?;
                row.insert("is_closed".into(), closed.into());
                row.insert("item_label".into(), label.into());
                rows.insert(id, row);
            }
            Ok(rows)
        }
        Deliveries => {
            let mut rows = Rows::new();
            for delivery in deliveries::list_by_ids(tx, ids)? {
                let id = delivery.id;
                let closed = matches!(
                    delivery.status,
                    crate::domain::deliveries::DeliveryStatus::Delivered
                        | crate::domain::deliveries::DeliveryStatus::Cancelled
                );
                let source = match delivery.source_type {
                    crate::domain::deliveries::DeliverySourceType::Invoice => {
                        delivery.invoice_number.clone()
                    }
                    crate::domain::deliveries::DeliverySourceType::Layby => {
                        delivery.layby_number.clone()
                    }
                    crate::domain::deliveries::DeliverySourceType::SalesOrder => {
                        delivery.so_number.clone()
                    }
                };
                let mut row = serialize(delivery)?;
                row.insert("is_closed".into(), closed.into());
                row.insert("source_number".into(), json!(source));
                rows.insert(id, row);
            }
            Ok(rows)
        }
        SalesOrders => collect(sales_orders::list_by_ids(tx, ids)?),
        Laybys => collect(laybys::list_by_ids(tx, ids)?),
        Returns => collect(stock_returns::list_by_ids(tx, ids)?),
        CreditNotes => collect(credit_notes::list_by_ids(tx, ids)?),
        Journals => collect(
            journals::list_by_ids(tx, ids)?
                .into_iter()
                .map(JournalListItem::from)
                .collect(),
        ),
        AuditEvents | StockByBin | SalesHistory | PurchaseHistory | SupplierPrices => {
            Err(Error::internal("Report rows are already loaded"))
        }
    }
}

fn simple_responses(tx: &mut Tx<'_>, resource: WorkspaceResource, ids: &[Uuid]) -> Result<Rows> {
    let context = db::IndexContext {
        team: tx.team_id()?,
        today: tx.today(),
        show_cost: tx.may(STOCK_COST_VIEW),
    };
    let mut rows = Rows::new();
    for (id, mut row) in db::simple_responses(tx, &context, resource, ids)? {
        row.insert("id".into(), json!(id));
        for field in ["created_at", "updated_at", "archived_at"] {
            if let Some(time) = row.get(field).and_then(Value::as_str).and_then(|text| {
                chrono::NaiveDateTime::parse_from_str(text, "%Y-%m-%dT%H:%M:%S%.f").ok()
            }) {
                row.insert(
                    field.into(),
                    json!(crate::domain::time::Timestamp::new(time)),
                );
            }
        }
        rows.insert(id, row);
    }
    Ok(rows)
}

fn price_summaries(tx: &mut Tx<'_>, ids: &[Uuid], render: &Render) -> Result<(Rows, Revisions)> {
    let team = tx.team_id()?;
    let lists = price_lists::list_by_ids(tx, team, ids)?;
    let mut records = Rows::new();
    let mut headers = Vec::with_capacity(lists.len());
    for list in lists {
        let id = list.id;
        let row = (render.price_list)(PricedList {
            list,
            items: Vec::new(),
        })?;
        let header = price_header(&row);
        let (prefix, suffix) = header
            .split_once("\"items\":[]")
            .ok_or_else(|| Error::internal("Workspace price digest template missing items"))?;
        headers.push(json!({"id": id, "prefix": format!("{prefix}\"items\":["), "suffix": format!("]{suffix}")}));
        records.insert(id, row);
    }
    let mut revisions = Revisions::new();
    if !headers.is_empty() {
        for digest in price_lists::workspace_price_digests(tx, team, &json!(headers))? {
            let row = records.get_mut(&digest.id).found("Price list not found")?;
            row.insert("item_count".into(), digest.item_count.into());
            revisions.insert(digest.id.to_string(), digest.revision);
        }
    }
    Ok((records, revisions))
}
