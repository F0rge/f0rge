//! Review a supplier upload, then file it and create a purchase order with the confirmed values.

use std::{collections::HashSet, time::Duration};

use base64::{Engine, engine::general_purpose::STANDARD};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{
    ports::ModelAnswer, proformas, purchase_orders, sku_classification, sku_supplier_prices, skus,
    suppliers,
};
use crate::{
    domain::{
        bills::{MAX_UPLOAD_BYTES, magic_content_type, stored_extension},
        document_intake::{
            ConfirmLine, ConfirmProforma, ExtractedDocument, IntakeSkuResponse, ModelUsage,
            ProformaConfirmResponse, ProformaReview, SkuSuggestion, SuggestionInput, Upload,
            decimal_text, match_supplier, review, slug,
        },
        error::{Error, Found, Result},
        party_archive::assert_supplier_active,
        proformas::NewProforma,
        purchase_orders::{LineWrite, NewPurchaseOrder, nonblank},
        sku_changes::{NewSku, SkuChange},
        suppliers::{
            NewSupplier, normalize_currency, normalize_vat_number, require_proforma_currency,
        },
        text::strip,
    },
    infrastructure::{
        db::{
            Tx, document_intake as rows, purchase_orders as orders, skus as sku_rows,
            suppliers as supplier_rows,
        },
        pdf::intake,
    },
    state::AppState,
};

const DOCUMENT_PROMPT: &str = "You read supplier proformas and invoices for a South African furniture shop.
Return one JSON object and nothing else. Use these keys:
document_kind (proforma or invoice),
supplier: {name, vat_number, address},
document_number, document_date (YYYY-MM-DD), currency (ISO code, ZAR if rands),
po_reference (the buyer's purchase order number if printed, else null),
proforma_number (the supplier proforma number if printed, else null),
lines: [{supplier_code, description, qty, unit_price, discount_percent, discount_amount, vat_rate, vat_amount, line_total}],
charges: [{description, amount}] for shipping or other charges that are not products,
subtotal, vat_total, total, payment_terms, deposit.
Numbers are decimals. vat_rate is a fraction (0.15 for 15%). Use null when a field is not on the document.
Do not invent lines. Keep the supplier's product code separate from the description.
";
const HINT_PROMPT: &str =
    "You help a furniture shop name a new catalogue SKU from one supplier line.
Return JSON with keys name, design, fabric, category.
category is a short catalogue group such as Soft Furnishings, or null if the hint does not say.
Do not invent a price or a barcode. Keep name under 255 characters.
";
const UNREADABLE: &str =
    "Could not read this document. Try a clearer photo or a PDF with a text layer.";
const BAD_HINT: &str = "Could not apply that hint. You can still fill the SKU in yourself.";

fn content_type(file: &Upload) -> Result<&'static str> {
    if file.data.starts_with(b"%PDF") {
        return Ok("application/pdf");
    }
    if let Some(kind) = magic_content_type(&file.data) {
        return Ok(kind);
    }
    let stated = file
        .content_type
        .as_deref()
        .unwrap_or_default()
        .split(';')
        .next()
        .map_or("", strip)
        .to_lowercase();
    match stated.as_str() {
        "application/pdf" => Ok("application/pdf"),
        "image/png" => Ok("image/png"),
        "image/jpeg" | "image/jpg" => Ok("image/jpeg"),
        _ => {
            let filename = file.filename.to_lowercase();
            if filename.ends_with(".pdf") {
                Ok("application/pdf")
            } else if filename.ends_with(".png") {
                Ok("image/png")
            } else if filename.ends_with(".jpg") || filename.ends_with(".jpeg") {
                Ok("image/jpeg")
            } else {
                Err(Error::validation("Upload a PDF, JPG, or PNG."))
            }
        }
    }
}

fn data_url(kind: &str, data: &[u8]) -> String {
    format!("data:{kind};base64,{}", STANDARD.encode(data))
}

fn document_parts(file: &Upload) -> Result<Vec<Value>> {
    if file.data.is_empty() {
        return Err(Error::validation("Choose a PDF, JPG, or PNG."));
    }
    if file.data.len() > MAX_UPLOAD_BYTES {
        return Err(Error::validation("That file is larger than 8 MB."));
    }
    let kind = content_type(file)?;
    let mut parts = vec![
        json!({"type":"text", "text":"This is a supplier proforma. Extract it as JSON. If a field is not visible, use null."}),
    ];
    if kind == "application/pdf" {
        let text = intake::page_text(&file.data);
        let usable = text
            .chars()
            .filter(|ch| ch.is_alphanumeric())
            .take(80)
            .count()
            >= 80;
        if !text.is_empty() {
            parts.push(json!({"type":"text", "text":text}));
        }
        if !usable {
            let name = if file.filename.is_empty() {
                "proforma"
            } else {
                &file.filename
            };
            parts.push(json!({"type":"file", "file":{"filename":name, "file_data":data_url(kind, &file.data)}}));
        }
    } else {
        parts.push(json!({"type":"image_url", "image_url":{"url":data_url(kind, &file.data)}}));
    }
    Ok(parts)
}

