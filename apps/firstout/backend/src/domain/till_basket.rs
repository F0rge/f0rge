//! An open till basket and the contents shared with held sales.

use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::TimeDelta;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::ToSchema;
use uuid::Uuid;

use super::{
    error::Error,
    stock_reservations::{HolderKind, StockUnavailable},
    time::UtcTimestamp,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, ToSchema)]
pub struct TillBasketLine {
    pub sku_id: Uuid,
    pub qty: i32,
    pub discount_percent: Decimal,
}

impl TillBasketLine {
    pub fn key(self) -> (Uuid, i32, Decimal) {
        (self.sku_id, self.qty, self.discount_percent)
    }
}

/// Persisted JSON shape shared with Python. The quantity exception never leaves the server.
#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
pub struct StoredLine {
    #[serde(flatten)]
    pub line: TillBasketLine,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept_qty: Option<i32>,
}

#[derive(Debug, Default, Clone, Serialize)]
pub struct Cart {
    pub customer_id: Option<Uuid>,
    pub note: Option<String>,
    pub note_printed: Option<String>,
    pub note_internal: Option<String>,
    pub sales_staff_id: Option<Uuid>,
    pub quote_id: Option<Uuid>,
    pub pick_id: Option<Uuid>,
    pub linked_pick_ids: BTreeMap<Uuid, Uuid>,
    pub lines: Vec<StoredLine>,
}

impl Cart {
    pub fn kept_quantities(&self) -> HashMap<Uuid, i32> {
        self.lines
            .iter()
            .filter_map(|line| line.kept_qty.map(|qty| (line.line.sku_id, qty)))
            .collect()
    }
}

pub fn check_lines(
    lines: impl IntoIterator<Item = Uuid>,
    linked: &BTreeMap<Uuid, Uuid>,
) -> std::result::Result<(), &'static str> {
    let mut skus = HashSet::new();
    if lines.into_iter().any(|sku| !skus.insert(sku)) {
        return Err("A basket can contain each SKU only once");
    }
    if linked.keys().any(|sku| !skus.contains(sku)) {
        return Err("Linked picks must correspond to lines in the basket");
    }
    if linked.values().collect::<HashSet<_>>().len() != linked.len() {
        return Err("A pick cannot be linked to multiple lines");
    }
    Ok(())
}

#[derive(Debug, Clone)]
pub struct BasketRow {
    pub id: Uuid,
    pub location_id: Uuid,
    pub contents: Cart,
    pub version: i32,
    pub last_operation_id: Option<Uuid>,
    pub updated_at: UtcTimestamp,
    pub expires_at: Option<UtcTimestamp>,
    pub expired_at: Option<UtcTimestamp>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct TillBasket {
    pub id: Uuid,
    pub location_id: Uuid,
    pub customer_id: Option<Uuid>,
    pub note: Option<String>,
    pub note_printed: Option<String>,
    pub note_internal: Option<String>,
    pub sales_staff_id: Option<Uuid>,
    pub quote_id: Option<Uuid>,
    pub pick_id: Option<Uuid>,
    pub linked_pick_ids: BTreeMap<Uuid, Uuid>,
    pub lines: Vec<TillBasketLine>,
    pub version: i32,
    pub updated_at: UtcTimestamp,
    pub expires_at: Option<UtcTimestamp>,
    pub expired_at: Option<UtcTimestamp>,
}

impl BasketRow {
    pub fn response(&self) -> TillBasket {
        let contents = &self.contents;
        TillBasket {
            id: self.id,
            location_id: self.location_id,
            customer_id: contents.customer_id,
            note: contents.note.clone(),
            note_printed: contents.note_printed.clone(),
            note_internal: contents.note_internal.clone(),
            sales_staff_id: contents.sales_staff_id,
            quote_id: contents.quote_id,
            pick_id: contents.pick_id,
            linked_pick_ids: contents.linked_pick_ids.clone(),
            lines: contents.lines.iter().map(|line| line.line).collect(),
            version: self.version,
            updated_at: self.updated_at,
            expires_at: self.expires_at,
            expired_at: self.expired_at,
        }
    }

    pub fn due(&self, now: UtcTimestamp) -> Option<UtcTimestamp> {
        self.expires_at
            .filter(|expires| !self.contents.lines.is_empty() && *expires <= now)
    }

    pub fn conflict(&self, code: &str, message: impl Into<String>) -> Error {
        Error::conflict(json!({"code": code, "message": message.into(), "basket": self.response()}))
    }

    pub fn changed(&self) -> Error {
        self.conflict(
            "basket_changed",
            "The basket changed. Review it before continuing.",
        )
    }

    pub fn assert_matches(
        &self,
        lines: impl IntoIterator<Item = TillBasketLine>,
        version: Option<i32>,
    ) -> super::error::Result<()> {
        let mut given: Vec<_> = lines.into_iter().map(TillBasketLine::key).collect();
        let mut stored: Vec<_> = self
            .contents
            .lines
            .iter()
            .map(|line| line.line.key())
            .collect();
        given.sort_unstable();
        stored.sort_unstable();
        if version.is_some_and(|version| self.version != version) || given != stored {
            Err(self.changed())
        } else {
            Ok(())
        }
    }

    pub fn stock_conflict(&self, blocked: StockUnavailable) -> Error {
        let mut message = format!("Only {} available.", blocked.available);
        if let Some(other) = &blocked.blocking {
            let kind = match other.holder_kind {
                HolderKind::Basket => "in an open sale",
                HolderKind::HeldSale => "in a held sale",
                HolderKind::Invoice => "for an invoice",
            };
            message.push_str(&format!(" Reserved {kind} at {}.", other.location_name));
        }
        Error::conflict(json!({
            "code": "stock_reserved",
            "message": message,
            "basket": self.response(),
            "sku_id": blocked.sku_id,
            "available": blocked.available,
            "blocking": blocked.blocking,
        }))
    }
}

/// A request that found its basket expired rolls back before the expiry is persisted.
#[derive(Debug, thiserror::Error)]
#[error("The till basket expired")]
pub struct BasketExpired {
    pub id: Uuid,
    pub expires_at: UtcTimestamp,
}

pub fn shop_clock(moment: UtcTimestamp) -> String {
    (moment.0 + TimeDelta::hours(2)).format("%H:%M").to_string()
}
