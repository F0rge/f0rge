use std::collections::BTreeSet;

use diesel::{PgConnection, prelude::*, sql_query, sql_types::BigInt};
use serde_json::Value;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::domain::{
    error::{Error, Result},
    storefront_refunds::workflow::{
        Observation, ProviderOutcome, Refund, RefundStatus, StorefrontRefundResponse,
    },
    text_enum::TextEnum,
    time::Timestamp,
};

use super::{
    rows::row,
    schema::{
        credit_notes, ops_commerce_orders as handoffs, ops_commerce_refund_events as events,
        ops_commerce_refunds as refunds,
    },
};

#[derive(Queryable, Selectable)]
#[diesel(table_name = refunds, check_for_backend(diesel::pg::Pg))]
struct RefundRow {
    id: Uuid,
    company_id: Uuid,
    handoff_id: Uuid,
    sales_order_id: Uuid,
    requested_by_user_id: Option<Uuid>,
    request_origin: String,
    idempotency_key: String,
    amount_minor: i32,
    provider_amount_minor: Option<i32>,
    currency_code: String,
    allocation: Value,
    selected_lines: Value,
    cancel_order: bool,
    status: String,
    provider_outcome: Option<String>,
    provider_refund_id: Option<String>,
    provider_result_code: Option<String>,
    failure_code: Option<String>,
    signature_verified: bool,
    sales_order_balance_adjusted: bool,
    financial_journal_id: Option<Uuid>,
    created_at: Timestamp,
    completed_at: Option<Timestamp>,
}

impl TryFrom<RefundRow> for Refund {
    type Error = Error;

    fn try_from(row: RefundRow) -> Result<Self> {
        let allocation = serde_json::from_value(row.allocation)
            .map_err(|_| Error::internal("Invalid stored refund allocation"))?;
        let selected_lines = serde_json::from_value(row.selected_lines)
            .map_err(|_| Error::internal("Invalid stored refund line selection"))?;
        let status = RefundStatus::parse(&row.status)
            .ok_or_else(|| Error::internal("Invalid stored refund status"))?;
        let provider_outcome = row
            .provider_outcome
            .as_deref()
            .and_then(ProviderOutcome::parse);
        Ok(Self {
            company_id: row.company_id,
            sales_order_id: row.sales_order_id,
            requested_by_user_id: row.requested_by_user_id,
            request_origin: row.request_origin,
            idempotency_key: row.idempotency_key,
            sales_order_balance_adjusted: row.sales_order_balance_adjusted,
            response: StorefrontRefundResponse {
                id: row.id,
                handoff_id: Some(row.handoff_id),
                amount_minor: row.amount_minor.into(),
                provider_amount_minor: row.provider_amount_minor.map(i64::from),
                currency_code: row.currency_code,
                allocation,
                selected_lines,
                cancel_order: row.cancel_order,
                status,
                provider_outcome,
                provider_refund_id: row.provider_refund_id,
                provider_result_code: row.provider_result_code,
                failure_code: row.failure_code,
                signature_verified: row.signature_verified,
                financial_journal_id: row.financial_journal_id,
                created_at: row.created_at,
                completed_at: row.completed_at,
            },
        })
    }
}

row! {
    struct EventRow in events for Observation {
        id: Uuid,
        company_id: Uuid,
        handoff_id: Option<Uuid>,
        refund_id: Option<Uuid>,
        provider_refund_id: String,
        event_key: String,
        webhook_id: Option<String>,
        referenced_capture_id: String,
        amount_minor: i32,
        currency_code: String,
        result_code: String,
        outcome: String,
        canonical_sha256: String,
        resolution_code: Option<String>,
        provider_event_at: Timestamp,
        signature_verified: bool,
        financial_journal_id: Option<Uuid>,
        received_at: Timestamp,
    }
}

const OPEN_STATES: [&str; 5] = [
    "requested",
    "dispatching",
    "unknown",
    "pending",
    "needs_review",
];
const DISPATCHABLE_STATES: [&str; 2] = ["requested", "dispatching"];

pub fn by_id(
    conn: &mut PgConnection,
    company: Uuid,
    id: Uuid,
    lock: bool,
) -> Result<Option<Refund>> {
    let query = refunds::table
        .find(id)
        .filter(refunds::company_id.eq(company))
        .select(RefundRow::as_select());
    let row = if lock {
        query.for_update().first(conn).optional()?
    } else {
        query.first(conn).optional()?
    };
    row.map(TryInto::try_into).transpose()
}

