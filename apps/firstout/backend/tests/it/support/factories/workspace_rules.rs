//! What a record workspace must answer, worked out in the test from the records' full JSON:
//! Python's `record_workspace_filters` and the `Reference` of `test_record_workspace_index.py`.

use std::cmp::Ordering;

use chrono::{NaiveDateTime, Utc};
use firstout_backend::domain::{
    canonical_json::{canonical, payload_hash},
    time::shop_date,
};
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation, decode, encode};
use rust_decimal::Decimal;
use serde_json::{Value, json};

use super::workspace_registry::{Definition, Kind};
use crate::support::TestApp;

// Revisions.

/// Python's `revision`: the fingerprint of a record as its list endpoint answers it. Fields
/// that came later stay out, so selections signed before them still match.
pub fn revision(resource: &str, row: &Value) -> String {
    let mut row = row.clone();
    let fields = row.as_object_mut().unwrap();
    for (newer, added_to) in [
        ("line_count", "deliveries"),
        ("photo_version", "skus"),
        ("is_cin7_generated", "price-lists"),
    ] {
        if resource == added_to {
            assert!(fields.remove(newer).is_some(), "{resource} has no {newer}");
        }
    }
    payload_hash(&canonical(as_python(row)))
}

/// Python hashes `str(value)`: a blank between date and time, and no trailing zeros.
fn as_python(value: Value) -> Value {
    match value {
        Value::Object(fields) => fields
            .into_iter()
            .map(|(key, value)| (key, as_python(value)))
            .collect(),
        Value::Array(items) => items.into_iter().map(as_python).collect(),
        // Quantities are decimals that only JSON shows as numbers with a fraction.
        Value::Number(number) if number.is_f64() => plain(number.as_f64().unwrap()),
        Value::String(text) => {
            let is_decimal = text.contains('.')
                && text
                    .trim_start_matches('-')
                    .starts_with(|c: char| c.is_ascii_digit());
            if let (true, Ok(number)) = (is_decimal, text.parse::<Decimal>()) {
                json!(number.normalize().to_string())
            } else if let Some(time) = instant(&text) {
                let zone = if text.ends_with('Z') { "+00:00" } else { "" };
                let digits = if time.and_utc().timestamp_subsec_micros() == 0 {
                    "%Y-%m-%d %H:%M:%S"
                } else {
                    "%Y-%m-%d %H:%M:%S%.6f"
                };
                json!(format!("{}{zone}", time.format(digits)))
            } else {
                Value::String(text)
            }
        }
        other => other,
    }
}

fn plain(number: f64) -> Value {
    let number: Decimal = number.to_string().parse().unwrap();
    json!(number.normalize().to_string())
}

/// A date and time as the API writes them, in UTC.
fn instant(text: &str) -> Option<NaiveDateTime> {
    let naive = text.strip_suffix('Z').unwrap_or(text);
    NaiveDateTime::parse_from_str(naive, "%Y-%m-%dT%H:%M:%S%.f").ok()
}

// Tokens.

/// The claims of a selection or preflight token, its signature checked with this key.
pub fn claims(token: &Value, key: &str) -> Value {
    let validation = Validation::new(Algorithm::HS256);
    let key = DecodingKey::from_secret(key.as_bytes());
    decode::<Value>(token.as_str().unwrap(), &key, &validation)
        .unwrap()
        .claims
}

pub fn sign_claims(claims: &Value, key: &str) -> String {
    let key = EncodingKey::from_secret(key.as_bytes());
    encode(&Header::new(Algorithm::HS256), claims, &key).unwrap()
}

/// Python's `issue_token`: valid for 15 minutes in the home business.
pub fn issue_token(
    app: &TestApp,
    kind: &str,
    resource: &str,
    actor: &str,
    payload: Value,
) -> String {
    let mut claims = payload;
    claims["kind"] = json!(kind);
    claims["resource"] = json!(resource);
    claims["actor"] = json!(actor);
    claims["tenant"] = json!(app.team_id());
    claims["exp"] = json!(Utc::now().timestamp() + 900);
    sign_claims(&claims, &app.state().config().jwt_secret)
}

