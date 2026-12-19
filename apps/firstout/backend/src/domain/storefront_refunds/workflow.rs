use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use super::Allocation;
use crate::{
    domain::{
        error::{Error, Result},
        sales_orders::{CommerceOrder, SalesOrder, SalesOrderStatus},
        time::Timestamp,
    },
    text_enum,
};

text_enum! {
    pub enum RefundStatus: Literal {
        Requested = "requested", Dispatching = "dispatching", Unknown = "unknown", Pending = "pending",
        Succeeded = "succeeded", Failed = "failed", NeedsReview = "needs_review",
    }
}

text_enum! {
    pub enum ProviderOutcome: Literal {
        Succeeded = "succeeded", Pending = "pending", Failed = "failed", Unknown = "unknown",
    }
}

text_enum! {
    pub enum DispatchStatus: Literal {
        Dispatching = "dispatching", Unknown = "unknown", Pending = "pending",
    }
}

text_enum! {
    pub enum EventSource: Literal {
        Webhook = "webhook", Response = "response",
    }
}

text_enum! {
    pub enum EventStatus: Literal {
        Succeeded = "succeeded", Pending = "pending", Failed = "failed", NeedsReview = "needs_review",
    }
}

impl RefundStatus {
    pub fn is_open(self) -> bool {
        matches!(
            self,
            Self::Requested | Self::Dispatching | Self::Unknown | Self::Pending | Self::NeedsReview
        )
    }

    pub fn is_committed(self) -> bool {
        self.is_open() || self == Self::Succeeded
    }

    /// The command endpoint cannot downgrade a refund or change its financial outcome.
    pub fn advance_dispatch(self, incoming: DispatchStatus) -> Self {
        match (self, incoming) {
            (Self::Requested, DispatchStatus::Dispatching) => Self::Dispatching,
            (Self::Requested | Self::Dispatching, DispatchStatus::Unknown) => Self::Unknown,
            (Self::Requested | Self::Dispatching | Self::Unknown, DispatchStatus::Pending) => {
                Self::Pending
            }
            _ => self,
        }
    }

    pub fn event_status(self) -> EventStatus {
        match self {
            Self::Succeeded => EventStatus::Succeeded,
            Self::Pending => EventStatus::Pending,
            Self::Failed => EventStatus::Failed,
            _ => EventStatus::NeedsReview,
        }
    }
}

impl ProviderOutcome {
    pub fn advance(current: Option<Self>, observed: Self) -> Self {
        match (current, observed) {
            (Some(Self::Succeeded), _) | (_, Self::Succeeded) => Self::Succeeded,
            (Some(Self::Failed), _) | (_, Self::Failed) => Self::Failed,
            (Some(Self::Pending), _) | (_, Self::Pending) => Self::Pending,
            _ => Self::Unknown,
        }
    }
}

pub struct RefundRequest {
    pub idempotency_key: Uuid,
    pub amount_minor: Option<i64>,
    /// In the order of the request, which decides the line a refusal names.
    pub selected_lines: Vec<(String, i64)>,
    pub cancel_order: bool,
}

pub struct ProviderEvent {
    pub request_id: Option<Uuid>,
    pub provider_refund_id: String,
    pub webhook_id: Option<String>,
    pub source: EventSource,
    pub referenced_capture_id: String,
    pub timestamp: Timestamp,
    pub amount_minor: i64,
    pub currency_code: String,
    pub result_code: String,
    pub outcome: ProviderOutcome,
    pub canonical_sha256: String,
    pub signature_verified: bool,
}

impl ProviderEvent {
    pub fn key(&self) -> Result<String> {
        if !self.signature_verified {
            return Err(Error::validation(
                "Payment provider refund event has not been verified",
            ));
        }
        match self.source {
            EventSource::Webhook => {
                let webhook = self
                    .webhook_id
                    .as_deref()
                    .filter(|id| !id.is_empty())
                    .ok_or_else(|| {
                        Error::validation("Payment provider refund webhook ID is required")
                    })?;
                Ok(format!("webhook:{webhook}"))
            }
            EventSource::Response => Ok(format!(
                "response:{}:{}",
                self.provider_refund_id, self.canonical_sha256
            )),
        }
    }
}

pub struct Refund {
    pub response: StorefrontRefundResponse,
    pub company_id: Uuid,
    pub sales_order_id: Uuid,
    pub requested_by_user_id: Option<Uuid>,
    pub request_origin: String,
    pub idempotency_key: String,
    pub sales_order_balance_adjusted: bool,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct StorefrontRefundResponse {
    pub id: Uuid,
    pub handoff_id: Option<Uuid>,
    pub amount_minor: i64,
    pub provider_amount_minor: Option<i64>,
    pub currency_code: String,
    #[schema(inline)]
    pub allocation: Allocation,
    #[schema(inline)]
    pub selected_lines: Allocation,
    pub cancel_order: bool,
    pub status: RefundStatus,
    pub provider_outcome: Option<ProviderOutcome>,
    pub provider_refund_id: Option<String>,
    pub provider_result_code: Option<String>,
    pub failure_code: Option<String>,
    pub signature_verified: bool,
    pub financial_journal_id: Option<Uuid>,
    pub created_at: Timestamp,
    pub completed_at: Option<Timestamp>,
}

impl StorefrontRefundResponse {
    pub fn effective_amount(&self) -> i64 {
        if self.provider_outcome == Some(ProviderOutcome::Succeeded) {
            return self.provider_amount_minor.unwrap_or(self.amount_minor);
        }
        self.amount_minor
    }

