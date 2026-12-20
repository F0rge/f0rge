use crate::domain::text_enum::TextEnum;
use uuid::Uuid;

use crate::{
    application::Tx,
    domain::{
        deliveries::DeliveryStatus,
        error::{Error, Result},
        sales_orders::CommerceOrder,
        storefront_fulfillment::{FulfillmentEvent, FulfillmentStatus, FulfillmentType},
    },
    infrastructure::db::{sales_orders::handoffs, storefront_fulfillment as db},
};

/// Collection status changes and their durable events commit together.
pub fn update_collection_status(
    tx: &mut Tx<'_>,
    id: Uuid,
    status: CollectionStatus,
) -> Result<CommerceOrder> {
    let order = handoffs::by_id(tx, id, true)?
        .ok_or_else(|| Error::not_found("Storefront order not found"))?;
    if FulfillmentType::from_payload(&order.payload) != Some(FulfillmentType::Collection) {
        return Err(Error::conflict(
            "This Storefront order is not for collection",
        ));
    }
    if order.status != "imported" {
        return Err(Error::conflict(
            "The paid order must be imported before collection can progress",
        ));
    }
    let next = match status {
        CollectionStatus::Ready => FulfillmentStatus::ReadyForCollection,
        CollectionStatus::Collected => FulfillmentStatus::Collected,
    };
    transition(tx, &order, next, FulfillmentType::Collection)?;
    // Python commits here, so a failed read of the response does not undo the status.
    tx.checkpoint()?;
    handoffs::by_id(tx, id, false)?
        .ok_or_else(|| Error::internal("The updated storefront order cannot be read"))
}

pub enum CollectionStatus {
    Ready,
    Collected,
}

/// Append a cancellation in the caller's transaction while it holds the handoff lock.
pub fn mark_cancelled(tx: &mut Tx<'_>, order: &CommerceOrder) -> Result<()> {
    if order.status != "imported" {
        return Err(Error::conflict(
            "The paid order must be imported before cancellation",
        ));
    }
    if order.fulfillment_status != "confirmed" {
        return Err(Error::conflict(
            "Only an unfulfilled Storefront order can be cancelled",
        ));
    }
    let kind = FulfillmentType::from_payload(&order.payload)
        .ok_or_else(|| Error::conflict("Storefront order fulfilment type is invalid"))?;
    transition(tx, order, FulfillmentStatus::Cancelled, kind)
}

pub fn lock_for_order(tx: &mut Tx<'_>, sales_order: Uuid) -> Result<()> {
    db::lock_for_order(tx, sales_order)?;
    Ok(())
}

/// Record a staff delivery action in the same transaction as the delivery update.
pub fn record_delivery_transition(
    tx: &mut Tx<'_>,
    sales_order: Uuid,
    status: DeliveryStatus,
) -> Result<()> {
    let Some(status) = FulfillmentStatus::for_delivery(status) else {
        return Ok(());
    };
    let ids = db::lock_for_order(tx, sales_order)?;
    let Some(id) = ids.first() else {
        return Ok(());
    };
    let Some(order) = handoffs::by_id(tx, *id, false)? else {
        return Ok(());
    };
    if FulfillmentType::from_payload(&order.payload) != Some(FulfillmentType::Delivery)
        || order.status != "imported"
        || FulfillmentStatus::delivery_rank(status.as_str())
            <= FulfillmentStatus::delivery_rank(&order.fulfillment_status)
    {
        return Ok(());
    }
    transition(tx, &order, status, FulfillmentType::Delivery)
}

fn transition(
    tx: &mut Tx<'_>,
    order: &CommerceOrder,
    status: FulfillmentStatus,
    kind: FulfillmentType,
) -> Result<()> {
    if FulfillmentType::from_payload(&order.payload) != Some(kind) {
        return Err(Error::conflict(
            "Storefront fulfilment type does not match the requested action",
        ));
    }
    if !status.transition(kind, &order.fulfillment_status)? {
        return Ok(());
    }
    let now = tx.now();
    db::save_transition(
        tx,
        order,
        &FulfillmentEvent {
            id: Uuid::new_v4(),
            company_id: order.company_id,
            handoff_id: order.id,
            external_order_id: order.external_order_id.clone(),
            revision: order.fulfillment_revision + 1,
            fulfillment_type: kind,
            status,
            fulfillment_promise: order
                .payload
                .get("fulfillment_promise")
                .cloned()
                .filter(|value| !value.is_null()),
            occurred_at: now,
            acknowledged_at: None,
        },
    )?;
    Ok(())
}

pub fn pending_for_company(
    tx: &mut Tx<'_>,
    company: Uuid,
    limit: i64,
) -> Result<Vec<FulfillmentEvent>> {
    Ok(db::pending_for_company(tx, company, limit)?)
}

pub fn acknowledge(tx: &mut Tx<'_>, company: Uuid, ids: &[Uuid]) -> Result<i64> {
    let now = tx.now();
    Ok(db::acknowledge(tx, company, ids, now)?)
}