fn model(state: &AppState, parts: Vec<Value>, hint: bool) -> Result<(Value, ModelUsage)> {
    let config = state.config();
    let model = if config.openrouter_document_model.is_empty() {
        &config.openrouter_model
    } else {
        &config.openrouter_document_model
    }
    .trim();
    let prompt = if hint { HINT_PROMPT } else { DOCUMENT_PROMPT };
    let request = json!({"model":model, "temperature":0, "messages":[{"role":"system","content":prompt},
        {"role":"user","content":parts}], "response_format":{"type":"json_object"}});
    let timeout = Duration::from_secs(if hint { 60 } else { 120 });
    let ModelAnswer::Body(body) = state.ports().documents.complete(&request, timeout)? else {
        return Err(Error::validation(if hint {
            BAD_HINT
        } else {
            "The document reader failed. Try again or type the document in by hand."
        }));
    };
    let content = body.pointer("/choices/0/message/content").ok_or_else(|| {
        Error::validation(if hint {
            BAD_HINT
        } else {
            "The document reader returned an empty response."
        })
    })?;
    let content = match content {
        Value::Array(parts) => {
            let mut text = String::new();
            for part in parts.iter().filter_map(|part| part.get("text")) {
                text.push_str(part.as_str().ok_or_else(|| {
                    Error::internal("Document model returned a non-text content part")
                })?);
            }
            text
        }
        Value::String(text) => text.clone(),
        // Python's string representation of an empty dictionary is valid JSON.
        Value::Object(object) if object.is_empty() => "{}".to_owned(),
        _ => return Err(Error::validation(UNREADABLE)),
    };
    let text = strip(&content);
    let text = if text.starts_with("```") {
        let text = text.split_once('\n').map_or(text, |(_, content)| content);
        text.rsplit_once("```").map_or(text, |(content, _)| content)
    } else {
        text
    };
    let parsed = serde_json::from_str::<Value>(text)
        .ok()
        .filter(Value::is_object)
        .ok_or_else(|| Error::validation(UNREADABLE))?;
    let tokens = |field: &str| {
        let value = &body["usage"][field];
        value
            .as_i64()
            .or_else(|| value.as_str().and_then(|value| value.parse().ok()))
            .unwrap_or_default()
    };
    let usage = ModelUsage {
        model: body["model"]
            .as_str()
            .filter(|text| !text.is_empty())
            .unwrap_or(model)
            .into(),
        prompt_tokens: tokens("prompt_tokens"),
        completion_tokens: tokens("completion_tokens"),
        total_tokens: tokens("total_tokens"),
    };
    tracing::info!(model = %model, prompt_tokens = usage.prompt_tokens, completion_tokens = usage.completion_tokens, "document intake model answered");
    Ok((parsed, usage))
}

pub fn extract(state: &AppState, file: &Upload) -> Result<(ExtractedDocument, ModelUsage)> {
    let (result, usage) = model(state, document_parts(file)?, false)?;
    let extracted = serde_json::from_value(result).map_err(|_| Error::validation(UNREADABLE))?;
    Ok((extracted, usage))
}

pub fn review_extraction(
    tx: &mut Tx<'_>,
    extracted: ExtractedDocument,
    usage: ModelUsage,
) -> Result<ProformaReview> {
    let vendors = rows::suppliers(tx)?;
    let skus = rows::skus(tx)?;
    let prices = rows::prices(tx)?;
    let (chosen, candidates) = match_supplier(&extracted.supplier, &vendors);
    let duplicate = match chosen.supplier_id {
        Some(id) if !strip(&extracted.document_number).is_empty() => {
            proformas::exists_for_supplier(tx, id, &extracted.document_number)?
        }
        _ => false,
    };
    Ok(review(
        extracted, usage, chosen, candidates, &skus, &prices, duplicate,
    ))
}

