//! The catalogue import's two CSV layouts and their row-level diagnostics.

use std::collections::{BTreeMap, HashMap, HashSet};

use rust_decimal::Decimal;
use serde::Serialize;
use serde_json::Value;
use utoipa::ToSchema;

use super::{
    csv_reader,
    error::{Error, Kind, Result},
    quantity::parse_exact_quantity,
    vat::validate_non_negative_price,
};

type Columns = BTreeMap<String, String>;

const INVENTORY: &[(&str, &[&str])] = &[
    (
        "our_ref",
        &["sku", "itemcode", "item code", "our ref", "product code"],
    ),
    ("name", &["name", "product name", "description"]),
    ("category", &["category", "cat"]),
    (
        "sub_category",
        &[
            "sub category",
            "sub-category",
            "subcategory",
            "sub_category",
        ],
    ),
    (
        "retail_inc_vat",
        &[
            "retail price",
            "price",
            "pricezar",
            "retail",
            "retail price zar",
        ],
    ),
    ("barcode", &["barcode", "ean", "upc", "our barcode"]),
    ("cost_zar", &["cost", "cost price", "landed cost"]),
    ("carton_count", &["carton count", "cartons", "carton_count"]),
];
const SOH: &[(&str, &[&str])] = &[
    ("our_ref", &["sku", "itemcode", "item code", "our ref"]),
    ("location", &["location", "location name", "warehouse"]),
    ("qty", &["qty", "quantity", "on hand", "soh"]),
    ("unit_cost_zar", &["unit cost", "cost"]),
];

