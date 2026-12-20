//! Customers, what they owe and who may change their credit.

use chrono::NaiveDate;
use rust_decimal::Decimal;
use uuid::Uuid;

use super::{
    error::{Error, Result},
    permissions::{PO_RAISE, USERS_MANAGE},
    time::Timestamp,
};
use crate::text_enum;

pub const WALK_IN_CUSTOMER_NAME: &str = "Walk-in customer";
pub const TRADE: &str = "trade";
/// One of these lets a colleague change credit fields and sell past a credit limit.
pub const CREDIT_OVERRIDE_KEYS: [&str; 2] = [USERS_MANAGE, PO_RAISE];

/// The parts of a customer that decide portal access.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomerStanding {
    pub id: Uuid,
    pub name: String,
    pub customer_type: String,
    pub is_archived: bool,
}

pub fn assert_customer_active(is_archived: bool) -> Result<()> {
    if is_archived {
        return Err(Error::validation(
            "Customer is archived. Restore this customer before creating new transactions or portal access.",
        ));
    }
    Ok(())
}

text_enum! {
    /// The old retail or trade flag. It follows the price classification.
    pub enum CustomerType: Literal { Retail = "retail", Trade = "trade" }
}

text_enum! {
    /// The catalogue price a customer pays. Only Retail sees prices including VAT.
    pub enum PriceClassification: Literal {
        Stockist = "Stockist",
        Wholesale = "Wholesale",
        Decorator = "Decorator",
        Retail = "Retail",
    }
}

impl From<CustomerType> for PriceClassification {
    fn from(customer_type: CustomerType) -> Self {
        match customer_type {
            CustomerType::Trade => Self::Wholesale,
            CustomerType::Retail => Self::Retail,
        }
    }
}