pub fn confirm(
    tx: &mut Tx<'_>,
    file: &Upload,
    data: &ConfirmProforma,
) -> Result<ProformaConfirmResponse> {
    if file.data.is_empty() {
        return Err(Error::validation("Choose a PDF, JPG, or PNG."));
    }
    let kind = content_type(file)?;
    let kept: Vec<_> = data.lines.iter().filter(|line| !line.skip).collect();
    if kept.is_empty() {
        return Err(Error::validation(
            "Keep at least one line on the purchase order.",
        ));
    }
    let ids: Vec<_> = kept.iter().filter_map(|line| line.sku_id).collect();
    let catalogue = skus::lock(tx, &ids)?;
    if ids.iter().collect::<HashSet<_>>().len() != ids.len() {
        return Err(Error::validation(
            "Two lines point at the same SKU. Combine them or skip one.",
        ));
    }
    for id in ids {
        let sku = catalogue
            .iter()
            .find(|sku| sku.id == id)
            .found("SKU not found")?;
        if sku.is_archived {
            return Err(Error::validation(format!(
                "Restore SKU {} before creating a purchase order",
                sku.our_ref
            )));
        }
    }
    let currency = normalize_currency(Some(&data.currency));
    let supplier_id = resolve_supplier(tx, data, &currency)?;
    if proformas::exists_for_supplier(tx, supplier_id, &data.document_number)? {
        return Err(proformas::duplicate());
    }
    let invoice_number = strip(&data.document_number);
    let filed = proformas::file(
        tx,
        NewProforma {
            supplier_id,
            invoice_number,
            invoice_date: data.document_date,
            currency: &currency,
        },
        stored_extension(kind),
        &file.data,
        true,
    )?;
    tx.checkpoint()?;
    let created = purchase_orders::create(
        tx,
        NewPurchaseOrder {
            supplier_id,
            proforma_id: Some(filed),
            supplier_ref: Some(invoice_number.into()),
            notes: data.payment_terms.clone(),
            submit_for_approval: data.submit_for_approval
                || kept.iter().any(|line| line.sku_id.is_none()),
            lines: kept
                .iter()
                .map(|line| LineWrite {
                    id: None,
                    sku_id: line.sku_id,
                    supplier_code: line.supplier_code.clone(),
                    description: Some(line.description.clone()),
                    notes: None,
                    qty: line.qty,
                    factory_unit_amount: line.unit_price,
                    factory_amount_spelling: None,
                })
                .collect(),
        },
    )?;
    for line in &kept {
        if let Some(id) = line.sku_id {
            sku_supplier_prices::record_intake_price(
                tx,
                id,
                supplier_id,
                nonblank(line.supplier_code.as_deref()),
                Some(line.unit_price),
            )?;
            tx.checkpoint()?;
        }
    }
    let snapshot = intake_snapshot(data, &currency, &kept);
    let now = tx.now();
    orders::save_intake_snapshot(tx, created.id, &snapshot, now)?;
    tx.checkpoint()?;
    Ok(ProformaConfirmResponse {
        proforma: proformas::get(tx, filed)?,
        purchase_order: purchase_orders::get(tx, created.id)?,
    })
}

fn resolve_supplier(tx: &mut Tx<'_>, data: &ConfirmProforma, currency: &str) -> Result<Uuid> {
    if let Some(id) = data.supplier_id {
        let supplier = suppliers::get(tx, id)?;
        assert_supplier_active(supplier.is_archived)?;
        require_proforma_currency(currency, Some(&supplier.default_currency))?;
        return Ok(id);
    }
    let details = data
        .create_supplier
        .as_ref()
        .ok_or_else(|| Error::validation("Choose a supplier or create a new one."))?;
    let currency = Some(
        details
            .default_currency
            .as_deref()
            .filter(|text| !text.is_empty())
            .unwrap_or(currency),
    );
    require_proforma_currency(&data.currency, currency)?;
    let supplier = suppliers::create(
        tx,
        &NewSupplier {
            name: details.name.clone(),
            default_currency: currency.map(str::to_owned),
            vat_number: normalize_vat_number(details.vat_number.as_deref()),
            address: details.address.clone(),
        },
    )?;
    tx.checkpoint()?;
    let tenant = tx.team_id()?;
    supplier_rows::by_id(tx, tenant, supplier.id)?
        .ok_or_else(|| Error::internal("Created supplier could not be reloaded"))?;
    Ok(supplier.id)
}

fn intake_snapshot(data: &ConfirmProforma, currency: &str, lines: &[&ConfirmLine]) -> Value {
    let decimal = |value: Option<Decimal>| value.map(|amount| amount.to_string());
    let lines: Vec<_> = lines
        .iter()
        .map(|line| {
            json!({"sku_id":line.sku_id,"supplier_code":line.supplier_code,
        "description":line.description,"qty":line.qty,"unit_price":line.unit_price.to_string(),
        "discount_percent":decimal(line.discount_percent),"vat_rate":decimal(line.vat_rate)})
        })
        .collect();
    let charges: Vec<_> = data
        .charges
        .iter()
        .map(|row| json!({"description":row.description,"amount":row.amount.to_string()}))
        .collect();
    json!({"source":"proforma","document_number":data.document_number, "currency":currency,
        "payment_terms":data.payment_terms,"deposit":data.deposit,"vat_total":decimal(data.vat_total),
        "total":decimal(data.total),"charges":charges,"lines":lines})
}