crate::text_enum! {
    pub enum ImportFile: Literal { Inventory = "inventory", Soh = "soh" }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CatalogueImportRowError {
    #[schema(inline)]
    pub file: ImportFile,
    pub row: usize,
    pub message: String,
}

impl CatalogueImportRowError {
    pub fn new(file: ImportFile, row: usize, message: impl Into<String>) -> Self {
        Self {
            file,
            row,
            message: message.into(),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CatalogueImportFilePreview {
    pub headers: Vec<String>,
    pub suggested_map: BTreeMap<String, String>,
    pub applied_map: BTreeMap<String, String>,
    pub sample_row: BTreeMap<String, String>,
    pub row_count: usize,
    pub create_count: usize,
    pub update_count: usize,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CatalogueImportSohPreview {
    pub headers: Vec<String>,
    pub suggested_map: BTreeMap<String, String>,
    pub applied_map: BTreeMap<String, String>,
    pub sample_row: BTreeMap<String, String>,
    pub row_count: usize,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CatalogueImportPreviewResponse {
    pub ok: bool,
    pub errors: Vec<CatalogueImportRowError>,
    pub inventory: CatalogueImportFilePreview,
    pub soh: Option<CatalogueImportSohPreview>,
}

#[derive(Debug, Default, Serialize, ToSchema)]
pub struct CatalogueImportCommitResponse {
    pub created_skus: usize,
    pub updated_skus: usize,
    pub soh_rows: usize,
}

pub struct ImportUpload {
    pub inventory: Vec<u8>,
    pub soh: Option<Vec<u8>>,
    pub inventory_map: Option<String>,
    pub soh_map: Option<String>,
}

pub struct Parsed<T> {
    pub preview: CatalogueImportSohPreview,
    pub rows: Vec<T>,
    pub errors: Vec<CatalogueImportRowError>,
}

pub struct InventoryRow {
    pub number: usize,
    pub our_ref: Option<String>,
    pub name: Option<String>,
    pub category: Option<String>,
    pub sub_category: Option<String>,
    pub retail_inc_vat: Option<Decimal>,
    pub barcode: Option<String>,
    pub cost_zar: Option<Decimal>,
    pub carton_count: Option<String>,
    pub valid: bool,
}

pub struct SohRow {
    pub number: usize,
    pub our_ref: Option<String>,
    pub location: Option<String>,
    pub qty: Option<Decimal>,
    pub unit_cost_zar: Option<Decimal>,
}

fn normalized(header: &str) -> String {
    let mut previous_space = false;
    header
        .trim()
        .to_lowercase()
        .chars()
        .filter_map(|ch| {
            if ch == '_' || ch.is_whitespace() {
                if std::mem::replace(&mut previous_space, true) {
                    return None;
                }
                Some(' ')
            } else {
                previous_space = false;
                Some(ch)
            }
        })
        .collect()
}

fn column_maps(
    headers: &[String],
    file: ImportFile,
    raw: Option<&str>,
) -> Result<(Columns, Columns, Vec<CatalogueImportRowError>)> {
    let (aliases, required) = match file {
        ImportFile::Inventory => (
            INVENTORY,
            &["our_ref", "name", "category", "retail_inc_vat"][..],
        ),
        ImportFile::Soh => (SOH, &["our_ref", "location", "qty"][..]),
    };
    let mut suggested = Columns::new();
    let mut used = HashSet::new();
    for (field, alternatives) in aliases {
        for alias in std::iter::once(field).chain(alternatives.iter()) {
            let key = normalized(alias);
            let found = headers.iter().find(|header| normalized(header) == key);
            if let Some(header) = found.filter(|header| used.insert(*header)) {
                suggested.insert((*field).into(), header.clone());
                break;
            }
        }
    }

    let mut errors = Vec::new();
    let applied = if let Some(text) = raw.filter(|text| !text.trim().is_empty()) {
        let map = serde_json::from_str::<Value>(text)
            .ok()
            .and_then(|value| match value {
                Value::Object(map) => Some(map),
                _ => None,
            })
            .ok_or_else(|| Error::validation("Invalid column map JSON"))?;
        let mut applied = Columns::new();
        for (field, header) in map {
            let Some(name) = header
                .as_str()
                .map(str::trim)
                .filter(|name| !name.is_empty())
            else {
                continue;
            };
            if !aliases.iter().any(|(allowed, _)| *allowed == field) {
                continue;
            }
            let key = normalized(name);
            let matched = headers
                .iter()
                .rev()
                .find(|header| !header.trim().is_empty() && normalized(header) == key);
            if matched.is_none() {
                errors.push(CatalogueImportRowError::new(
                    file,
                    1,
                    format!("Column '{name}' not found for {field}"),
                ));
            }
            applied.insert(field, matched.map_or_else(|| name.into(), String::clone));
        }
        applied
    } else {
        suggested.clone()
    };
    for field in required {
        if !applied.contains_key(*field) {
            let label = if *field == "category" {
                "Category"
            } else {
                field
            };
            errors.push(CatalogueImportRowError::new(
                file,
                1,
                format!("{label} column is required"),
            ));
        }
    }
    Ok((suggested, applied, errors))
}

fn parse<T>(
    content: &[u8],
    raw_map: Option<&str>,
    file: ImportFile,
    row: impl Fn(&mut CsvRow<'_>) -> Result<T>,
) -> Result<Parsed<T>> {
    if content.iter().all(u8::is_ascii_whitespace) {
        return Err(Error::validation("CSV file is empty"));
    }
    let text =
        csv_reader::decode(content).ok_or_else(|| Error::validation("CSV file is unreadable"))?;
    let mut records = csv_reader::rows(text)?.into_iter();
    let headers = records
        .next()
        .filter(|headers| !csv_reader::is_blank(headers))
        .ok_or_else(|| Error::validation("CSV file is empty"))?;
    let records = records
        .enumerate()
        .filter(|(_, row)| !csv_reader::is_blank(row));
    let mut records = records.peekable();
    let sample = &records
        .peek()
        .ok_or_else(|| Error::validation("CSV contains no data rows"))?
        .1;
    let sample_row = headers
        .iter()
        .enumerate()
        .map(|(index, name)| {
            (
                name.clone(),
                sample.get(index).map_or("", |text| text.trim()).into(),
            )
        })
        .collect();
    let (suggested_map, applied_map, mut errors) = column_maps(&headers, file, raw_map)?;
    let positions: HashMap<_, _> = applied_map
        .iter()
        .filter_map(|(name, mapped)| {
            let key = normalized(mapped);
            headers
                .iter()
                .position(|header| normalized(header) == key)
                .map(|pos| (name.as_str(), pos))
        })
        .collect();
    let rows = records
        .map(|(index, cells)| {
            row(&mut CsvRow {
                number: index + 2,
                file,
                positions: &positions,
                applied: &applied_map,
                cells: &cells,
                errors: &mut errors,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let preview = CatalogueImportSohPreview {
        headers,
        suggested_map,
        applied_map,
        sample_row,
        row_count: rows.len(),
    };
    Ok(Parsed {
        preview,
        rows,
        errors,
    })
}

struct CsvRow<'a> {
    number: usize,
    file: ImportFile,
    positions: &'a HashMap<&'a str, usize>,
    applied: &'a Columns,
    cells: &'a [String],
    errors: &'a mut Vec<CatalogueImportRowError>,
}

impl CsvRow<'_> {
    fn error(&mut self, message: impl Into<String>) {
        self.errors.push(CatalogueImportRowError::new(
            self.file,
            self.number,
            message,
        ));
    }

    fn cell(&mut self, field: &str, required: bool) -> Option<String> {
        let value = self
            .positions
            .get(field)
            .and_then(|&position| self.cells.get(position))
            .map(|cell| cell.trim())
            .filter(|value| !value.is_empty());
        if value.is_none() && required && self.applied.contains_key(field) {
            let label = if field == "category" {
                "Category"
            } else {
                field
            };
            self.error(format!("{label} is required"));
        }
        value.map(str::to_owned)
    }

    fn category(&mut self, field: &str, label: &str, required: bool) -> Option<String> {
        let value = self.cell(field, required);
        if value.as_ref().is_some_and(|text| text.chars().count() > 64) {
            self.error(format!("{label} must be 64 characters or fewer"));
        }
        value
    }

    fn checked<T>(&mut self, value: Result<T>) -> Result<Option<T>> {
        match value {
            Ok(value) => Ok(Some(value)),
            Err(error) if error.is(Kind::Validation) => {
                self.error(error.to_string());
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }

    fn money(&mut self, field: &str, required: bool) -> Result<Option<Decimal>> {
        let Some(value) = self.cell(field, required) else {
            return Ok(None);
        };
        let cleaned = value.replace([' ', ','], "");
        let amount = Decimal::from_str_exact(&cleaned)
            .or_else(|_| Decimal::from_scientific(&cleaned))
            .map_err(|_| Error::validation(format!("Invalid {field}: {value}")))
            .and_then(|amount| {
                validate_non_negative_price(amount, field)?;
                Ok(amount)
            });
        self.checked(amount)
    }

    fn cartons(&mut self) -> Option<String> {
        if !self.applied.contains_key("carton_count") {
            return None;
        }
        let value = self
            .cell("carton_count", false)
            .unwrap_or_else(|| "1".into());
        if !value.starts_with(|ch| matches!(ch, '1'..='9'))
            || !value.bytes().all(|ch| ch.is_ascii_digit())
        {
            self.error(format!("carton_count must be an integer ≥ 1: {value}"));
            return None;
        }
        Some(value)
    }
}

pub fn parse_inventory(content: &[u8], map: Option<&str>) -> Result<Parsed<InventoryRow>> {
    parse(content, map, ImportFile::Inventory, |row| {
        let before = row.errors.len();
        Ok(InventoryRow {
            number: row.number,
            our_ref: row.cell("our_ref", true),
            name: row.cell("name", true),
            category: row.category("category", "Category", true),
            sub_category: row.category("sub_category", "Sub-category", false),
            retail_inc_vat: row.money("retail_inc_vat", true)?,
            barcode: row.cell("barcode", false),
            cost_zar: row.money("cost_zar", false)?,
            carton_count: row.cartons(),
            valid: row.errors.len() == before,
        })
    })
}

pub fn parse_soh(content: &[u8], map: Option<&str>) -> Result<Parsed<SohRow>> {
    parse(content, map, ImportFile::Soh, |row| {
        let (our_ref, location) = (row.cell("our_ref", true), row.cell("location", true));
        let qty = row
            .cell("qty", true)
            .map(|text| {
                let qty = parse_exact_quantity(&text).and_then(|qty| {
                    if qty < Decimal::ZERO {
                        return Err(Error::validation("qty must be nonnegative"));
                    }
                    Ok(qty)
                });
                row.checked(qty)
            })
            .transpose()?
            .flatten();
        Ok(SohRow {
            number: row.number,
            our_ref,
            location,
            qty,
            unit_cost_zar: row.money("unit_cost_zar", false)?,
        })
    })
}