pub fn by_provider(conn: &mut PgConnection, provider: &str, lock: bool) -> Result<Option<Refund>> {
    let query = refunds::table
        .filter(refunds::provider_refund_id.eq(provider))
        .select(RefundRow::as_select());
    let row = if lock {
        query.for_update().first(conn).optional()?
    } else {
        query.first(conn).optional()?
    };
    row.map(TryInto::try_into).transpose()
}

pub fn by_idempotency(conn: &mut PgConnection, handoff: Uuid, key: &str) -> Result<Option<Refund>> {
    refunds::table
        .filter(refunds::handoff_id.eq(handoff))
        .filter(refunds::idempotency_key.eq(key))
        .select(RefundRow::as_select())
        .for_update()
        .first(conn)
        .optional()?
        .map(TryInto::try_into)
        .transpose()
}

pub fn for_handoff(conn: &mut PgConnection, handoff: Uuid) -> Result<Vec<Refund>> {
    refunds::table
        .filter(refunds::handoff_id.eq(handoff))
        .order((refunds::created_at, refunds::id))
        .select(RefundRow::as_select())
        .load::<RefundRow>(conn)?
        .into_iter()
        .map(TryInto::try_into)
        .collect()
}

pub fn outstanding_intents(conn: &mut PgConnection, handoff: Uuid) -> QueryResult<Vec<Uuid>> {
    refunds::table
        .filter(refunds::handoff_id.eq(handoff))
        .filter(refunds::status.eq_any(OPEN_STATES))
        .filter(refunds::provider_refund_id.is_null())
        .order((refunds::created_at, refunds::id))
        .select(refunds::id)
        .for_update()
        .load(conn)
}

pub fn dispatchable(conn: &mut PgConnection, company: Uuid, limit: i64) -> Result<Vec<Refund>> {
    refunds::table
        .filter(refunds::company_id.eq(company))
        .filter(refunds::request_origin.eq("staff"))
        .filter(refunds::status.eq_any(DISPATCHABLE_STATES))
        .order((refunds::created_at, refunds::id))
        .limit(limit)
        .select(RefundRow::as_select())
        .load::<RefundRow>(conn)?
        .into_iter()
        .map(TryInto::try_into)
        .collect()
}

pub fn credit_for_invoice(conn: &mut PgConnection, invoice: Uuid) -> QueryResult<Option<Uuid>> {
    credit_notes::table
        .filter(credit_notes::invoice_id.eq(invoice))
        .select(credit_notes::id)
        .first(conn)
        .optional()
}

pub fn handoff_for_capture(
    conn: &mut PgConnection,
    company: Uuid,
    capture: &str,
) -> QueryResult<Option<Uuid>> {
    let matches: Vec<Uuid> = handoffs::table
        .filter(handoffs::company_id.eq(company))
        .filter(handoffs::channel.eq("storefront"))
        .filter(handoffs::gateway_reference.eq(capture))
        .select(handoffs::id)
        .limit(2)
        .load(conn)?;
    Ok(match matches.as_slice() {
        [id] => Some(*id),
        _ => None,
    })
}

pub fn set_cancelled(conn: &mut PgConnection, handoff: Uuid, now: Timestamp) -> QueryResult<()> {
    diesel::update(handoffs::table.find(handoff))
        .set((handoffs::cancelled_at.eq(now), handoffs::updated_at.eq(now)))
        .execute(conn)?;
    Ok(())
}

pub fn checked_minor(amount: i64) -> Result<i32> {
    i32::try_from(amount)
        .map_err(|_| Error::internal("Refund amount exceeds the database amount range"))
}