// Filters and sorting.

#[derive(Debug, Clone, PartialEq, PartialOrd)]
enum Scalar {
    Number(Decimal),
    Boolean(bool),
    /// Folded text, and dates, which order as text.
    Text(String),
}

/// Python's `casefold`, for the letters these tests use.
pub fn casefold(text: &str) -> String {
    text.to_lowercase().replace('ß', "ss")
}

pub fn is_empty(value: &Value) -> bool {
    value.is_null() || value == "" || value == &json!([])
}

/// How a value compares in a filter. A time counts as its day in the shop.
fn scalar(value: &Value, kind: Kind) -> Scalar {
    let text = match value {
        Value::String(text) => text.clone(),
        Value::Array(parts) => {
            let parts: Vec<&str> = parts.iter().map(|part| part.as_str().unwrap()).collect();
            parts.join(" ")
        }
        other => other.to_string(),
    };
    match kind {
        Kind::Number => Scalar::Number(text.parse().unwrap_or_else(|_| panic!("{value}"))),
        Kind::Boolean => Scalar::Boolean(value.as_bool().unwrap()),
        Kind::Date => Scalar::Text(match instant(&text) {
            Some(time) => shop_date(time.and_utc()).to_string(),
            None => text,
        }),
        Kind::Text | Kind::TextAny | Kind::Enum(_) => Scalar::Text(casefold(&text)),
    }
}

/// How a value sorts: as in a filter, but a time by its full UTC time.
fn sort_scalar(value: &Value, kind: Kind) -> Scalar {
    let time = value
        .as_str()
        .filter(|_| kind == Kind::Date)
        .and_then(instant);
    match time {
        Some(time) => Scalar::Text(time.format("%Y-%m-%dT%H:%M:%S%.6f").to_string()),
        None => scalar(value, kind),
    }
}

/// The text the search box looks in: an enum as Python writes it, `PickStatus.STAGED`.
pub fn searched_text(value: &Value, kind: Kind) -> String {
    match (value, kind) {
        (Value::Null, _) => String::new(),
        (value, Kind::Enum(name)) => {
            format!("{name}.{}", value.as_str().unwrap().to_uppercase())
        }
        (value, _) => value.as_str().unwrap().to_owned(),
    }
}

fn matches(value: &Value, condition: &Value, kind: Kind) -> bool {
    let operator = condition["operator"].as_str().unwrap();
    let wanted = &condition["value"];
    match (operator, is_empty(value)) {
        ("empty", empty) => return empty,
        ("not_empty", empty) => return !empty,
        (_, true) => return operator == "ne",
        _ => {}
    }
    if kind == Kind::TextAny {
        let wanted = scalar(wanted, Kind::Text);
        let found = value.as_array().unwrap().iter();
        let found: Vec<Scalar> = found.map(|item| scalar(item, Kind::Text)).collect();
        return match operator {
            "contains" => found.iter().any(|item| contains(item, &wanted)),
            _ => found.contains(&wanted) == (operator == "eq"),
        };
    }
    let (left, right) = (scalar(value, kind), scalar(wanted, kind));
    match operator {
        "eq" => left == right,
        "ne" => left != right,
        "contains" => contains(&left, &right),
        "gt" => left > right,
        "gte" => left >= right,
        "lt" => left < right,
        "lte" => left <= right,
        other => panic!("no operator {other}"),
    }
}

fn contains(value: &Scalar, part: &Scalar) -> bool {
    match (value, part) {
        (Scalar::Text(value), Scalar::Text(part)) => value.contains(part),
        _ => panic!("contains needs text"),
    }
}

