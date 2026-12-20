//! One business's settings row, and what a missing row means.

use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::Value;
use uuid::Uuid;

use super::{
    error::{Error, Result},
    time::UtcTimestamp,
};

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

impl TeamSettings {
    /// The locations to pick from first. Empty: the warehouses, then the showrooms.
    pub fn pick_priority_ids(&self) -> Result<Vec<Uuid>> {
        let ids = Option::<Vec<Uuid>>::deserialize(&self.pick_priority);
        Ok(ids.map_err(Error::internal)?.unwrap_or_default())
    }

    /// VAT and currency as South African books need them.
    pub fn has_default_books(&self) -> bool {
        self.vat_rate == DEFAULT_VAT_RATE && self.home_currency == DEFAULT_HOME_CURRENCY
    }
}

/// What a PATCH sends. The outer `None` is a field left out, the inner one an explicit `null`.
/// `null` clears the optional fields and changes nothing in the others.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SettingsChange {
    pub financial_year_start_month: Option<Option<i32>>,
    pub label_width_mm: Option<Option<i32>>,
    pub label_height_mm: Option<Option<i32>>,
    pub label_show_name: Option<Option<bool>>,
    pub label_show_reference: Option<Option<bool>>,
    pub label_show_barcode: Option<Option<bool>>,
    pub label_show_logo: Option<Option<bool>>,
    pub vat_rate: Option<Option<Decimal>>,
    pub home_currency: Option<Option<String>>,
    pub always_prefer_warehouse: Option<Option<bool>>,
    pub pick_priority: Option<Option<Vec<Uuid>>>,
    pub legal_name: Option<Option<String>>,
    pub trading_name: Option<Option<String>>,
    pub address: Option<Option<String>>,
    pub vat_number: Option<Option<String>>,
    pub cipc_number: Option<Option<String>>,
    pub bank_name: Option<Option<String>>,
    pub bank_account: Option<Option<String>>,
    pub bank_branch_code: Option<Option<String>>,
    pub payment_terms_days: Option<Option<i32>>,
    pub default_receive_location_id: Option<Option<Uuid>>,
    pub default_till_location_id: Option<Option<Uuid>>,
    pub max_till_discount_percent: Option<Option<Decimal>>,
    pub po_approval_threshold_zar: Option<Option<Decimal>>,
    /// Refused whatever it holds: Clerk decides how long a session lives.
    pub session_ttl_hours: Option<Option<i32>>,
    pub till_hold_hours: Option<Option<i32>>,
    pub document_sequences: Option<Option<Vec<SequenceChange>>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SequenceChange {
    pub doc_type: String,
    pub prefix: Option<String>,
    pub padding: Option<i32>,
}

impl SettingsChange {
    /// Applies everything that needs no other record: not the default locations and the
    /// document numbers.
    pub fn apply(&self, settings: &mut TeamSettings) -> Result<()> {
        if *self == Self::default() {
            return Err(Error::validation("No settings fields to update"));
        }
        if self.session_ttl_hours.is_some() {
            return Err(Error::validation(
                "Clerk manages session lifetime; this legacy setting is read-only",
            ));
        }
        fn set<T: Clone>(field: &mut T, sent: &Option<Option<T>>) {
            if let Some(Some(value)) = sent {
                field.clone_from(value);
            }
        }
        fn set_or_clear<T: Clone>(field: &mut Option<T>, sent: &Option<Option<T>>) {
            if let Some(value) = sent {
                field.clone_from(value);
            }
        }
        if let Some(Some(rate)) = self.vat_rate
            && (rate <= Decimal::ZERO || rate > Decimal::ONE)
        {
            return Err(Error::validation("vat_rate must be between 0 and 1"));
        }
        set(&mut settings.label_width_mm, &self.label_width_mm);
        set(&mut settings.label_height_mm, &self.label_height_mm);
        set(&mut settings.label_show_name, &self.label_show_name);
        set(
            &mut settings.label_show_reference,
            &self.label_show_reference,
        );
        set(&mut settings.label_show_barcode, &self.label_show_barcode);
        set(&mut settings.label_show_logo, &self.label_show_logo);
        set(
            &mut settings.financial_year_start_month,
            &self.financial_year_start_month,
        );
        set(&mut settings.vat_rate, &self.vat_rate);
        if let Some(Some(currency)) = &self.home_currency {
            settings.home_currency = currency.to_uppercase();
        }
        set(
            &mut settings.always_prefer_warehouse,
            &self.always_prefer_warehouse,
        );
        if let Some(Some(ids)) = &self.pick_priority {
            settings.pick_priority = serde_json::json!(ids);
        }
        set(&mut settings.legal_name, &self.legal_name);
        set_or_clear(&mut settings.trading_name, &self.trading_name);
        set(&mut settings.address, &self.address);
        set(&mut settings.vat_number, &self.vat_number);
        set_or_clear(&mut settings.cipc_number, &self.cipc_number);
        set_or_clear(&mut settings.bank_name, &self.bank_name);
        set_or_clear(&mut settings.bank_account, &self.bank_account);
        set_or_clear(&mut settings.bank_branch_code, &self.bank_branch_code);
        set(&mut settings.payment_terms_days, &self.payment_terms_days);
        set_or_clear(
            &mut settings.max_till_discount_percent,
            &self.max_till_discount_percent,
        );
        set_or_clear(
            &mut settings.po_approval_threshold_zar,
            &self.po_approval_threshold_zar,
        );
        set(&mut settings.till_hold_hours, &self.till_hold_hours);
        Ok(())
    }
}
