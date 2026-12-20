//! Workspace capabilities, in-memory filtering and signed revision inputs.

mod registry;
mod revision;
pub use revision::{price_header, revision};

use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, NaiveDate, NaiveDateTime};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    domain::{
        error::{Error, Result},
        python_text::{casefold, json_column_text},
        text::strip,
        time::shop_date,
    },
    text_enum,
};

text_enum! {
    pub enum WorkspaceResource: Literal {
        Skus = "skus", Customers = "customers", Suppliers = "suppliers",
        PriceLists = "price-lists", Locations = "locations", Users = "users", Roles = "roles",
        Accounts = "accounts", RepeatingInvoices = "repeating-invoices", Proformas = "proformas",
        Quotes = "quotes", Payments = "payments", Bills = "bills", Invoices = "invoices",
        Transfers = "transfers", Picks = "picks", Deliveries = "deliveries",
        InboundOrders = "inbound-orders", PurchaseOrders = "purchase-orders",
        SalesOrders = "sales-orders", Laybys = "laybys", Returns = "returns",
        CreditNotes = "credit-notes", Journals = "journals", AuditEvents = "audit-events",
        StockByBin = "stock-by-bin", SalesHistory = "sales-history",
        PurchaseHistory = "purchase-history", SupplierPrices = "supplier-prices",
    }
}

text_enum! {
    pub enum WorkspaceAction: Literal {
        Edit = "edit", Archive = "archive", Restore = "restore", Delete = "delete",
        Disable = "disable", Enable = "enable", Pause = "pause", Resume = "resume",
    }
}

