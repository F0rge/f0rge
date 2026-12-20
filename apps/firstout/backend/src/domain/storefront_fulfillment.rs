use crate::domain::text_enum::TextEnum;
use serde::Serialize;
use serde_json::Value;
use uuid::Uuid;

use crate::text_enum;

use super::{
    deliveries::DeliveryStatus,
    error::{Error, Result},
    time::Timestamp,
};

text_enum! {
    pub enum FulfillmentType: Literal { Delivery = "delivery", Collection = "collection" }
}

text_enum! {
    pub enum FulfillmentStatus: Literal {
        Confirmed = "confirmed",
        ReadyForCollection = "ready_for_collection",
        Collected = "collected",
        ReadyForDelivery = "ready_for_delivery",
        OutForDelivery = "out_for_delivery",
        Delivered = "delivered",
        Cancelled = "cancelled",
    }
}

impl FulfillmentType {
    pub fn from_payload(payload: &Value) -> Option<Self> {
        match payload["fulfillment"]["type"].as_str()? {
            "delivery" => Some(Self::Delivery),
            "collection" => Some(Self::Collection),
            _ => None,
        }
    }
}

impl FulfillmentStatus {
    pub fn for_delivery(status: DeliveryStatus) -> Option<Self> {
        match status {
            DeliveryStatus::Packed => Some(Self::ReadyForDelivery),
            DeliveryStatus::Loaded => Some(Self::OutForDelivery),
            DeliveryStatus::Delivered => Some(Self::Delivered),
            _ => None,
        }
    }

    pub fn delivery_rank(value: &str) -> i32 {
        match value {
            "confirmed" => 0,
            "ready_for_delivery" => 1,
            "out_for_delivery" => 2,
            "delivered" => 3,
            _ => -1,
        }
    }

    pub fn transition(self, kind: FulfillmentType, from: &str) -> Result<bool> {
        if self.as_str() == from {
            return Ok(false);
        }
        let allowed = match (kind, from) {
            (FulfillmentType::Collection, "confirmed") => {
                matches!(self, Self::ReadyForCollection | Self::Cancelled)
            }
            (FulfillmentType::Collection, "ready_for_collection") => self == Self::Collected,
            (FulfillmentType::Delivery, "confirmed") => matches!(
                self,
                Self::ReadyForDelivery | Self::OutForDelivery | Self::Delivered | Self::Cancelled
            ),
            (FulfillmentType::Delivery, "ready_for_delivery") => {
                matches!(self, Self::OutForDelivery | Self::Delivered)
            }
            (FulfillmentType::Delivery, "out_for_delivery") => self == Self::Delivered,
            _ => false,
        };
        if !allowed {
            return Err(Error::conflict(
                "Storefront fulfilment status cannot move backwards or skip a step",
            ));
        }
        Ok(true)
    }
}

#[derive(Debug, Serialize)]
pub struct FulfillmentEvent {
    pub id: Uuid,
    pub company_id: Uuid,
    pub handoff_id: Uuid,
    pub external_order_id: String,
    pub revision: i32,
    pub fulfillment_type: FulfillmentType,
    pub status: FulfillmentStatus,
    pub fulfillment_promise: Option<Value>,
    pub occurred_at: Timestamp,
    pub acknowledged_at: Option<Timestamp>,
}
