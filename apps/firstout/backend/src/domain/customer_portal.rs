use rust_decimal::Decimal;
use uuid::Uuid;

pub struct PortalCustomer {
    pub id: Uuid,
    pub email: String,
    pub customer_id: Uuid,
    pub customer_name: String,
    pub price_tier: String,
    pub access_id: Uuid,
    pub organisation_id: Uuid,
}

pub struct CataloguePrice {
    pub id: Uuid,
    pub our_ref: String,
    pub name: String,
    pub unit_ex_vat: Decimal,
    pub unit_inc_vat: Decimal,
    pub sell_multiple: i32,
    pub min_sell_qty: i32,
}