text_enum! { pub enum Lifecycle: Literal { Active = "active", Archived = "archived", All = "all" } }
text_enum! { pub enum Match: Literal { All = "all", Any = "any" } }
text_enum! { pub enum Direction: Literal { Asc = "asc", Desc = "desc" } }
text_enum! { pub enum Projection: Literal { Catalogue = "catalogue" } }
text_enum! {
    pub enum Operator: Literal {
        Eq = "eq", Ne = "ne", Contains = "contains", Gt = "gt", Gte = "gte",
        Lt = "lt", Lte = "lte", Empty = "empty", NotEmpty = "not_empty",
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
    Date,
    Number,
    Boolean,
    Text,
    TextAny,
    Enum(&'static str),
}

pub type Fields = Map<String, Value>;
pub type Rows = BTreeMap<Uuid, Fields>;
pub type Revisions = BTreeMap<String, String>;

#[derive(Debug)]
pub struct Filter {
    pub field: String,
    pub operator: Operator,
    pub value: Value,
}

#[derive(Debug)]
pub struct Sort {
    pub field: String,
    pub direction: Direction,
}

#[derive(Debug)]
pub struct Query {
    pub q: String,
    pub lifecycle: Lifecycle,
    pub matching: Match,
    pub filters: Vec<Filter>,
    pub sort: Option<Sort>,
    pub limit: usize,
    pub offset: usize,
    pub projection: Option<Projection>,
    pub include_items: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, ToSchema)]
pub struct WorkspaceCounts {
    pub active: usize,
    pub archived: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct WorkspaceDependency {
    pub id: Uuid,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct WorkspaceEligible {
    pub id: Uuid,
    pub label: String,
    #[serde(default)]
    pub warnings: Vec<String>,
    #[serde(default)]
    pub dependencies: Vec<WorkspaceDependency>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct WorkspaceBlocked {
    pub id: Uuid,
    pub label: String,
    // Execute checkpoints retain the original shape (no preview data).
    #[serde(default)]
    pub warnings: Vec<String>,
    #[serde(default)]
    pub dependencies: Vec<WorkspaceDependency>,
    pub reason: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct WorkspacePreflightResponse {
    pub preflight_token: String,
    pub eligible: Vec<WorkspaceEligible>,
    pub blocked: Vec<WorkspaceBlocked>,
    pub eligible_count: usize,
    pub blocked_count: usize,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct WorkspaceExecuteResponse {
    pub request_id: Uuid,
    pub succeeded: Vec<Uuid>,
    pub failed: Vec<WorkspaceBlocked>,
    pub replayed: bool,
}

#[derive(Debug)]
pub struct Preflight {
    pub action: WorkspaceAction,
    pub ids: Vec<Uuid>,
    pub selection_token: Option<String>,
    pub excluded_ids: Vec<Uuid>,
    pub revisions: Revisions,
    pub patch: Fields,
}

pub const LABEL_FIELDS: &[&str] = &[
    "name",
    "display_name",
    "delivery_number",
    "transfer_number",
    "po_number",
    "number",
    "return_number",
    "credit_note_number",
    "journal_number",
    "invoice_number",
    "quote_number",
    "so_number",
    "layby_number",
    "bill_number",
    "email",
];

pub fn label(id: Uuid, row: &Fields) -> String {
    LABEL_FIELDS
        .iter()
        .find_map(|field| row.get(*field)?.as_str().filter(|s| !s.is_empty()))
        .map_or_else(|| id.to_string(), str::to_owned)
}

pub fn archived(resource: WorkspaceResource, row: &Fields) -> bool {
    let field = resource.definition().archive_field;
    let flag = row.get(field).and_then(Value::as_bool).unwrap_or_default();
    flag ^ (field == "is_active")
}

pub fn pick_item_label<'a>(
    number: &str,
    kit_ref: Option<&str>,
    kit_name: Option<&str>,
    lines: impl IntoIterator<Item = (&'a str, &'a str), IntoIter: ExactSizeIterator>,
) -> String {
    if let Some(kit) = kit_ref.filter(|s| !s.is_empty()) {
        return format!("{kit} — {}", kit_name.unwrap_or("None"));
    }
    let lines = lines.into_iter();
    let count = lines.len();
    let Some((reference, name)) = lines.min_by_key(|(reference, _)| *reference) else {
        return number.to_owned();
    };
    if count > 1 {
        format!("{reference} — {name} +{} more", count - 1)
    } else {
        format!("{reference} — {name}")
    }
}

fn searched(field: &str, kind: FieldKind, allowed_ids: &[&str]) -> bool {
    matches!(kind, FieldKind::Text | FieldKind::Enum(_))
        && (allowed_ids.contains(&field) || (field != "id" && !field.ends_with("_id")))
}

impl Query {
    pub fn requested_fields(&self) -> BTreeSet<&str> {
        self.filters
            .iter()
            .map(|cond| cond.field.as_str())
            .chain(self.sort.iter().map(|sort| sort.field.as_str()))
            .collect()
    }

    pub fn index_fields(&self, resource: WorkspaceResource) -> BTreeSet<&str> {
        let definition = resource.definition();
        let mut fields = self.requested_fields();
        if !strip(&self.q).is_empty() {
            fields.extend(definition.fields().filter_map(|(name, kind)| {
                searched(name, kind, definition.searched_ids).then_some(name)
            }));
        }
        if self.sort.is_none() {
            fields.extend(LABEL_FIELDS);
        }
        fields
    }

    pub fn matching(
        &self,
        resource: WorkspaceResource,
        candidates: impl IntoIterator<Item = (Uuid, Fields)>,
        ordered: bool,
    ) -> Result<(WorkspaceCounts, Vec<Uuid>)> {
        let definition = resource.definition();
        let kinds: BTreeMap<_, _> = definition.fields().collect();
        let filters = self
            .filters
            .iter()
            .map(|cond| {
                let kind = kinds.get(cond.field.as_str()).ok_or_else(|| {
                    Error::validation(format!("Unsupported filter field: {}", cond.field))
                })?;
                let wanted = checked_value(cond, *kind)?;
                Ok((cond, *kind, wanted))
            })
            .collect::<Result<Vec<_>>>()?;
        let sort = self
            .sort
            .as_ref()
            .map(|sort| {
                let kind = kinds.get(sort.field.as_str()).ok_or_else(|| {
                    Error::validation(format!("Unsupported sort field: {}", sort.field))
                })?;
                Ok::<_, Error>((sort, *kind))
            })
            .transpose()?;
        let q = casefold(strip(&self.q));
        let search: Vec<_> = kinds
            .iter()
            .filter(|(field, kind)| searched(field, **kind, definition.searched_ids))
            .collect();
        let mut counts = WorkspaceCounts::default();
        let mut result = Vec::new();
        for (id, row) in candidates {
            let past = archived(resource, &row);
            if past {
                counts.archived += 1;
            } else {
                counts.active += 1;
            }
            if self.lifecycle != Lifecycle::All && past != (self.lifecycle == Lifecycle::Archived) {
                continue;
            }
            if !q.is_empty()
                && !search
                    .iter()
                    .any(|(field, kind)| search_text(value(&row, field), **kind).contains(&q))
            {
                continue;
            }
            // Python checks every condition, including conditions following a match.
            let flags = filters
                .iter()
                .map(|(cond, kind, wanted)| {
                    matches_filter(
                        value(&row, &cond.field),
                        cond.operator,
                        *kind,
                        wanted.as_ref(),
                    )
                })
                .collect::<Result<Vec<_>>>()?;
            if !flags.is_empty()
                && match self.matching {
                    Match::All => !flags.iter().all(|flag| *flag),
                    Match::Any => !flags.iter().any(|flag| *flag),
                }
            {
                continue;
            }
            let key = if let Some((sort, kind)) = sort {
                let item = value(&row, &sort.field);
                (!item.is_null())
                    .then(|| scalar(item, kind, DateMode::Sort))
                    .transpose()?
            } else if ordered {
                None
            } else {
                Some(Scalar::Text(casefold(&label(id, &row))))
            };
            result.push((id, key));
        }
        if !ordered {
            result.sort_by_key(|(id, _)| *id);
        }
        if sort.is_some_and(|(sort, _)| sort.direction == Direction::Desc) {
            result.sort_by(|(_, a), (_, b)| compare_key(b, a));
        } else {
            result.sort_by(|(_, a), (_, b)| compare_key(a, b));
        }
        Ok((counts, result.into_iter().map(|(id, _)| id).collect()))
    }
}

fn compare_key(a: &Option<Scalar>, b: &Option<Scalar>) -> std::cmp::Ordering {
    a.is_none().cmp(&b.is_none()).then_with(|| a.cmp(b))
}

fn value<'a>(row: &'a Fields, field: &str) -> &'a Value {
    row.get(field).unwrap_or(&Value::Null)
}

fn search_text(value: &Value, kind: FieldKind) -> String {
    if value.is_null()
        || value == false
        || value.as_i64() == Some(0)
        || value.as_array().is_some_and(Vec::is_empty)
    {
        return String::new();
    }
    let text = display(value);
    casefold(&match kind {
        FieldKind::Enum(name) => format!("{name}.{}", text.to_uppercase()),
        _ => text,
    })
}

fn display(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => serde_json::value::to_raw_value(other)
            .ok()
            .and_then(|raw| json_column_text(&raw).ok())
            .unwrap_or_default(),
    }
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Scalar {
    Number(Decimal),
    Boolean(bool),
    Text(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DateMode {
    Input,
    Filter,
    Sort,
}

fn scalar(value: &Value, kind: FieldKind, mode: DateMode) -> Result<Scalar> {
    let text = display(value);
    let invalid = |kind| Error::validation(format!("Invalid {kind} filter value"));
    match kind {
        FieldKind::Number => Decimal::from_str_exact(strip(&text))
            .or_else(|_| Decimal::from_scientific(strip(&text)))
            .map(Scalar::Number)
            .map_err(|_| invalid("number")),
        FieldKind::Boolean => match value {
            Value::Bool(value) => Ok(Scalar::Boolean(*value)),
            Value::String(text) if text == "true" || text == "false" => {
                Ok(Scalar::Boolean(text == "true"))
            }
            _ => Err(invalid("boolean")),
        },
        FieldKind::Date => {
            if mode != DateMode::Input
                && let Some(time) = instant(&text)
            {
                return Ok(Scalar::Text(match mode {
                    DateMode::Sort => time.format("%Y-%m-%dT%H:%M:%S%.6f").to_string(),
                    _ => shop_date(time.and_utc()).to_string(),
                }));
            }
            iso_date(&text)
                .map(|date| Scalar::Text(date.to_string()))
                .ok_or_else(|| invalid("date"))
        }
        _ => {
            let text = value
                .as_array()
                .map(|items| items.iter().map(display).collect::<Vec<_>>().join(" "))
                .unwrap_or(text);
            Ok(Scalar::Text(casefold(&text)))
        }
    }
}

fn iso_date(text: &str) -> Option<NaiveDate> {
    let (text, format) = match (text.len(), text.as_bytes().get(4..6)) {
        (7, _) if text.as_bytes()[4] == b'W' => (format!("{text}1"), "%GW%V%u"),
        (8, Some(b"-W")) => (format!("{text}-1"), "%G-W%V-%u"),
        (8, _) if text.as_bytes()[4] == b'W' => (text.to_owned(), "%GW%V%u"),
        (8, _) => (text.to_owned(), "%Y%m%d"),
        (10, Some(b"-W")) => (text.to_owned(), "%G-W%V-%u"),
        (10, _) => (text.to_owned(), "%Y-%m-%d"),
        _ => return None,
    };
    NaiveDate::parse_from_str(&text, format)
        .ok()
        .filter(|day| day.format(format).to_string() == text)
}

fn instant(text: &str) -> Option<NaiveDateTime> {
    DateTime::parse_from_rfc3339(text)
        .ok()
        .map(|time| time.naive_utc())
        .or_else(|| {
            ["%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%d %H:%M:%S%.f"]
                .iter()
                .find_map(|format| NaiveDateTime::parse_from_str(text, format).ok())
        })
}

fn checked_value(filter: &Filter, kind: FieldKind) -> Result<Option<Scalar>> {
    use Operator::*;
    if matches!(filter.operator, Gt | Gte | Lt | Lte)
        && !matches!(kind, FieldKind::Date | FieldKind::Number)
    {
        return Err(Error::validation("Ranges require a number or date field"));
    }
    if filter.operator == Contains
        && !matches!(
            kind,
            FieldKind::Text | FieldKind::TextAny | FieldKind::Enum(_)
        )
    {
        return Err(Error::validation("Contains requires a text field"));
    }
    if matches!(filter.operator, Empty | NotEmpty) {
        return Ok(None);
    }
    if filter.value.is_null() {
        return Err(Error::validation("A filter value is required"));
    }
    scalar(&filter.value, kind, DateMode::Input).map(Some)
}

fn matches_filter(
    value: &Value,
    op: Operator,
    kind: FieldKind,
    wanted: Option<&Scalar>,
) -> Result<bool> {
    use Operator::*;
    let empty = value.is_null() || value == "" || value.as_array().is_some_and(Vec::is_empty);
    let Some(wanted) = wanted else {
        return Ok(empty == (op == Empty));
    };
    if empty {
        return Ok(op == Ne);
    }
    let contains = |left: &Scalar| match (left, wanted) {
        (Scalar::Text(left), Scalar::Text(right)) => left.contains(right),
        _ => false,
    };
    if kind == FieldKind::TextAny {
        let parts = value
            .as_array()
            .ok_or_else(|| Error::internal("Workspace list field type"))?;
        let parts = parts
            .iter()
            .map(|part| scalar(part, FieldKind::Text, DateMode::Filter))
            .collect::<Result<Vec<_>>>()?;
        return Ok(if op == Contains {
            parts.iter().any(contains)
        } else {
            parts.contains(wanted) == (op == Eq)
        });
    }
    let left = scalar(value, kind, DateMode::Filter)?;
    Ok(match op {
        Eq => &left == wanted,
        Ne => &left != wanted,
        Contains => contains(&left),
        Gt => &left > wanted,
        Gte => &left >= wanted,
        Lt => &left < wanted,
        Lte => &left <= wanted,
        Empty | NotEmpty => empty == (op == Empty),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_timestamps_sort_by_time_and_filter_by_shop_day() {
        let first = json!("2026-12-01T00:30:00+02:00");
        let second = json!("2026-11-30T23:30:00Z");
        assert!(
            scalar(&first, FieldKind::Date, DateMode::Sort).unwrap()
                < scalar(&second, FieldKind::Date, DateMode::Sort).unwrap()
        );
        assert_eq!(
            scalar(&first, FieldKind::Date, DateMode::Filter).unwrap(),
            scalar(&second, FieldKind::Date, DateMode::Filter).unwrap()
        );
    }

    #[test]
    fn test_non_kit_pick_label_names_its_lines() {
        assert_eq!(
            pick_item_label("PCK-0009", None, None, [("SOFA", "SOFA name")]),
            "SOFA — SOFA name"
        );
        assert_eq!(
            pick_item_label(
                "PCK-0009",
                None,
                None,
                [("TABLE", "TABLE name"), ("CHAIR", "CHAIR name")]
            ),
            "CHAIR — CHAIR name +1 more"
        );
        assert_eq!(pick_item_label("PCK-0009", None, None, []), "PCK-0009");
    }
}