impl From<PriceClassification> for CustomerType {
    fn from(classification: PriceClassification) -> Self {
        if classification == PriceClassification::Retail {
            Self::Retail
        } else {
            Self::Trade
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Customer {
    pub id: Uuid,
    pub name: String,
    pub email: Option<String>,
    pub phone: Option<String>,
    /// Filled in by the database: see `domain::customer_match::national_phone_digits`.
    pub phone_national: Option<String>,
    pub vat_number: Option<String>,
    pub billing_address: Option<String>,
    pub customer_type: CustomerType,
    pub price_tier: String,
    pub price_classification: PriceClassification,
    pub credit_limit: Option<Decimal>,
    pub is_archived: bool,
    pub on_hold: bool,
    pub on_hold_reason: Option<String>,
    pub payment_terms_days: Option<i32>,
    pub price_list_id: Option<Uuid>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl Customer {
    pub fn is_walk_in(&self) -> bool {
        self.name == WALK_IN_CUSTOMER_NAME
    }
}

#[derive(Debug, Clone)]
pub struct NewCustomer {
    pub name: String,
    pub email: Option<String>,
    pub phone: Option<String>,
    pub vat_number: Option<String>,
    pub billing_address: Option<String>,
    pub price_classification: PriceClassification,
    pub price_tier: String,
    pub payment_terms_days: Option<i32>,
    pub price_list_id: Option<Uuid>,
}

impl NewCustomer {
    /// A customer with a name only, as `POST /customers` fills the rest.
    pub fn named(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            email: None,
            phone: None,
            vat_number: None,
            billing_address: None,
            price_classification: PriceClassification::Retail,
            price_tier: "standard".into(),
            payment_terms_days: None,
            price_list_id: None,
        }
    }
}

/// The fields an edit sends. The outer `None` leaves a field alone; `Some(None)` clears it.
#[derive(Debug, Clone, Default)]
pub struct CustomerChange {
    pub name: Option<Option<String>>,
    pub email: Option<Option<String>>,
    pub phone: Option<Option<String>>,
    pub vat_number: Option<Option<String>>,
    pub billing_address: Option<Option<String>>,
    pub customer_type: Option<Option<CustomerType>>,
    pub price_classification: Option<Option<PriceClassification>>,
    pub price_tier: Option<Option<String>>,
    pub credit_limit: Option<Option<Decimal>>,
    pub on_hold: Option<Option<bool>>,
    pub on_hold_reason: Option<Option<String>>,
    pub payment_terms_days: Option<Option<i32>>,
    pub price_list_id: Option<Option<Uuid>>,
}

impl CustomerChange {
    /// Needs `sales.customers`.
    pub fn touches_profile(&self) -> bool {
        self.name.is_some()
            || self.email.is_some()
            || self.phone.is_some()
            || self.vat_number.is_some()
            || self.billing_address.is_some()
            || self.customer_type.is_some()
            || self.price_classification.is_some()
            || self.price_tier.is_some()
            || self.payment_terms_days.is_some()
            || self.price_list_id.is_some()
    }

    /// Needs one of `CREDIT_OVERRIDE_KEYS`.
    pub fn touches_credit(&self) -> bool {
        self.credit_limit.is_some() || self.on_hold.is_some() || self.on_hold_reason.is_some()
    }

    /// Whether a new price list may be assigned is the caller's question.
    pub fn apply_profile(&self, customer: &mut Customer) -> Result<()> {
        if let Some(Some(name)) = &self.name {
            customer.name.clone_from(name);
        }
        set(&mut customer.email, &self.email);
        set(&mut customer.phone, &self.phone);
        set(&mut customer.vat_number, &self.vat_number);
        set(&mut customer.billing_address, &self.billing_address);
        // The classification wins when both are sent.
        if let Some(classification) = self.price_classification {
            let classification = classification.ok_or_else(|| required("price_classification"))?;
            customer.price_classification = classification;
            customer.customer_type = classification.into();
        } else if let Some(customer_type) = self.customer_type {
            let customer_type = customer_type.ok_or_else(|| required("customer_type"))?;
            customer.customer_type = customer_type;
            customer.price_classification = customer_type.into();
        }
        if let Some(price_tier) = &self.price_tier {
            customer.price_tier = price_tier.clone().ok_or_else(|| required("price_tier"))?;
        }
        set(&mut customer.payment_terms_days, &self.payment_terms_days);
        set(&mut customer.price_list_id, &self.price_list_id);
        Ok(())
    }

    pub fn apply_credit(&self, customer: &mut Customer) -> Result<()> {
        set(&mut customer.credit_limit, &self.credit_limit);
        if let Some(on_hold) = self.on_hold {
            customer.on_hold = on_hold.ok_or_else(|| required("on_hold"))?;
        }
        set(&mut customer.on_hold_reason, &self.on_hold_reason);
        Ok(())
    }
}

fn required(field: &str) -> Error {
    Error::validation(format!("{field} cannot be null"))
}

fn set<T: Clone>(field: &mut Option<T>, change: &Option<Option<T>>) {
    if let Some(value) = change {
        field.clone_from(value);
    }
}

/// What pickers show and price with.
#[derive(Debug, Clone, PartialEq)]
pub struct CustomerSummary {
    pub id: Uuid,
    pub name: String,
    pub email: Option<String>,
    pub phone: Option<String>,
    pub is_archived: bool,
    pub customer_type: CustomerType,
    pub price_classification: PriceClassification,
    pub price_list_id: Option<Uuid>,
    pub payment_terms_days: Option<i32>,
    pub on_hold: bool,
}

/// A customer's invoices that still owe money. Credit on one is not netted against another.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct InvoiceTotals {
    pub open_count: i64,
    pub open_zar: Decimal,
    pub overdue_count: i64,
    pub overdue_zar: Decimal,
    /// The newest issue date, whatever is owed.
    pub last_purchase_date: Option<NaiveDate>,
}

/// A customer's laybys that are open or ready.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LaybyTotals {
    pub active_count: i64,
    pub active_zar: Decimal,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DraftDocumentCounts {
    pub quotes: i64,
    pub sales_orders: i64,
}

/// A customer with their balances.
#[derive(Debug, Clone, PartialEq)]
pub struct CustomerAccount {
    pub customer: Customer,
    pub invoices: InvoiceTotals,
    pub laybys: LaybyTotals,
    /// Drafts to reprice, after an edit that changed the classification; else zero.
    pub drafts: DraftDocumentCounts,
}