    pub fn effective_reservation(&self) -> i64 {
        match self.provider_outcome {
            Some(ProviderOutcome::Succeeded) => {
                (self.amount_minor - self.effective_amount()).max(0)
            }
            Some(ProviderOutcome::Failed) if self.status == RefundStatus::Failed => 0,
            _ => self.amount_minor,
        }
    }

    pub fn exposure(&self) -> i64 {
        match self.provider_outcome {
            Some(ProviderOutcome::Failed) => 0,
            Some(ProviderOutcome::Succeeded) => self.amount_minor.max(self.effective_amount()),
            _ => self.amount_minor,
        }
    }
}

pub fn sum_allocations<'a>(rows: impl Iterator<Item = &'a Allocation>) -> Allocation {
    let mut totals = Allocation::new();
    for row in rows {
        for (line_id, amount) in row {
            *totals.entry(line_id.clone()).or_default() += amount;
        }
    }
    totals
}

pub fn assert_eligible(handoff: &CommerceOrder, order: &SalesOrder) -> Result<()> {
    if handoff.cancelled_at.is_some() || order.status == SalesOrderStatus::Cancelled {
        return Err(Error::conflict("Storefront order is already cancelled"));
    }
    if handoff.status != "imported" {
        return Err(Error::conflict(
            "Storefront order must finish import before a refund can be requested",
        ));
    }
    if order.invoice_id.is_none() && !order.status.is_open() {
        return Err(Error::conflict(
            "Storefront sales order is not eligible for a refund",
        ));
    }
    if order.invoice_id.is_none() && handoff.fulfillment_status != "confirmed" {
        return Err(Error::conflict(
            "Storefront order is no longer eligible for pre-fulfilment refund",
        ));
    }
    if order.invoice_id.is_some() && order.status != SalesOrderStatus::Invoiced {
        return Err(Error::conflict(
            "Storefront invoiced order is not eligible for refund",
        ));
    }
    Ok(())
}

pub fn binding_error(
    refund: &StorefrontRefundResponse,
    handoff_id: Option<Uuid>,
    handoff: Option<&CommerceOrder>,
    event: &ProviderEvent,
) -> Option<&'static str> {
    if refund.handoff_id != handoff_id {
        return Some("binding_refund_handoff_mismatch");
    }
    let Some(handoff) = handoff else {
        return Some("binding_capture_not_uniquely_matched");
    };
    if handoff.gateway_reference != event.referenced_capture_id {
        Some("binding_capture_mismatch")
    } else if refund.currency_code != event.currency_code {
        Some("binding_currency_mismatch")
    } else if refund
        .provider_refund_id
        .as_ref()
        .is_some_and(|id| *id != event.provider_refund_id)
    {
        Some("binding_provider_refund_id_mismatch")
    } else if refund
        .provider_amount_minor
        .is_some_and(|amount| amount != event.amount_minor)
    {
        Some("binding_provider_amount_mismatch")
    } else if refund.provider_outcome == Some(ProviderOutcome::Succeeded)
        && event.outcome == ProviderOutcome::Failed
    {
        Some("binding_provider_outcome_conflict")
    } else {
        None
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct StorefrontRefundLineBalance {
    pub external_line_id: String,
    pub title: String,
    pub sku: String,
    pub original_quantity: i64,
    pub remaining_quantity: i64,
    pub original_amount_minor: i64,
    pub remaining_amount_minor: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct StorefrontRefundStatusResponse {
    pub captured_amount_minor: i64,
    pub confirmed_refund_minor: i64,
    pub reserved_refund_minor: i64,
    pub available_refund_minor: i64,
    pub invoice_id: Option<Uuid>,
    pub invoice_refund_eligible: bool,
    pub invoice_refund_available_minor: i64,
    pub sales_order_amount_paid: String,
    pub line_balances: Vec<StorefrontRefundLineBalance>,
    pub items: Vec<StorefrontRefundResponse>,
}

text_enum! {
    pub enum CommandStatus: Literal {
        Requested = "requested", Dispatching = "dispatching", Unknown = "unknown", Pending = "pending",
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct StorefrontRefundCommand {
    pub request_id: Uuid,
    pub handoff_id: Uuid,
    pub external_order_id: String,
    pub original_transaction_id: String,
    pub amount_minor: i64,
    pub currency_code: String,
    pub cancel_order: bool,
    #[schema(inline)]
    pub allocation: Allocation,
    pub status: CommandStatus,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct StorefrontRefundCommandList {
    pub items: Vec<StorefrontRefundCommand>,
}

pub struct Observation {
    pub id: Uuid,
    pub company_id: Uuid,
    pub handoff_id: Option<Uuid>,
    pub refund_id: Option<Uuid>,
    pub provider_refund_id: String,
    pub event_key: String,
    pub webhook_id: Option<String>,
    pub referenced_capture_id: String,
    pub amount_minor: i32,
    pub currency_code: String,
    pub result_code: String,
    pub outcome: String,
    pub canonical_sha256: String,
    pub resolution_code: Option<String>,
    pub provider_event_at: Timestamp,
    pub signature_verified: bool,
    pub financial_journal_id: Option<Uuid>,
    pub received_at: Timestamp,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct StorefrontRefundProviderEventResponse {
    pub status: EventStatus,
    pub provider_outcome: ProviderOutcome,
    pub resolution_code: Option<String>,
    pub request_id: Option<Uuid>,
    pub external_order_id: Option<String>,
    pub handoff_id: Option<Uuid>,
    pub amount_minor: i64,
    pub currency_code: String,
    pub provider_refund_id: String,
    pub duplicate: bool,
}