pub fn insert(conn: &mut PgConnection, row: &Refund) -> Result<()> {
    let data = &row.response;
    diesel::insert_into(refunds::table)
        .values((
            refunds::id.eq(data.id),
            refunds::team_id.eq(row.company_id),
            refunds::company_id.eq(row.company_id),
            refunds::handoff_id.eq(data
                .handoff_id
                .ok_or_else(|| Error::internal("Refund has no handoff"))?),
            refunds::sales_order_id.eq(row.sales_order_id),
            refunds::requested_by_user_id.eq(row.requested_by_user_id),
            refunds::request_origin.eq(&row.request_origin),
            refunds::idempotency_key.eq(&row.idempotency_key),
            refunds::amount_minor.eq(checked_minor(data.amount_minor)?),
            refunds::provider_amount_minor
                .eq(data.provider_amount_minor.map(checked_minor).transpose()?),
            refunds::currency_code.eq(&data.currency_code),
            refunds::allocation
                .eq(serde_json::to_value(&data.allocation).map_err(Error::internal)?),
            refunds::selected_lines
                .eq(serde_json::to_value(&data.selected_lines).map_err(Error::internal)?),
            refunds::cancel_order.eq(data.cancel_order),
            refunds::status.eq(data.status.as_str()),
            refunds::provider_outcome.eq(data.provider_outcome.map(TextEnum::as_str)),
            refunds::provider_refund_id.eq(&data.provider_refund_id),
            refunds::provider_result_code.eq(&data.provider_result_code),
            refunds::failure_code.eq(&data.failure_code),
            refunds::signature_verified.eq(data.signature_verified),
            refunds::sales_order_balance_adjusted.eq(row.sales_order_balance_adjusted),
            refunds::financial_journal_id.eq(data.financial_journal_id),
            refunds::created_at.eq(data.created_at),
            refunds::updated_at.eq(data.created_at),
            refunds::completed_at.eq(data.completed_at),
        ))
        .execute(conn)?;
    Ok(())
}

pub fn save(conn: &mut PgConnection, row: &Refund, now: Timestamp) -> Result<()> {
    let data = &row.response;
    diesel::update(
        refunds::table
            .find(data.id)
            .filter(refunds::company_id.eq(row.company_id)),
    )
    .set((
        refunds::status.eq(data.status.as_str()),
        refunds::provider_outcome.eq(data.provider_outcome.map(TextEnum::as_str)),
        refunds::provider_refund_id.eq(&data.provider_refund_id),
        refunds::provider_amount_minor
            .eq(data.provider_amount_minor.map(checked_minor).transpose()?),
        refunds::provider_result_code.eq(&data.provider_result_code),
        refunds::failure_code.eq(&data.failure_code),
        refunds::signature_verified.eq(data.signature_verified),
        refunds::sales_order_balance_adjusted.eq(row.sales_order_balance_adjusted),
        refunds::financial_journal_id.eq(data.financial_journal_id),
        refunds::completed_at.eq(data.completed_at),
        refunds::updated_at.eq(now),
    ))
    .execute(conn)?;
    Ok(())
}

pub fn observe(conn: &mut PgConnection, observation: &Observation) -> QueryResult<()> {
    let row = observation;
    diesel::insert_into(events::table)
        .values((
            events::id.eq(row.id),
            events::team_id.eq(row.company_id),
            events::company_id.eq(row.company_id),
            events::handoff_id.eq(row.handoff_id),
            events::refund_id.eq(row.refund_id),
            events::provider_refund_id.eq(&row.provider_refund_id),
            events::event_key.eq(&row.event_key),
            events::webhook_id.eq(&row.webhook_id),
            events::referenced_capture_id.eq(&row.referenced_capture_id),
            events::amount_minor.eq(row.amount_minor),
            events::currency_code.eq(&row.currency_code),
            events::result_code.eq(&row.result_code),
            events::outcome.eq(&row.outcome),
            events::canonical_sha256.eq(&row.canonical_sha256),
            events::resolution_code.eq(&row.resolution_code),
            events::provider_event_at.eq(row.provider_event_at),
            events::signature_verified.eq(row.signature_verified),
            events::financial_journal_id.eq(row.financial_journal_id),
            events::received_at.eq(row.received_at),
            events::created_at.eq(row.received_at),
            events::updated_at.eq(row.received_at),
        ))
        .execute(conn)?;
    Ok(())
}

pub fn find_event(
    conn: &mut PgConnection,
    event_key: &str,
    webhook: Option<&str>,
) -> QueryResult<Option<Observation>> {
    let matching = events::event_key
        .eq(event_key)
        .or(events::webhook_id.eq(webhook).assume_not_null());
    events::table
        .filter(matching)
        .select(EventRow::as_select())
        .first(conn)
        .optional()
        .map(|row| row.map(Into::into))
}

/// These lock keys are shared with the Python service during the port.
pub fn lock_provider_event(
    conn: &mut PgConnection,
    event_key: &str,
    provider: &str,
) -> QueryResult<()> {
    let keys: BTreeSet<_> = [format!("event:{event_key}"), format!("provider:{provider}")]
        .map(|value| {
            let hash = Sha256::digest(value.as_bytes());
            i64::from_be_bytes(std::array::from_fn(|index| hash[index]))
        })
        .into();
    for key in keys {
        sql_query("SELECT pg_advisory_xact_lock($1)")
            .bind::<BigInt, _>(key)
            .execute(conn)?;
    }
    Ok(())
}
