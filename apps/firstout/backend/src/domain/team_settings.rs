//! One business's settings row, and what a missing row means.

use rust_decimal::Decimal;
use serde_json::Value;
use uuid::Uuid;

use super::time::UtcTimestamp;

/// 15%.
pub const DEFAULT_VAT_RATE: Decimal = Decimal::from_parts(15, 0, 0, false, 2);
pub const DEFAULT_HOME_CURRENCY: &str = "ZAR";
pub const DEFAULT_LEGAL_NAME: &str = "Firstout";
pub const DEFAULT_ADDRESS: &str = "Kramerville, Johannesburg, South Africa";
pub const DEFAULT_VAT_NUMBER: &str = "4123456789";
pub const DEFAULT_PAYMENT_TERMS_DAYS: i32 = 30;
pub const DEFAULT_SESSION_TTL_HOURS: i32 = 12;
pub const DEFAULT_TILL_HOLD_HOURS: i32 = 3;

#[derive(Debug, Clone, PartialEq)]
pub struct TeamSettings {
    pub id: Uuid,
    pub team_id: Uuid,
    pub label_width_mm: i32,
    pub label_height_mm: i32,
    pub label_show_name: bool,
    pub label_show_reference: bool,
    pub label_show_barcode: bool,
    pub label_show_logo: bool,
    pub financial_year_start_month: i32,
    pub vat_rate: Decimal,
    pub home_currency: String,
    pub always_prefer_warehouse: bool,
    /// Location IDs in order of preference.
    pub pick_priority: Value,
    pub legal_name: String,
    pub trading_name: Option<String>,
    pub address: String,
    pub vat_number: String,
    pub cipc_number: Option<String>,
    pub bank_name: Option<String>,
    pub bank_account: Option<String>,
    pub bank_branch_code: Option<String>,
    pub payment_terms_days: i32,
    pub default_receive_location_id: Option<Uuid>,
    pub default_till_location_id: Option<Uuid>,
    pub logo_storage_key: Option<String>,
    /// A `DocumentTemplate`; `None` prints the default.
    pub document_template: Option<Value>,
    pub max_till_discount_percent: Option<Decimal>,
    pub po_approval_threshold_zar: Option<Decimal>,
    pub session_ttl_hours: i32,
    pub till_hold_hours: i32,
    pub created_at: UtcTimestamp,
    pub updated_at: UtcTimestamp,
}
