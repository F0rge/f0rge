use crate::domain::text_enum::TextEnum;
use diesel::{PgConnection, prelude::*};
use uuid::Uuid;

use crate::domain::{
    sales_orders::CommerceOrder,
    storefront_fulfillment::{FulfillmentEvent, FulfillmentStatus, FulfillmentType},
    time::Timestamp,
};

use super::schema::{ops_commerce_fulfillment_events as events, ops_commerce_orders as handoffs};

/// Lock the handoff before the sales order; storefront workers take locks in that order.
pub fn lock_for_order(conn: &mut PgConnection, order: Uuid) -> QueryResult<Vec<Uuid>> {
    handoffs::table
        .filter(handoffs::sales_order_id.eq(order))
        .order(handoffs::id)
        .select(handoffs::id)
        .for_update()
        .load(conn)
}

pub fn save_transition(
    conn: &mut PgConnection,
    handoff: &CommerceOrder,
    event: &FulfillmentEvent,
) -> QueryResult<()> {
    diesel::update(handoffs::table.find(handoff.id))
        .set((
            handoffs::fulfillment_status.eq(event.status.as_str()),
            handoffs::fulfillment_revision.eq(event.revision),
            handoffs::updated_at.eq(event.occurred_at),
        ))
        .execute(conn)?;
    diesel::insert_into(events::table)
        .values((
            events::id.eq(event.id),
            events::team_id.eq(event.company_id),
            events::company_id.eq(event.company_id),
            events::handoff_id.eq(event.handoff_id),
            events::external_order_id.eq(&event.external_order_id),
            events::revision.eq(event.revision),
            events::fulfillment_type.eq(event.fulfillment_type.as_str()),
            events::status.eq(event.status.as_str()),
            events::fulfillment_promise.eq(&event.fulfillment_promise),
            events::occurred_at.eq(event.occurred_at),
            events::created_at.eq(event.occurred_at),
            events::updated_at.eq(event.occurred_at),
        ))
        .execute(conn)?;
    Ok(())
}

pub fn pending_for_company(
    conn: &mut PgConnection,
    company: Uuid,
    limit: i64,
) -> QueryResult<Vec<FulfillmentEvent>> {
    #[derive(Queryable, Selectable)]
    #[diesel(table_name = events)]
    struct Event {
        id: Uuid,
        company_id: Uuid,
        handoff_id: Uuid,
        external_order_id: String,
        revision: i32,
        fulfillment_type: FulfillmentType,
        status: FulfillmentStatus,
        fulfillment_promise: Option<serde_json::Value>,
        occurred_at: Timestamp,
        acknowledged_at: Option<Timestamp>,
    }
    let rows = events::table
        .filter(events::company_id.eq(company))
        .filter(events::acknowledged_at.is_null())
        .order((events::occurred_at, events::handoff_id, events::revision))
        .limit(limit)
        .select(Event::as_select())
        .load::<Event>(conn)?;
    Ok(rows
        .into_iter()
        .map(|event| FulfillmentEvent {
            id: event.id,
            company_id: event.company_id,
            handoff_id: event.handoff_id,
            external_order_id: event.external_order_id,
            revision: event.revision,
            fulfillment_type: event.fulfillment_type,
            status: event.status,
            fulfillment_promise: event.fulfillment_promise,
            occurred_at: event.occurred_at,
            acknowledged_at: event.acknowledged_at,
        })
        .collect())
}

/// Return the number of matching company events, including already acknowledged ones.
pub fn acknowledge(
    conn: &mut PgConnection,
    company: Uuid,
    ids: &[Uuid],
    now: Timestamp,
) -> QueryResult<i64> {
    if ids.is_empty() {
        return Ok(0);
    }
    let matching = events::table
        .filter(events::company_id.eq(company))
        .filter(events::id.eq_any(ids));
    let count = matching.clone().count().get_result(conn)?;
    diesel::update(matching.filter(events::acknowledged_at.is_null()))
        .set((events::acknowledged_at.eq(now), events::updated_at.eq(now)))
        .execute(conn)?;
    Ok(count)
}
