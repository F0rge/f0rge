//! VAT worksheet fields and persisted snapshot shape.
use crate::domain::{
    error::{Error, Result},
    journals::JournalDocumentType,
    reports::{negate, round_money},
    team_settings::{DEFAULT_LEGAL_NAME, DEFAULT_VAT_NUMBER},
    time::Timestamp,
};
use chrono::{Datelike, Months, NaiveDate};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use utoipa::ToSchema;
use uuid::Uuid;

pub const VAT201_WORKSHEET_GUIDANCE: &str =
    "Reconcile these totals before completing your return in SARS eFiling.";
pub const AS_FILED: &str = "As filed. This snapshot predates the SARS field breakdown.";

fn default_legal_name() -> String {
    DEFAULT_LEGAL_NAME.into()
}
fn default_vat_number() -> String {
    DEFAULT_VAT_NUMBER.into()
}
fn worksheet_guidance() -> String {
    VAT201_WORKSHEET_GUIDANCE.into()
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct VatDocument {
    pub id: Uuid,
    pub number: String,
    pub credit: bool,
    pub party: String,
    pub date: NaiveDate,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub amount_ex: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub vat: Decimal,
    #[serde(default)]
    pub supply_field: Option<String>,
    #[serde(default)]
    pub tax_field: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct LateVatSource {
    pub source_id: Uuid,
    pub source_from: NaiveDate,
    pub source_to: NaiveDate,
    pub target_id: Option<Uuid>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct LateVatDocument {
    pub id: Uuid,
    pub number: String,
    pub credit: bool,
    pub party: String,
    pub date: NaiveDate,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub amount_ex: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub vat: Decimal,
    #[serde(default)]
    pub supply_field: Option<String>,
    #[serde(default)]
    pub tax_field: Option<String>,
    pub source_id: Uuid,
    pub source_from: NaiveDate,
    pub source_to: NaiveDate,
    pub target_id: Option<Uuid>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct VatControlEntry {
    pub id: Uuid,
    pub number: Option<String>,
    pub memo: Option<String>,
    pub date: NaiveDate,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub amount: Decimal,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct LateVatPurchase {
    pub id: Uuid,
    pub number: Option<String>,
    pub memo: Option<String>,
    pub date: NaiveDate,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub amount: Decimal,
    pub source_id: Uuid,
    pub source_from: NaiveDate,
    pub source_to: NaiveDate,
    pub target_id: Option<Uuid>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct VatControl {
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub opening: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub closing: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub difference: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub settlements: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub sales_difference: Decimal,
    #[serde(default = "zero_vat")]
    #[schema(value_type = String, pattern = r"^(?!^[-+.]*$)[+-]?0*\d*\.?\d*$", default = "0.00")]
    pub timing: Decimal,
    pub purchases: Vec<VatControlEntry>,
    #[serde(default)]
    pub late_purchases: Vec<LateVatPurchase>,
    #[serde(default, skip_serializing)]
    #[schema(ignore)]
    pub purchase_ids: Vec<Uuid>,
    pub other: Vec<VatControlEntry>,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub other_total: Decimal,
    #[serde(default)]
    pub restricted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct Vat201Field {
    #[serde(default)]
    pub number: Option<String>,
    pub label: String,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub amount: Decimal,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct Vat201Draft {
    pub period_from: NaiveDate,
    pub period_to: NaiveDate,
    #[serde(default = "default_legal_name")]
    pub vendor_name: String,
    #[serde(default = "default_vat_number")]
    pub vendor_vat_number: String,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub standard_rated_supplies_ex_vat: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub output_tax: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub input_tax: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub net_vat_payable: Decimal,
    pub invoice_count: i64,
    pub credit_note_count: i64,
    #[serde(default = "worksheet_guidance")]
    pub disclaimer: String,
    #[serde(default)]
    pub document_ids: Option<Vec<Uuid>>,
    #[serde(default)]
    pub late_items: Vec<LateVatDocument>,
    #[serde(default)]
    pub control: Option<VatControl>,
    #[serde(default)]
    pub fields: Vec<Vat201Field>,
    #[serde(default)]
    pub field_note: Option<String>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Vat201PeriodResponse {
    pub id: Uuid,
    pub period_from: NaiveDate,
    pub period_to: NaiveDate,
    pub status: Vat201PeriodStatus,
    #[schema(inline)]
    pub locked_at: Option<Timestamp>,
    pub locked_by_user_id: Option<Uuid>,
    pub reopen_reason: Option<String>,
    #[schema(inline)]
    pub created_at: Timestamp,
    #[schema(inline)]
    pub updated_at: Timestamp,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Vat201PeriodDetailResponse {
    pub id: Uuid,
    pub period_from: NaiveDate,
    pub period_to: NaiveDate,
    pub status: Vat201PeriodStatus,
    #[schema(inline)]
    pub locked_at: Option<Timestamp>,
    pub locked_by_user_id: Option<Uuid>,
    pub reopen_reason: Option<String>,
    #[schema(inline)]
    pub created_at: Timestamp,
    #[schema(inline)]
    pub updated_at: Timestamp,
    pub draft: Vat201Draft,
}

crate::text_enum! {
    pub enum Vat201PeriodStatus { Draft = "draft", Due = "due", Locked = "locked" }
}

crate::text_enum! {
    pub enum Vat201PeriodEventAction { Lock = "lock", Reopen = "reopen" }
}

#[derive(Debug, Clone)]
pub struct VatPeriod {
    pub response: Vat201PeriodResponse,
    pub snapshot: Option<serde_json::Value>,
}

impl VatPeriod {
    pub fn detail(self, today: NaiveDate, draft: Vat201Draft) -> Vat201PeriodDetailResponse {
        let p = self.response.exposed(today);
        Vat201PeriodDetailResponse {
            id: p.id,
            period_from: p.period_from,
            period_to: p.period_to,
            status: p.status,
            locked_at: p.locked_at,
            locked_by_user_id: p.locked_by_user_id,
            reopen_reason: p.reopen_reason,
            created_at: p.created_at,
            updated_at: p.updated_at,
            draft,
        }
    }
}

impl Vat201PeriodResponse {
    pub fn exposed(mut self, today: NaiveDate) -> Self {
        if self.status == Vat201PeriodStatus::Draft && today > self.period_to {
            self.status = Vat201PeriodStatus::Due;
        }
        self
    }
}

pub fn validate_period(from: NaiveDate, to: NaiveDate) -> Result<()> {
    if from.day() != 1 {
        return Err(Error::validation(
            "VAT201 period must start on the first day of a month",
        ));
    }
    let expected = from
        .checked_add_months(Months::new(2))
        .and_then(|date| date.pred_opt());
    if expected != Some(to) {
        return Err(Error::validation(
            "VAT201 period must cover exactly two calendar months",
        ));
    }
    Ok(())
}

pub fn from_snapshot(snapshot: Option<serde_json::Value>) -> Result<Vat201Draft> {
    let snapshot =
        snapshot.ok_or_else(|| Error::conflict("Locked VAT201 period is missing a snapshot"))?;
    let mut draft: Vat201Draft = serde_json::from_value(snapshot).map_err(Error::internal)?;
    if draft.fields.is_empty() {
        draft.fields = legacy_fields(&draft);
        draft.field_note = Some(AS_FILED.into());
    }
    Ok(draft)
}

impl Vat201Draft {
    pub fn snapshot(&self) -> Result<serde_json::Value> {
        let mut value = serde_json::to_value(self).map_err(Error::internal)?;
        if let Some(control) = &self.control {
            value["control"]["purchase_ids"] =
                serde_json::to_value(&control.purchase_ids).map_err(Error::internal)?;
        }
        Ok(value)
    }
}

const MANUAL: &str = "Not recorded in Firstout: add by hand if it applies";
const FIELDS: [(&str, &str, Option<&str>); 16] = [
    (
        "1",
        "Standard rate (excluding capital goods and/or services and accommodation)",
        Some("VAT included"),
    ),
    ("4", "Output VAT on field 1", None),
    (
        "1A",
        "Standard rate (only capital goods and/or services)",
        Some(MANUAL),
    ),
    ("4A", "Output VAT on field 1A", Some(MANUAL)),
    (
        "2",
        "Zero rate (excluding goods exported)",
        Some("Review whether any sales belong in field 2A."),
    ),
    ("2A", "Zero rate (only exported goods)", Some(MANUAL)),
    ("3", "Exempt and non-supplies", Some(MANUAL)),
    (
        "12",
        "Other and imported services",
        Some(
            "Includes VAT on recorded sales at the former 14% rate. Add other adjustments by hand if applicable.",
        ),
    ),
    ("13", "Total output tax", None),
    (
        "14",
        "Capital goods and/or services supplied to you",
        Some(MANUAL),
    ),
    ("14A", "Capital goods imported by you", Some(MANUAL)),
    (
        "15",
        "Other goods and/or services supplied to you (not capital goods)",
        Some("Review purchase VAT and move any capital goods or imports to their own fields."),
    ),
    (
        "15A",
        "Other goods imported by you (not capital goods)",
        Some(MANUAL),
    ),
    (
        "18",
        "Other",
        Some("VAT on issued credit notes. Add other adjustments by hand if applicable."),
    ),
    ("19", "Total input tax", None),
    ("20", "VAT payable / refundable", None),
];

fn zero_vat() -> Decimal {
    ZERO_VAT
}

pub const ZERO_VAT: Decimal = Decimal::from_parts(0, 0, 0, false, 2);

pub fn document_amounts(document: &VatDocument) -> impl Iterator<Item = (&str, Decimal)> {
    let supply = match document.supply_field.as_deref() {
        Some("1") => Some(("1", document.amount_ex + document.vat)),
        Some("2") => Some(("2", document.amount_ex)),
        _ => None,
    };
    supply
        .into_iter()
        .chain(document.tax_field.as_deref().map(|field| {
            (
                field,
                if field == "18" {
                    negate(document.vat)
                } else {
                    document.vat
                },
            )
        }))
}

pub fn sars_fields(
    documents: impl IntoIterator<Item = VatDocument>,
    purchase_vat: Decimal,
) -> Vec<Vat201Field> {
    let mut totals: HashMap<String, Decimal> = FIELDS
        .into_iter()
        .map(|(number, _, _)| (number.to_owned(), ZERO_VAT))
        .collect();
    for document in documents {
        for (number, amount) in document_amounts(&document) {
            *totals.entry(number.to_owned()).or_default() += amount;
        }
    }
    totals.insert("13".into(), totals["4"] + totals["12"]);
    totals.insert("15".into(), purchase_vat);
    totals.insert("19".into(), purchase_vat + totals["18"]);
    totals.insert("20".into(), totals["13"] - totals["19"]);
    FIELDS
        .into_iter()
        .map(|(number, label, note)| Vat201Field {
            number: Some(number.into()),
            label: label.into(),
            amount: round_money(totals[number]),
            note: note.map(str::to_owned),
        })
        .collect()
}

pub fn legacy_fields(draft: &Vat201Draft) -> Vec<Vat201Field> {
    [
        (
            None,
            "Net invoiced sales (excl. VAT)",
            draft.standard_rated_supplies_ex_vat,
        ),
        (None, "Output VAT on net invoiced sales", draft.output_tax),
        (None, "Input VAT in this worksheet", draft.input_tax),
        (
            Some("20"),
            "VAT payable / refundable",
            draft.net_vat_payable,
        ),
    ]
    .into_iter()
    .map(|(number, label, amount)| Vat201Field {
        number: number.map(str::to_owned),
        label: label.into(),
        amount,
        note: None,
    })
    .collect()
}

impl From<&LateVatDocument> for VatDocument {
    fn from(item: &LateVatDocument) -> Self {
        Self {
            id: item.id,
            number: item.number.clone(),
            credit: item.credit,
            party: item.party.clone(),
            date: item.date,
            amount_ex: item.amount_ex,
            vat: item.vat,
            supply_field: item.supply_field.clone(),
            tax_field: item.tax_field.clone(),
        }
    }
}

pub const WORKSHEET_TITLE: &str = "VAT201 worksheet";
pub const WORKSHEET_HEADER: [&str; 4] = ["SARS field", "Description", "Amount (ZAR)", "Note"];

pub fn worksheet_rows(draft: &Vat201Draft) -> Vec<[String; 4]> {
    let mut late = HashMap::<String, Vec<[String; 4]>>::new();
    for item in &draft.late_items {
        let description = format!("Late item {} ({})", item.number, item.date);
        let source = format!("From {} to {}", item.source_from, item.source_to);
        let document = VatDocument::from(item);
        let mut amounts = document_amounts(&document).peekable();
        if amounts.peek().is_none() {
            late.entry(String::new()).or_default().push([
                String::new(),
                description,
                format!("{:.2}", round_money(item.vat)),
                format!("{source}. VAT as filed"),
            ]);
        } else {
            for (number, amount) in amounts {
                late.entry(number.to_owned()).or_default().push([
                    number.into(),
                    description.clone(),
                    format!("{:.2}", round_money(amount)),
                    source.clone(),
                ]);
            }
        }
    }
    if let Some(control) = &draft.control {
        for item in &control.late_purchases {
            let reference = item
                .number
                .as_deref()
                .filter(|s| !s.is_empty())
                .or_else(|| item.memo.as_deref().filter(|s| !s.is_empty()))
                .unwrap_or("Purchase VAT");
            late.entry("15".into()).or_default().push([
                "15".into(),
                format!("Late item {reference} ({})", item.date),
                format!("{:.2}", round_money(item.amount)),
                format!("From {} to {}", item.source_from, item.source_to),
            ]);
        }
    }

    let mut rows = Vec::new();
    for field in &draft.fields {
        let number = field.number.as_deref().unwrap_or_default();
        rows.push([
            number.into(),
            field.label.clone(),
            format!("{:.2}", round_money(field.amount)),
            field.note.clone().unwrap_or_default(),
        ]);
        if !number.is_empty() {
            rows.extend(late.remove(number).unwrap_or_default());
        }
    }
    rows.extend(late.remove("").unwrap_or_default());
    rows
}

pub fn build_vat201_csv(draft: &Vat201Draft) -> String {
    use crate::domain::csv::{Cell, CsvWriter};
    let mut csv = CsvWriter::new();
    csv.row([WORKSHEET_TITLE.into()]);
    csv.row(["Period from".into(), draft.period_from.into()]);
    csv.row(["Period to".into(), draft.period_to.into()]);
    csv.row(["Vendor".into(), draft.vendor_name.as_str().into()]);
    csv.row(["VAT number".into(), draft.vendor_vat_number.as_str().into()]);
    if let Some(note) = draft.field_note.as_deref().filter(|note| !note.is_empty()) {
        csv.row([note.into()]);
    }
    csv.row([]);
    csv.row(WORKSHEET_HEADER.map(Cell::from));
    for row in worksheet_rows(draft) {
        csv.row(row.map(Cell::from));
    }
    csv.row([]);
    csv.row(["Invoices in period".into(), draft.invoice_count.into()]);
    csv.row([
        "Credit notes in period".into(),
        draft.credit_note_count.into(),
    ]);
    csv.row([]);
    csv.row([VAT201_WORKSHEET_GUIDANCE.into()]);
    csv.finish()
}

pub struct VatSale {
    pub document: VatDocument,
    pub claimed: bool,
}

impl VatDocument {
    pub fn classify(mut self, rate: Decimal) -> Self {
        let former = rate == Decimal::new(14, 2);
        let zero = rate.is_zero();
        self.supply_field = if zero {
            Some("2".into())
        } else if !self.credit && !former {
            Some("1".into())
        } else {
            None
        };
        self.tax_field = if zero {
            None
        } else if self.credit {
            Some("18".into())
        } else if former {
            Some("12".into())
        } else {
            Some("4".into())
        };
        self
    }
}

pub struct VatPosting {
    pub entry: VatControlEntry,
    pub document_type: JournalDocumentType,
    pub bank_only: bool,
    pub is_input: bool,
    pub claimed: bool,
    pub voided_by_id: Option<Uuid>,
}

pub fn reconcile(
    opening: Decimal,
    output: Decimal,
    entries: Vec<VatPosting>,
    late_purchases: Vec<LateVatPurchase>,
) -> Result<(Decimal, VatControl)> {
    let by_id: HashMap<_, _> = entries
        .iter()
        .map(|posting| (posting.entry.id, posting))
        .collect();
    let reversed_by: HashMap<_, _> = entries
        .iter()
        .filter_map(|p| p.voided_by_id.map(|reverse| (p.entry.id, reverse)))
        .collect();
    let reversals: HashSet<_> = reversed_by.values().copied().collect();
    let mut pairs = HashMap::new();
    for &head in reversed_by.keys().filter(|id| !reversals.contains(id)) {
        let mut first = head;
        while let Some(&second) = reversed_by.get(&first) {
            pairs.insert(first, by_id[&first]);
            pairs.insert(second, by_id[&first]);
            let Some(&next) = reversed_by.get(&second) else {
                break;
            };
            first = next;
        }
    }

    let mut purchases = Vec::new();
    let mut purchase_ids = Vec::new();
    let mut other = Vec::new();
    let mut closing = opening;
    let mut sales = ZERO_VAT;
    let mut settlements = ZERO_VAT;
    let mut carried_out = ZERO_VAT;
    for posting in &entries {
        let entry = &posting.entry;
        closing -= entry.amount;
        let original = pairs.get(&entry.id).copied().unwrap_or(posting);
        if original.is_input {
            if posting.claimed {
                carried_out += entry.amount;
                continue;
            }
            purchase_ids.push(entry.id);
            // The legacy worksheet expects a linked mirror in the same range.
            if let Some(second) = original.voided_by_id
                && !original.claimed
            {
                let mirror = by_id.get(&second).ok_or_else(|| {
                    Error::internal("A VAT reversal is outside its original posting range")
                })?;
                if !mirror.claimed {
                    continue;
                }
            }
            purchases.push(entry.clone());
        } else if original.voided_by_id.is_some() {
            continue;
        } else if matches!(
            posting.document_type,
            JournalDocumentType::Invoice | JournalDocumentType::CreditNote
        ) {
            sales -= entry.amount;
        } else if matches!(
            posting.document_type,
            JournalDocumentType::Manual | JournalDocumentType::Payment
        ) && posting.bank_only
        {
            settlements += entry.amount;
        } else {
            other.push(VatControlEntry {
                amount: negate(entry.amount),
                ..entry.clone()
            });
        }
    }
    let late_input = late_purchases
        .iter()
        .fold(ZERO_VAT, |sum, p| sum + p.amount);
    let input_tax = purchases.iter().fold(late_input, |sum, p| sum + p.amount);
    purchase_ids.extend(late_purchases.iter().map(|p| p.id));
    let other_total = other.iter().fold(ZERO_VAT, |sum, p| sum + p.amount);
    Ok((
        input_tax,
        VatControl {
            opening,
            closing,
            difference: closing - (output - input_tax),
            settlements,
            sales_difference: sales - output,
            timing: late_input - carried_out,
            purchases,
            late_purchases,
            purchase_ids,
            other,
            other_total,
            restricted: false,
        },
    ))
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum LateVatItem {
    Sale(LateVatDocument),
    Purchase(LateVatPurchase),
}

impl utoipa::PartialSchema for LateVatItem {
    fn schema() -> utoipa::openapi::RefOr<utoipa::openapi::Schema> {
        use utoipa::openapi::{Ref, schema::AnyOfBuilder};

        AnyOfBuilder::new()
            .item(Ref::from_schema_name(LateVatDocument::name()))
            .item(Ref::from_schema_name(LateVatPurchase::name()))
            .into()
    }
}

impl ToSchema for LateVatItem {
    fn schemas(schemas: &mut Vec<(String, utoipa::openapi::RefOr<utoipa::openapi::Schema>)>) {
        use utoipa::PartialSchema;

        schemas.push((
            LateVatDocument::name().into_owned(),
            LateVatDocument::schema(),
        ));
        schemas.push((
            LateVatPurchase::name().into_owned(),
            LateVatPurchase::schema(),
        ));
        LateVatDocument::schemas(schemas);
        LateVatPurchase::schemas(schemas);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `app/services/vat201_fields.py`: Python's minus keeps a zero unsigned.
    #[test]
    fn a_credit_note_without_vat_leaves_the_fields_unsigned() {
        let credit = VatDocument {
            id: Uuid::nil(),
            number: "CN-1".into(),
            credit: true,
            party: "Export".into(),
            date: NaiveDate::default(),
            amount_ex: Decimal::new(-10_000, 2),
            vat: Decimal::new(0, 2),
            supply_field: Some("2".into()),
            tax_field: Some("18".into()),
        };
        for (number, amount) in document_amounts(&credit) {
            let expected = if number == "2" { "-100.00" } else { "0.00" };
            assert_eq!(amount.to_string(), expected, "{number}");
        }
        let fields = sars_fields([credit], Decimal::new(0, 2));
        let shown = |number: &str| {
            let field = fields
                .iter()
                .find(|field| field.number.as_deref() == Some(number));
            field.unwrap().amount.to_string()
        };
        assert_eq!(shown("18"), "0.00");
        assert_eq!(shown("19"), "0.00");
        assert_eq!(shown("20"), "0.00");
    }
}
