//! Supplier document review, matching and money normalization.

use std::collections::{HashMap, HashSet};

use chrono::NaiveDate;
use rust_decimal::{Decimal, prelude::ToPrimitive};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use super::{
    money::{HALF_UP, cents, quantize, times, total},
    proformas::ProformaResponse,
    purchase_orders::{PurchaseOrderResponse, nonblank},
    skus::SkuResponse,
    suppliers::{normalize_currency, normalize_vat_number},
    text::{strip, words},
};

#[derive(Debug, Serialize, ToSchema)]
pub struct ModelUsage {
    pub model: String,
    pub prompt_tokens: i64,
    pub completion_tokens: i64,
    pub total_tokens: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ReviewFlag {
    pub code: &'static str,
    pub message: String,
}

impl ReviewFlag {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct ExtractedParty {
    pub name: String,
    pub vat_number: Option<String>,
    pub address: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct ExtractedLine {
    pub supplier_code: Option<String>,
    pub description: String,
    pub qty: Decimal,
    pub unit_price: Decimal,
    pub discount_percent: Option<Decimal>,
    pub discount_amount: Option<Decimal>,
    pub vat_rate: Option<Decimal>,
    pub vat_amount: Option<Decimal>,
    pub line_total: Option<Decimal>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct ExtractedCharge {
    pub description: String,
    pub amount: Decimal,
}

#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct ExtractedDocument {
    pub supplier: ExtractedParty,
    pub document_number: String,
    pub document_date: Option<NaiveDate>,
    pub currency: String,
    pub po_reference: Option<String>,
    pub proforma_number: Option<String>,
    pub lines: Vec<ExtractedLine>,
    pub charges: Vec<ExtractedCharge>,
    pub subtotal: Option<Decimal>,
    pub vat_total: Option<Decimal>,
    pub total: Option<Decimal>,
    pub payment_terms: Option<String>,
    pub deposit: Option<String>,
}

impl Default for ExtractedDocument {
    fn default() -> Self {
        Self {
            supplier: ExtractedParty::default(),
            document_number: String::new(),
            document_date: None,
            currency: "ZAR".into(),
            po_reference: None,
            proforma_number: None,
            lines: Vec::new(),
            charges: Vec::new(),
            subtotal: None,
            vat_total: None,
            total: None,
            payment_terms: None,
            deposit: None,
        }
    }
}

#[derive(Debug)]
pub struct SupplierRecord {
    pub id: Uuid,
    pub name: String,
    pub vat_number: Option<String>,
    pub address: Option<String>,
}

#[derive(Debug)]
pub struct SkuRecord {
    pub id: Uuid,
    pub our_ref: String,
    pub our_barcode: String,
    pub name: String,
    pub design: String,
    pub fabric: String,
    pub supplier_ref: Option<String>,
}

#[derive(Debug)]
pub struct PriceRecord {
    pub sku_id: Uuid,
    pub supplier_id: Uuid,
    pub supplier_sku: Option<String>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SupplierMatchOut {
    pub supplier_id: Option<Uuid>,
    pub name: String,
    pub vat_number: Option<String>,
    pub address: Option<String>,
    pub confidence: f64,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SkuMatchOut {
    pub sku_id: Uuid,
    pub our_ref: String,
    pub name: String,
    pub confidence: f64,
    pub reason: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ChargeOut {
    pub description: String,
    pub amount: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ReviewedLine {
    pub supplier_code: Option<String>,
    pub description: String,
    pub qty: String,
    pub qty_whole: Option<i64>,
    pub unit_price: String,
    pub discount_percent: Option<String>,
    pub discount_amount: Option<String>,
    pub net_unit_price: String,
    pub vat_rate: Option<String>,
    pub vat_amount: Option<String>,
    pub line_total: Option<String>,
    pub r#match: Option<SkuMatchOut>,
    pub alternatives: Vec<SkuMatchOut>,
    pub flags: Vec<ReviewFlag>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ProformaReview {
    pub supplier: SupplierMatchOut,
    pub supplier_candidates: Vec<SupplierMatchOut>,
    pub document_number: String,
    pub document_date: Option<NaiveDate>,
    pub currency: String,
    pub payment_terms: Option<String>,
    pub deposit: Option<String>,
    pub lines: Vec<ReviewedLine>,
    pub charges: Vec<ChargeOut>,
    pub subtotal: Option<String>,
    pub vat_total: Option<String>,
    pub total: Option<String>,
    pub computed_total: String,
    pub flags: Vec<ReviewFlag>,
    pub usage: ModelUsage,
}

#[derive(Debug, Clone)]
pub struct NewSupplierDetails {
    pub name: String,
    pub vat_number: Option<String>,
    pub address: Option<String>,
    pub default_currency: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ConfirmCharge {
    pub description: String,
    pub amount: Decimal,
}

#[derive(Debug, Clone)]
pub struct ConfirmLine {
    pub supplier_code: Option<String>,
    pub description: String,
    pub qty: i64,
    pub unit_price: Decimal,
    pub discount_percent: Option<Decimal>,
    pub vat_rate: Option<Decimal>,
    pub sku_id: Option<Uuid>,
    pub skip: bool,
}

#[derive(Debug, Clone)]
pub struct ConfirmProforma {
    pub supplier_id: Option<Uuid>,
    pub create_supplier: Option<NewSupplierDetails>,
    pub document_number: String,
    pub document_date: NaiveDate,
    pub currency: String,
    pub payment_terms: Option<String>,
    pub deposit: Option<String>,
    pub vat_total: Option<Decimal>,
    pub total: Option<Decimal>,
    pub charges: Vec<ConfirmCharge>,
    pub lines: Vec<ConfirmLine>,
    pub submit_for_approval: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ProformaConfirmResponse {
    pub proforma: ProformaResponse,
    pub purchase_order: PurchaseOrderResponse,
}

#[derive(Debug)]
pub struct SuggestionInput {
    pub description: String,
    pub supplier_code: Option<String>,
    pub unit_price: Option<Decimal>,
    pub vat_rate: Option<Decimal>,
    pub hint: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SkuSuggestion {
    pub our_ref: String,
    pub our_barcode: String,
    pub name: String,
    pub design: String,
    pub fabric: String,
    pub supplier_ref: Option<String>,
    pub category: Option<String>,
    pub category_id: Option<Uuid>,
    pub cost_price: Option<String>,
    pub vat_rate: Option<String>,
    pub source: &'static str,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct IntakeSkuResponse {
    pub sku: SkuResponse,
    pub supplier_price_id: Uuid,
}

pub struct Upload {
    pub filename: String,
    pub content_type: Option<String>,
    pub data: Vec<u8>,
}

fn norm(value: &str) -> String {
    words(value).collect::<Vec<_>>().join(" ").to_lowercase()
}

fn code(value: Option<&str>) -> String {
    value
        .unwrap_or_default()
        .to_lowercase()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect()
}

/// The same contiguous matching blocks and popularity rule as Python's SequenceMatcher.
fn ratio(left: &str, right: &str) -> f64 {
    let left: Vec<_> = left.chars().collect();
    let right: Vec<_> = right.chars().collect();
    if left.is_empty() || right.is_empty() {
        return 0.0;
    }
    let mut positions = HashMap::<char, Vec<usize>>::new();
    for (index, ch) in right.iter().enumerate() {
        positions.entry(*ch).or_default().push(index);
    }
    if right.len() >= 200 {
        positions.retain(|_, indices| indices.len() <= right.len() / 100 + 1);
    }
    let mut areas = vec![(0, left.len(), 0, right.len())];
    let mut matched = 0;
    while let Some((alo, ahi, blo, bhi)) = areas.pop() {
        let (mut a, mut b, mut len) = (alo, blo, 0);
        let mut previous = HashMap::new();
        for (i, ch) in left.iter().enumerate().take(ahi).skip(alo) {
            let mut current = HashMap::new();
            if let Some(indices) = positions.get(ch) {
                for &j in indices
                    .iter()
                    .skip_while(|j| **j < blo)
                    .take_while(|j| **j < bhi)
                {
                    let size = 1 + j
                        .checked_sub(1)
                        .and_then(|j| previous.get(&j).copied())
                        .unwrap_or_default();
                    current.insert(j, size);
                    if size > len {
                        (a, b, len) = (i + 1 - size, j + 1 - size, size);
                    }
                }
            }
            previous = current;
        }
        while a > alo && b > blo && left[a - 1] == right[b - 1] {
            a -= 1;
            b -= 1;
            len += 1;
        }
        while a + len < ahi && b + len < bhi && left[a + len] == right[b + len] {
            len += 1;
        }
        if len == 0 {
            continue;
        }
        matched += len;
        if alo < a && blo < b {
            areas.push((alo, a, blo, b));
        }
        if a + len < ahi && b + len < bhi {
            areas.push((a + len, ahi, b + len, bhi));
        }
    }
    2.0 * matched as f64 / (left.len() + right.len()) as f64
}

pub fn match_supplier(
    party: &ExtractedParty,
    suppliers: &[SupplierRecord],
) -> (SupplierMatchOut, Vec<SupplierMatchOut>) {
    let vat = normalize_vat_number(party.vat_number.as_deref());
    let name = nonblank(Some(&party.name)).unwrap_or_else(|| "Unknown supplier".into());
    let candidate = |row: &SupplierRecord, confidence, reason| SupplierMatchOut {
        supplier_id: Some(row.id),
        name: row.name.clone(),
        vat_number: row.vat_number.clone(),
        address: row.address.clone(),
        confidence,
        reason,
    };
    if vat.is_some() {
        let hits: Vec<_> = suppliers
            .iter()
            .filter(|row| normalize_vat_number(row.vat_number.as_deref()) == vat)
            .collect();
        match hits.as_slice() {
            [row] => {
                let chosen = candidate(row, 1.0, format!("VAT number matches {}.", row.name));
                return (chosen.clone(), vec![chosen]);
            }
            [first, _, ..] => {
                let many = |row: &SupplierRecord| {
                    candidate(
                        row,
                        0.7,
                        "More than one supplier has this VAT number. Pick the right one.".into(),
                    )
                };
                return (many(first), hits.into_iter().map(many).collect());
            }
            [] => {}
        }
    }
    let key = norm(&name);
    if let Some(row) = suppliers.iter().find(|row| norm(&row.name) == key) {
        let chosen = candidate(row, 0.98, "Supplier name matches.".into());
        return (chosen.clone(), vec![chosen]);
    }
    let mut best = None::<(f64, &SupplierRecord)>;
    for row in suppliers {
        let similarity = ratio(&key, &norm(&row.name));
        if similarity >= 0.88 && best.is_none_or(|(prior, _)| similarity > prior) {
            best = Some((similarity, row));
        }
    }
    if let Some((similarity, row)) = best {
        let confidence = (similarity.min(0.9) * 100.0).round_ties_even() / 100.0;
        let chosen = candidate(
            row,
            confidence,
            format!(
                "Supplier name is similar to {}. Check it before saving.",
                row.name
            ),
        );
        return (chosen.clone(), vec![chosen]);
    }
    (SupplierMatchOut { supplier_id: None, name, vat_number: vat, address: nonblank(party.address.as_deref()),
        confidence: 0.0, reason: "No existing supplier matches this name or VAT number. You can create a new supplier.".into() }, Vec::new())
}

fn match_sku(
    line: &ExtractedLine,
    skus: &[SkuRecord],
    prices: &[PriceRecord],
    supplier: Option<Uuid>,
) -> (Option<SkuMatchOut>, Vec<SkuMatchOut>) {
    const FLOOR: f64 = 0.72;
    let key = code(line.supplier_code.as_deref());
    let mut found = Vec::<SkuMatchOut>::new();
    let mut seen = HashMap::<Uuid, usize>::new();
    let mut push = |sku: &SkuRecord, confidence, reason| {
        let item = SkuMatchOut {
            sku_id: sku.id,
            our_ref: sku.our_ref.clone(),
            name: sku.name.clone(),
            confidence,
            reason,
        };
        if let Some(index) = seen.get(&sku.id).copied() {
            if item.confidence > found[index].confidence {
                found[index] = item;
            }
        } else {
            seen.insert(sku.id, found.len());
            found.push(item);
        }
    };
    if !key.is_empty() {
        if let Some(supplier) = supplier {
            let by_id: HashMap<_, _> = skus.iter().map(|sku| (sku.id, sku)).collect();
            for price in prices.iter().filter(|price| {
                price.supplier_id == supplier && code(price.supplier_sku.as_deref()) == key
            }) {
                if let Some(sku) = by_id.get(&price.sku_id) {
                    push(
                        sku,
                        1.0,
                        format!("Supplier product code matches {}.", sku.our_ref),
                    );
                }
            }
        }
        for sku in skus {
            let (confidence, kind) = if code(sku.supplier_ref.as_deref()) == key {
                (0.98, "Supplier ref on the SKU")
            } else if code(Some(&sku.our_barcode)) == key {
                (0.95, "Barcode")
            } else if code(Some(&sku.our_ref)) == key {
                (0.95, "Our code")
            } else {
                continue;
            };
            push(sku, confidence, format!("{kind} matches {}.", sku.our_ref));
        }
    }
    let description = norm(&line.description);
    if description.chars().count() >= 4 {
        for sku in skus {
            let haystacks = [
                norm(&sku.name),
                norm(&sku.design),
                norm(&format!("{} {}", sku.design, sku.fabric)),
            ];
            let score = haystacks
                .iter()
                .map(|text| ratio(&description, text))
                .fold(0.0, f64::max);
            let confidence = if score < FLOOR {
                continue;
            } else if score >= 0.99 {
                0.88
            } else if score >= 0.86 {
                0.8
            } else {
                0.74
            };
            push(
                sku,
                confidence,
                format!("Description is similar to {}.", sku.name),
            );
        }
    }
    found.sort_by(|left, right| right.confidence.total_cmp(&left.confidence));
    let Some(top) = found.first().cloned() else {
        return (None, Vec::new());
    };
    if top.confidence >= 0.95
        && found
            .get(1)
            .is_some_and(|next| next.confidence == top.confidence)
    {
        let ambiguous = SkuMatchOut {
            confidence: 0.6,
            reason: "More than one SKU matches this code. Pick the right one.".into(),
            ..top
        };
        return (Some(ambiguous), found.into_iter().take(3).collect());
    }
    (Some(top), found.into_iter().skip(1).take(3).collect())
}

pub fn decimal_text(value: Option<Decimal>, places: u32) -> Option<String> {
    value.map(|amount| quantize(amount, places, HALF_UP).to_string())
}

fn net_unit(line: &ExtractedLine) -> Decimal {
    let qty = if line.qty.is_zero() {
        Decimal::ONE
    } else {
        line.qty
    };
    let discount = line.discount_percent.unwrap_or_default() / Decimal::ONE_HUNDRED;
    let mut price = times(line.unit_price, Decimal::ONE - discount);
    if let Some(amount) = line.discount_amount.filter(|amount| !amount.is_zero()) {
        price -= amount / qty;
    }
    quantize(price, 4, HALF_UP)
}

const CENT: Decimal = Decimal::from_parts(1, 0, 0, false, 2);
const UNIT: Decimal = Decimal::from_parts(1, 0, 0, false, 4);

fn whole_qty(qty: Decimal) -> Option<i64> {
    let whole = qty.round_dp_with_strategy(0, HALF_UP);
    if whole < Decimal::ONE || (qty - whole).abs() > UNIT {
        return None;
    }
    whole.to_i64()
}

fn within_cent(left: Decimal, right: Decimal) -> bool {
    (cents(left) - cents(right)).abs() <= CENT
}

fn line_flags(
    index: usize,
    line: &ExtractedLine,
    suggested: Option<&SkuMatchOut>,
    whole: Option<i64>,
    net: Decimal,
) -> Vec<ReviewFlag> {
    let mut flags = Vec::new();
    let label = format!("Line {}", index + 1);
    if whole.is_none() {
        flags.push(ReviewFlag::new(
            "qty_not_whole",
            format!(
                "{label}: quantity {} is not a whole number. Purchase orders need whole units.",
                line.qty
            ),
        ));
    }
    if net <= Decimal::ZERO {
        flags.push(ReviewFlag::new(
            "price_not_positive",
            format!("{label}: the price after discount is not above zero."),
        ));
    }
    let ex_vat = cents(times(net, line.qty));
    if line.qty > Decimal::ZERO {
        if let Some((rate, amount)) = line.vat_rate.zip(line.vat_amount) {
            let expected = times(ex_vat, rate);
            if !within_cent(expected, amount) {
                flags.push(ReviewFlag::new(
                    "vat_inconsistent",
                    format!(
                        "{label}: VAT is {} but {rate} of the line comes to {}.",
                        cents(amount),
                        cents(expected)
                    ),
                ));
            }
        }
        if let Some(total) = line.line_total {
            let inc_vat = cents(ex_vat + line.vat_amount.unwrap_or_default());
            if !within_cent(total, ex_vat) && !within_cent(total, inc_vat) {
                flags.push(ReviewFlag::new("line_total_mismatch", format!("{label}: the document line total {} does not match quantity times price ({ex_vat}).", cents(total))));
            }
        }
    }
    match suggested {
        None => flags.push(ReviewFlag::new(
            "unmatched_sku",
            format!("{label}: no SKU match. Create a new SKU, link one, or skip this line."),
        )),
        Some(sku) if sku.confidence < 0.9 => flags.push(ReviewFlag::new(
            "low_confidence",
            format!(
                "{label}: match to {} is only {}% confident. {}",
                sku.our_ref,
                (sku.confidence * 100.0) as i32,
                sku.reason
            ),
        )),
        _ => {}
    }
    flags
}

fn document_flags(
    extracted: &ExtractedDocument,
    computed_ex: Decimal,
    duplicate: bool,
) -> Vec<ReviewFlag> {
    let mut flags = Vec::new();
    let charges = total(extracted.charges.iter().map(|charge| charge.amount));
    let total_ex = cents(total([computed_ex, charges]));
    let total_inc = cents(total([
        computed_ex,
        charges,
        extracted.vat_total.unwrap_or_default(),
    ]));
    match extracted.total {
        None => flags.push(ReviewFlag::new("total_missing", "The document total was not read. Check the figures before saving.")),
        Some(total) if !within_cent(total, total_ex) && !within_cent(total, total_inc) => flags.push(ReviewFlag::new("totals_mismatch", format!("Totals do not add up: lines, VAT and charges come to {total_inc} but the document says {}.", cents(total)))),
        _ => {}
    }
    if extracted
        .lines
        .iter()
        .filter_map(|row| row.vat_rate)
        .collect::<HashSet<_>>()
        .len()
        > 1
    {
        flags.push(ReviewFlag::new(
            "vat_inconsistent",
            "Lines use more than one VAT rate. Check each line.",
        ));
    }
    if duplicate {
        flags.push(ReviewFlag::new(
            "duplicate_proforma",
            "This proforma number is already filed for this supplier.",
        ));
    }
    if strip(&extracted.document_number).is_empty() {
        flags.push(ReviewFlag::new(
            "number_missing",
            "The proforma number was not read. Type it in before saving.",
        ));
    }
    if extracted.document_date.is_none() {
        flags.push(ReviewFlag::new(
            "date_missing",
            "The document date was not read. Type it in before saving.",
        ));
    }
    if extracted.lines.is_empty() {
        flags.push(ReviewFlag::new(
            "no_lines",
            "No line items were read from this document.",
        ));
    }
    flags
}

pub fn review(
    extracted: ExtractedDocument,
    usage: ModelUsage,
    supplier: SupplierMatchOut,
    supplier_candidates: Vec<SupplierMatchOut>,
    skus: &[SkuRecord],
    prices: &[PriceRecord],
    duplicate: bool,
) -> ProformaReview {
    let mut computed_ex = Decimal::ZERO;
    let lines = extracted
        .lines
        .iter()
        .enumerate()
        .map(|(index, line)| {
            let net = net_unit(line);
            let whole = whole_qty(line.qty);
            if line.qty > Decimal::ZERO && net > Decimal::ZERO {
                computed_ex += cents(net * line.qty);
            }
            let (suggestion, alternatives) = match_sku(line, skus, prices, supplier.supplier_id);
            let flags = line_flags(index, line, suggestion.as_ref(), whole, net);
            ReviewedLine {
                supplier_code: nonblank(line.supplier_code.as_deref()),
                description: nonblank(Some(&line.description))
                    .unwrap_or_else(|| "Untitled line".into()),
                qty: line.qty.to_string(),
                qty_whole: whole,
                unit_price: quantize(line.unit_price, 4, HALF_UP).to_string(),
                discount_percent: decimal_text(line.discount_percent, 2),
                discount_amount: decimal_text(line.discount_amount, 2),
                net_unit_price: net.to_string(),
                vat_rate: decimal_text(line.vat_rate, 4),
                vat_amount: decimal_text(line.vat_amount, 2),
                line_total: decimal_text(line.line_total, 2),
                r#match: suggestion,
                alternatives,
                flags,
            }
        })
        .collect();
    let rounded_charges = total(extracted.charges.iter().map(|row| cents(row.amount)));
    let charges = extracted
        .charges
        .iter()
        .map(|row| ChargeOut {
            description: nonblank(Some(&row.description)).unwrap_or_else(|| "Charge".into()),
            amount: cents(row.amount).to_string(),
        })
        .collect();
    let flags = document_flags(&extracted, computed_ex, duplicate);
    ProformaReview {
        supplier,
        supplier_candidates,
        document_number: strip(&extracted.document_number).to_owned(),
        document_date: extracted.document_date,
        currency: normalize_currency(Some(&extracted.currency)),
        payment_terms: nonblank(extracted.payment_terms.as_deref()),
        deposit: nonblank(extracted.deposit.as_deref()),
        lines,
        charges,
        subtotal: decimal_text(extracted.subtotal, 2),
        vat_total: decimal_text(extracted.vat_total, 2),
        total: decimal_text(extracted.total, 2),
        computed_total: cents(total([
            computed_ex,
            rounded_charges,
            extracted.vat_total.unwrap_or_default(),
        ]))
        .to_string(),
        flags,
        usage,
    }
}

/// Supplier SKU identifiers use ASCII alphanumerics and runs of punctuation become a dash.
pub fn slug(value: &str) -> String {
    let text = value
        .split(|ch: char| !ch.is_ascii_alphanumeric())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    if text.is_empty() {
        "SKU".into()
    } else {
        text.chars()
            .take(40)
            .collect::<String>()
            .to_ascii_uppercase()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sequence_matcher_keeps_contiguous_blocks_and_tie_order() {
        assert_eq!(ratio("tide", "diet"), 0.25);
        assert_eq!(ratio("diet", "tide"), 0.5);
        assert_eq!(ratio("abc", "abx"), 2.0 / 3.0);
        assert_eq!(ratio(&"a".repeat(205), &"a".repeat(205)), 1.0);
        assert_eq!(ratio("", "abc"), 0.0);
    }
}
