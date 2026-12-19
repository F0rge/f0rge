//! Draft quotes and sales orders as the reprice sees them.

use rust_decimal::Decimal;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq)]
pub struct DraftLine {
    pub id: Uuid,
    pub sku_id: Uuid,
    pub quantity: i32,
    pub unit_ex_vat: Decimal,
    /// `None`: from before discounts were kept, so the unit is already net.
    pub discount_percent: Option<Decimal>,
    pub price_warning: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DraftDocument {
    pub id: Uuid,
    pub subtotal_ex_vat: Decimal,
    pub vat_amount: Decimal,
    pub total_inc_vat: Decimal,
    /// The rate the draft was made at. It stays.
    pub vat_rate: Decimal,
    pub prices_include_vat: bool,
    pub lines: Vec<DraftLine>,
}

impl DraftDocument {
    /// What a reprice may change besides the lines.
    pub fn totals(&self) -> (Decimal, Decimal, Decimal, bool) {
        (
            self.subtotal_ex_vat,
            self.vat_amount,
            self.total_inc_vat,
            self.prices_include_vat,
        )
    }
}