/// What a record is called: the first of these that it has.
const LABEL_FIELDS: [&str; 15] = [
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

fn label(row: &Value) -> &str {
    LABEL_FIELDS
        .iter()
        .chain(&["id"])
        .find_map(|field| row[*field].as_str().filter(|text| !text.is_empty()))
        .unwrap()
}

/// Python's `getattr(row, field)` for the fields a full record shows in another shape.
pub fn value_of(resource: &str, row: &Value, field: &str) -> Value {
    let names = |list: &Value, key: &str| -> Vec<Value> {
        let items = list.as_array().unwrap().iter();
        items.map(|item| item[key].clone()).collect()
    };
    match (resource, field) {
        ("skus", "main_material") => row["main_material"]["name"].clone(),
        ("skus", "material_family") => row["main_material"]["family"].clone(),
        ("skus", "material") => {
            let mut all = names(&row["other_materials"], "name");
            if !row["main_material"].is_null() {
                all.insert(0, row["main_material"]["name"].clone());
            }
            Value::Array(all)
        }
        ("skus", "stocked_at") => names(&row["stock_locations"], "location_name").into(),
        _ => {
            let value = row.get(field);
            value
                .unwrap_or_else(|| panic!("{resource} rows have no {field}: {row}"))
                .clone()
        }
    }
}

fn is_archived(definition: &Definition, row: &Value) -> bool {
    match definition.archive_field {
        "" => false,
        "is_active" => row["is_active"] == false,
        field => row[field].as_bool().unwrap(),
    }
}

/// Python's `Reference.answer`: the matching records in order, and how many are active and
/// archived before any filter.
pub fn answer<'a>(
    definition: &Definition,
    rows: &'a [Value],
    query: &Value,
) -> (Vec<&'a Value>, Value) {
    let value = |row: &Value, field: &str| value_of(definition.resource, row, field);
    let kind_of = |wanted: &str| {
        let mut fields = definition.fields.iter();
        fields.find(|(field, _)| *field == wanted).unwrap().1
    };
    let past = rows
        .iter()
        .filter(|row| is_archived(definition, row))
        .count();
    let counts = json!({"active": rows.len() - past, "archived": past});
    let lifecycle = query["lifecycle"].as_str().unwrap_or("active");
    let search = casefold(query["q"].as_str().unwrap_or_default().trim());
    let none = Vec::new();
    let conditions = query["filters"].as_array().unwrap_or(&none);
    let mut found: Vec<&Value> = rows
        .iter()
        .filter(|row| {
            lifecycle == "all" || is_archived(definition, row) == (lifecycle == "archived")
        })
        .filter(|row| {
            definition.fields.iter().any(|(field, kind)| {
                definition.is_searched(field, *kind)
                    && casefold(&searched_text(&value(row, field), *kind)).contains(&search)
            })
        })
        .filter(|row| {
            let mut held = conditions.iter().map(|condition| {
                let field = condition["field"].as_str().unwrap();
                matches(&value(row, field), condition, kind_of(field))
            });
            conditions.is_empty()
                || if query["match"] == "any" {
                    held.any(|held| held)
                } else {
                    held.all(|held| held)
                }
        })
        .collect();
    found.sort_by_key(|row| row["id"].as_str().unwrap());
    let Some(field) = query["sort"]["field"].as_str() else {
        found.sort_by_key(|row| casefold(label(row)));
        return (found, counts);
    };
    // Empty values go last, or first when the order is turned around. Ties stay by ID.
    let key = |row: &Value| {
        let value = value(row, field);
        let sorted = (!value.is_null()).then(|| sort_scalar(&value, kind_of(field)));
        (value.is_null(), sorted)
    };
    found.sort_by(|left, right| {
        let order = key(left)
            .partial_cmp(&key(right))
            .unwrap_or(Ordering::Equal);
        if query["sort"]["direction"] == "desc" {
            order.reverse()
        } else {
            order
        }
    });
    (found, counts)
}
