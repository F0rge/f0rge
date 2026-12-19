//! The catalogue import's two CSV layouts and their row-level diagnostics.

use std::collections::{BTreeMap, HashMap, HashSet};

use rust_decimal::Decimal;
use serde::Serialize;
use serde_json::Value;
use utoipa::ToSchema;

use super::{
    csv_reader,
    error::{Error, Kind, Result},
    quantity::{self, parse_exact_quantity},
    text::{is_space, strip},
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
    #[schema(value_type = i64)]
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
    #[schema(value_type = i64)]
    pub row_count: usize,
    #[schema(value_type = i64, default = 0)]
    pub create_count: usize,
    #[schema(value_type = i64, default = 0)]
    pub update_count: usize,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CatalogueImportSohPreview {
    pub headers: Vec<String>,
    pub suggested_map: BTreeMap<String, String>,
    pub applied_map: BTreeMap<String, String>,
    pub sample_row: BTreeMap<String, String>,
    #[schema(value_type = i64)]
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
    #[schema(value_type = i64)]
    pub created_skus: usize,
    #[schema(value_type = i64)]
    pub updated_skus: usize,
    #[schema(value_type = i64)]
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
    strip(header)
        .to_lowercase()
        .chars()
        .filter_map(|ch| {
            if ch == '_' || is_space(ch) {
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
    let applied = if let Some(text) = raw.filter(|text| !strip(text).is_empty()) {
        let map = serde_json::from_str::<Value>(text)
            .ok()
            .and_then(|value| match value {
                Value::Object(map) => Some(map),
                _ => None,
            })
            .ok_or_else(|| Error::validation("Invalid column map JSON"))?;
        let mut applied = Columns::new();
        for (field, header) in map {
            let Some(name) = header.as_str().map(strip).filter(|name| !name.is_empty()) else {
                continue;
            };
            if !aliases.iter().any(|(allowed, _)| *allowed == field) {
                continue;
            }
            let key = normalized(name);
            let matched = headers
                .iter()
                .rev()
                .find(|header| !strip(header).is_empty() && normalized(header) == key);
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
                sample.get(index).map_or("", |text| strip(text)).into(),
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

// CPython 3.11 uses Unicode 14 decimal digits. Each block contains 0 through 9.
// These are the non-ASCII characters for which unicodedata.decimal returns zero.
const DECIMAL_ZEROES: &[u32] = &[
    0x660, 0x6F0, 0x7C0, 0x966, 0x9E6, 0xA66, 0xAE6, 0xB66, 0xBE6, 0xC66, 0xCE6, 0xD66, 0xDE6,
    0xE50, 0xED0, 0xF20, 0x1040, 0x1090, 0x17E0, 0x1810, 0x1946, 0x19D0, 0x1A80, 0x1A90, 0x1B50,
    0x1BB0, 0x1C40, 0x1C50, 0xA620, 0xA8D0, 0xA900, 0xA9D0, 0xA9F0, 0xAA50, 0xABF0, 0xFF10,
    0x104A0, 0x10D30, 0x11066, 0x110F0, 0x11136, 0x111D0, 0x112F0, 0x11450, 0x114D0, 0x11650,
    0x116C0, 0x11730, 0x118E0, 0x11950, 0x11C50, 0x11D50, 0x11DA0, 0x16A60, 0x16AC0, 0x16B50,
    0x1D7CE, 0x1D7D8, 0x1D7E2, 0x1D7EC, 0x1D7F6, 0x1E140, 0x1E2F0, 0x1E950, 0x1FBF0,
];

/// Python trims before removing underscores. An internal space remains
/// invalid even if removing an underscore would put it at the edge.
pub(crate) fn decimal_input(text: &str) -> Option<String> {
    let text = strip(text);
    if text.contains(is_space) {
        return None;
    }
    Some(
        text.chars()
            .filter(|&ch| ch != '_')
            .map(|ch| ascii_digit(ch).unwrap_or(ch))
            .collect(),
    )
}

fn ascii_digit(ch: char) -> Option<char> {
    if ch.is_ascii_digit() {
        return Some(ch);
    }
    let code = u32::from(ch);
    let at = DECIMAL_ZEROES.partition_point(|zero| *zero <= code);
    let offset = code - DECIMAL_ZEROES.get(at.checked_sub(1)?)?;
    (offset < 10).then(|| char::from(b'0' + offset as u8))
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
            .map(|cell| strip(cell))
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
        let amount = decimal_input(&value.replace([' ', ','], ""))
            .and_then(|cleaned| {
                Decimal::from_str_exact(&cleaned)
                    .or_else(|_| Decimal::from_scientific(&cleaned))
                    .ok()
            })
            .ok_or_else(|| Error::validation(format!("Invalid {field}: {value}")))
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
        let digits = value
            .starts_with(|ch| matches!(ch, '1'..='9'))
            .then(|| value.chars().map(ascii_digit).collect::<Option<String>>())
            .flatten();
        if digits.is_none() {
            self.error(format!("carton_count must be an integer ≥ 1: {value}"));
        }
        digits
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
                let qty = decimal_input(&text)
                    .ok_or_else(quantity::not_exact)
                    .and_then(|text| parse_exact_quantity(&text))
                    .and_then(|qty| {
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
