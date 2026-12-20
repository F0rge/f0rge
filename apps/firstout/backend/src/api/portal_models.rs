//! Request and response models of the trade portal. Lane i-orders writes its routes.

use crate::domain::text::strip;
use rust_decimal::Decimal;
use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use super::input::{Email, Fault, gt, max_length, min_length};
use crate::input;

input! {
    pub struct PortalLoginRequest {
        pub email: String;
        pub password: String;
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PortalLoginResponse {
    pub email: String,
    pub customer_name: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PortalMeResponse {
    pub id: Uuid,
    pub email: String,
    pub customer_id: Uuid,
    pub customer_name: String,
    pub price_tier: String,
    pub access_id: Option<Uuid>,
    pub organisation_id: Option<Uuid>,
}

fn address(value: String) -> Result<String, Fault> {
    let cleaned = strip(&value).to_lowercase();
    if cleaned.contains('@') {
        Ok(cleaned)
    } else {
        Err(Fault::value_error("email must contain @"))
    }
}

input! {
    pub struct PortalUserCreate {
        pub email: String, [address];
        pub password: String, [min_length(8)];
    }
}

input! {
    #[derive(Debug)]
    pub struct PortalInvitationCreate {
        pub email: Email;
    }
    strict
}

input! {
    pub struct PortalInvitationAccept {
        pub token: String, [min_length(32), max_length(256)];
    }
    strict
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PortalCatalogueItem {
    pub id: Uuid,
    pub our_ref: String,
    pub name: String,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub unit_ex_vat: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub unit_inc_vat: Decimal,
    /// A line's quantity is a multiple of this and at least `min_sell_qty`.
    pub sell_multiple: i32,
    pub min_sell_qty: i32,
}

input! {
    #[derive(Debug)]
    pub struct PortalOrderLineCreate {
        pub sku_id: Uuid;
        pub qty: i32, [gt(0)];
        pub notes: Option<String> = None;
    }
}

input! {
    #[derive(Debug)]
    pub struct PortalOrderCreate {
        pub lines: Vec<PortalOrderLineCreate>, [min_length(1)];
        pub notes: Option<String> = None;
    }
}