fn truncate(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

pub fn read_sku_hint(state: &AppState, data: &SuggestionInput) -> Result<Option<Value>> {
    let description = strip(&data.description);
    let code = data.supplier_code.as_deref().unwrap_or_default();
    let hint = strip(data.hint.as_deref().unwrap_or_default());
    if hint.is_empty() {
        return Ok(None);
    }
    let text = format!(
        "Line description: {description}\nSupplier code: {code}\nInstruction from the user: {hint}"
    );
    let (values, _) = model(state, vec![json!({"type":"text", "text":text})], true)?;
    Ok(Some(values))
}

pub fn suggest(
    tx: &mut Tx<'_>,
    data: &SuggestionInput,
    hinted: Option<Value>,
) -> Result<SkuSuggestion> {
    let description = strip(&data.description);
    let fallback = truncate(description, 255);
    let code = data.supplier_code.as_deref().unwrap_or_default();
    let source = if hinted.is_some() {
        "model"
    } else {
        "document"
    };
    let values = hinted.unwrap_or(Value::Null);
    let pick = |key: &str, default: &str| {
        let value = &values[key];
        let text = match value {
            Value::Null | Value::Bool(false) => String::new(),
            Value::Number(number) if number.as_f64() == Some(0.0) => String::new(),
            Value::String(text) => text.clone(),
            value => value.to_string(),
        };
        let text = strip(&text);
        truncate(if text.is_empty() { default } else { text }, 255)
    };
    let category = match nonblank(values["category"].as_str()) {
        Some(text) => sku_classification::category_by_name(tx, &truncate(&text, 64), None)?,
        None => None,
    };
    let base = slug(if code.is_empty() { description } else { code });
    let team = tx.team_id()?;
    let reference = unique(&base, |candidate| {
        Ok(sku_rows::by_our_ref(tx, team, candidate)?.is_some())
    })?;
    let barcode = unique(&format!("BC-{reference}"), |candidate| {
        Ok(sku_rows::by_our_barcode(tx, team, candidate)?.is_some())
    })?;
    Ok(SkuSuggestion {
        our_ref: reference,
        our_barcode: barcode,
        name: pick("name", &fallback),
        design: pick("design", &fallback),
        fabric: pick("fabric", "Unspecified"),
        supplier_ref: nonblank(Some(&truncate(strip(code), 64))),
        category_id: category.as_ref().map(|row| row.id),
        category: category.map(|row| row.name),
        cost_price: decimal_text(data.unit_price, 4),
        vat_rate: decimal_text(data.vat_rate, 4),
        source,
    })
}

fn unique(base: &str, mut exists: impl FnMut(&str) -> Result<bool>) -> Result<String> {
    let base = truncate(base, 64);
    let mut candidate = base.clone();
    for suffix in 2u64.. {
        if !exists(&candidate)? {
            return Ok(candidate);
        }
        let suffix = format!("-{suffix}");
        candidate = format!("{}{suffix}", truncate(&base, 64 - suffix.len()));
    }
    Err(Error::internal("Could not suggest a free SKU identifier"))
}

pub fn create_sku(
    tx: &mut Tx<'_>,
    data: &NewSku,
    supplier_id: Uuid,
    code: Option<&str>,
    amount: Option<Decimal>,
) -> Result<IntakeSkuResponse> {
    let supplier = suppliers::get(tx, supplier_id)?;
    assert_supplier_active(supplier.is_archived)?;
    let user = tx.user_id()?;
    let created = skus::create_and_reload(tx, data, user)?;
    skus::update_and_reload(
        tx,
        created.id,
        &SkuChange {
            preferred_supplier_id: Some(Some(supplier_id)),
            ..SkuChange::default()
        },
    )?;
    let code = code
        .filter(|code| !code.is_empty())
        .or(data.supplier_ref.as_deref());
    let price = sku_supplier_prices::record_intake_price(
        tx,
        created.id,
        supplier_id,
        nonblank(code),
        amount,
    )?;
    tx.checkpoint()?;
    Ok(IntakeSkuResponse {
        sku: skus::get(tx, created.id)?,
        supplier_price_id: price,
    })
}
