use rust_decimal::{Decimal, prelude::ToPrimitive};
use serde_json::json;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::{
    Tx, books_periods, ledger,
    ops_commerce::{self, MachineRequest},
    sales_orders, stock_returns, storefront_fulfillment, storefront_orders,
};
use crate::{
    domain::{
        accounts::{CODE_AR, CODE_DEPOSITS, CODE_STOREFRONT_CLEARING},
        credit_notes::CreditNote,
        error::{Error, Found, Kind, Result},
        identity::hex,
        journals::{JournalDocumentType, Posting, PostingLine},
        money::{HALF_EVEN, cents, quantize},
        sales_orders::{CommerceOrder, SalesOrder},
        storefront_orders::money,
        storefront_refunds::{
            Allocation, allocate_refund_cents, allocate_selected_line_refund,
            storefront_line_values,
            workflow::{
                CommandStatus, DispatchStatus, EventStatus, Observation, ProviderEvent,
                ProviderOutcome, Refund, RefundRequest, RefundStatus, StorefrontRefundCommand,
                StorefrontRefundCommandList, StorefrontRefundLineBalance,
                StorefrontRefundProviderEventResponse, StorefrontRefundResponse,
                StorefrontRefundStatusResponse, assert_eligible, binding_error, sum_allocations,
            },
        },
        tax_invoices::TaxInvoice,
        text_enum::TextEnum,
        time::Timestamp,
    },
    infrastructure::db::{
        credit_notes, sales_orders as orders, storefront_refunds as db, tax_invoices,
    },
    state::AppState,
};

const HANDOFF_NOT_FOUND: &str = "Storefront handoff not found";

fn staff_handoff(tx: &mut Tx<'_>, handoff: Uuid, lock: bool) -> Result<(CommerceOrder, Uuid)> {
    let company = ops_commerce::configured_company(tx.config())?;
    let row = storefront_orders::find(tx, handoff, company, lock)?;
    let staff = ops_commerce::company_staff_id(tx, company)?.found(HANDOFF_NOT_FOUND)?;
    Ok((row, staff))
}

fn get_refund(tx: &mut Tx<'_>, company: Uuid, id: Uuid, lock: bool) -> Result<Refund> {
    db::by_id(tx, company, id, lock)?.found("Storefront refund was not found")
}

fn get_sales_order(tx: &mut Tx<'_>, id: Uuid, lock: bool) -> Result<SalesOrder> {
    orders::by_id(tx, id, lock)?.found("Sales order not found")
}

struct InvoiceEvidence {
    invoice: TaxInvoice,
    credit: CreditNote,
}

fn credit_evidence(
    tx: &mut Tx<'_>,
    order: &SalesOrder,
    lock: bool,
) -> Result<Option<InvoiceEvidence>> {
    let Some(id) = order.invoice_id else {
        return Ok(None);
    };
    let invoice = (if lock {
        tax_invoices::lock(tx, id)?
    } else {
        tax_invoices::by_id(tx, id)?
    })
    .found("Storefront invoice not found")?;
    let Some(credit_id) = db::credit_for_invoice(tx, invoice.id)? else {
        return Ok(None);
    };
    let Some(credit) = credit_notes::by_id(tx, credit_id)? else {
        return Ok(None);
    };
    let completed = stock_returns::completed_for_credit(tx, invoice.id, credit.id)?.is_some();
    Ok(completed.then_some(InvoiceEvidence { invoice, credit }))
}

fn minor(amount: Decimal) -> Result<i64> {
    quantize(amount * Decimal::ONE_HUNDRED, 0, HALF_EVEN)
        .to_i64()
        .ok_or_else(|| Error::internal("Credit note exceeds the supported refund amount"))
}

fn credit_limit(evidence: &InvoiceEvidence) -> Result<i64> {
    minor(evidence.credit.total_inc_vat)
}

pub fn request(
    tx: &mut Tx<'_>,
    id: Uuid,
    request: RefundRequest,
) -> Result<StorefrontRefundResponse> {
    let (handoff, staff) = staff_handoff(tx, id, true)?;
    let key = request.idempotency_key.to_string();
    let selected_lines: Allocation = request.selected_lines.iter().cloned().collect();
    if let Some(duplicate) = db::by_idempotency(tx, id, &key)? {
        let saved = duplicate.response;
        if saved.selected_lines != selected_lines
            || saved.cancel_order != request.cancel_order
            || (request.selected_lines.is_empty()
                && Some(saved.amount_minor) != request.amount_minor)
        {
            return Err(Error::conflict(
                "Refund idempotency key was reused with different details",
            ));
        }
        return Ok(saved);
    }

    let order = get_sales_order(tx, handoff.sales_order_id, true)?;
    assert_eligible(&handoff, &order)?;
    let evidence = credit_evidence(tx, &order, true)?;
    let captured = i64::from(handoff.captured_amount_minor);
    if handoff.payload["totals"]["total_minor_zar"].as_i64() != Some(captured) {
        return Err(Error::conflict(
            "Storefront capture does not match its immutable order snapshot",
        ));
    }
    let refunds = db::for_handoff(tx, id)?;
    let committed = refunds
        .iter()
        .map(|row| &row.response)
        .filter(|row| row.status.is_committed());
    if committed
        .clone()
        .any(|row| row.status == RefundStatus::NeedsReview)
    {
        return Err(Error::conflict(
            "Resolve the existing Storefront refund review before continuing",
        ));
    }
    let exposure = committed
        .clone()
        .map(StorefrontRefundResponse::exposure)
        .sum::<i64>();
    let mut available = captured - exposure;
    if order.invoice_id.is_some() {
        if request.cancel_order {
            return Err(Error::conflict(
                "An invoiced Storefront order cannot be cancelled by refund",
            ));
        }
        if !request.selected_lines.is_empty() {
            return Err(Error::conflict(
                "Post-invoice Storefront refunds are amount-only",
            ));
        }
        let evidence = evidence.as_ref().ok_or_else(|| Error::conflict(
            "Storefront refund after invoicing requires a completed accepted return and credit note",
        ))?;
        available = available.min(credit_limit(evidence)? - exposure);
    }
    let allocated = sum_allocations(committed.clone().map(|row| &row.allocation));
    let selected = sum_allocations(committed.clone().map(|row| &row.selected_lines));
    let (amount, allocation) = match request.amount_minor {
        Some(amount) => (
            amount,
            allocate_refund_cents(&handoff.payload, &json!(amount), &allocated)?,
        ),
        None => allocate_selected_line_refund(
            &handoff.payload,
            &request.selected_lines,
            &allocated,
            &selected,
        )?,
    };
    if amount > available {
        return Err(Error::validation(
            "Refund amount exceeds the remaining refundable balance",
        ));
    }
    if request.cancel_order {
        if amount != available {
            return Err(Error::validation(
                "Cancelling the Storefront order requires refunding its full remaining balance",
            ));
        }
        if committed.clone().any(|row| row.status.is_open()) {
            return Err(Error::conflict(
                "Resolve the existing Storefront refund before cancelling the order",
            ));
        }
    }

    let refund = Refund {
        company_id: handoff.company_id,
        sales_order_id: order.id,
        requested_by_user_id: Some(staff),
        request_origin: "staff".into(),
        idempotency_key: key,
        sales_order_balance_adjusted: false,
        response: StorefrontRefundResponse {
            id: Uuid::new_v4(),
            handoff_id: Some(handoff.id),
            amount_minor: amount,
            provider_amount_minor: None,
            currency_code: handoff.currency_code,
            allocation,
            selected_lines,
            cancel_order: request.cancel_order,
            status: RefundStatus::Requested,
            provider_outcome: None,
            provider_refund_id: None,
            provider_result_code: None,
            failure_code: None,
            signature_verified: false,
            financial_journal_id: None,
            created_at: tx.now(),
            completed_at: None,
        },
    };
    db::insert(tx, &refund)?;
    Ok(refund.response)
}

pub fn status(tx: &mut Tx<'_>, id: Uuid) -> Result<StorefrontRefundStatusResponse> {
    let (handoff, _) = staff_handoff(tx, id, false)?;
    let order = get_sales_order(tx, handoff.sales_order_id, false)?;
    let items: Vec<_> = db::for_handoff(tx, id)?
        .into_iter()
        .map(|row| row.response)
        .collect();
    let confirmed = items
        .iter()
        .filter(|row| {
            row.status == RefundStatus::Succeeded
                || row.provider_outcome == Some(ProviderOutcome::Succeeded)
        })
        .map(StorefrontRefundResponse::effective_amount)
        .sum();
    let reserved = items
        .iter()
        .filter(|row| row.status.is_open())
        .map(StorefrontRefundResponse::effective_reservation)
        .sum();
    let committed = items.iter().filter(|row| row.status.is_committed());
    let allocated = sum_allocations(committed.clone().map(|row| &row.allocation));
    let selected = sum_allocations(committed.clone().map(|row| &row.selected_lines));
    let (values, quantities) = storefront_line_values(&handoff.payload)?;
    let mut line_balances = Vec::new();
    if let Some(lines) = handoff.payload["lines"].as_array() {
        for line in lines {
            let line_id = line["external_line_id"]
                .as_str()
                .ok_or_else(|| Error::internal("Invalid paid line ID"))?;
            let title = line["title"]
                .as_str()
                .ok_or_else(|| Error::internal("Invalid paid line title"))?;
            let sku = line["sku"]
                .as_str()
                .ok_or_else(|| Error::internal("Invalid paid line SKU"))?;
            let quantity = quantities[line_id];
            let value = values[line_id];
            line_balances.push(StorefrontRefundLineBalance {
                external_line_id: line_id.into(),
                title: title.into(),
                sku: sku.into(),
                original_quantity: quantity,
                remaining_quantity: (quantity - selected.get(line_id).copied().unwrap_or_default())
                    .max(0),
                original_amount_minor: value,
                remaining_amount_minor: (value
                    - allocated.get(line_id).copied().unwrap_or_default())
                .max(0),
            });
        }
    }
    let captured = i64::from(handoff.captured_amount_minor);
    let evidence = credit_evidence(tx, &order, false)?;
    let mut invoice_available = 0;
    if let Some(evidence) = &evidence {
        let exposure = committed
            .map(StorefrontRefundResponse::exposure)
            .sum::<i64>();
        invoice_available = (captured.min(credit_limit(evidence)?) - exposure).max(0);
    }
    Ok(StorefrontRefundStatusResponse {
        captured_amount_minor: captured,
        confirmed_refund_minor: confirmed,
        reserved_refund_minor: reserved,
        available_refund_minor: (captured - confirmed - reserved).max(0),
        invoice_id: order.invoice_id,
        invoice_refund_eligible: evidence.is_some(),
        invoice_refund_available_minor: invoice_available,
        sales_order_amount_paid: order.amount_paid.to_string(),
        line_balances,
        items,
    })
}

pub fn commands(tx: &mut Tx<'_>, company: Uuid, limit: i64) -> Result<StorefrontRefundCommandList> {
    let refunds = db::dispatchable(tx, company, limit)?;
    let mut items = Vec::with_capacity(refunds.len());
    for row in refunds {
        let data = row.response;
        let Some(id) = data.handoff_id else {
            continue;
        };
        let handoff = storefront_orders::find(tx, id, company, false)?;
        let status = CommandStatus::parse(data.status.as_str())
            .ok_or_else(|| Error::internal("Invalid storefront refund command status"))?;
        items.push(StorefrontRefundCommand {
            request_id: data.id,
            handoff_id: handoff.id,
            external_order_id: handoff.external_order_id,
            original_transaction_id: handoff.gateway_reference,
            amount_minor: data.amount_minor,
            currency_code: data.currency_code,
            cancel_order: data.cancel_order,
            allocation: data.allocation,
            status,
        });
    }
    Ok(StorefrontRefundCommandList { items })
}

pub fn dispatch(
    tx: &mut Tx<'_>,
    company: Uuid,
    refund_id: Uuid,
    incoming: DispatchStatus,
    failure: Option<String>,
) -> Result<StorefrontRefundResponse> {
    let candidate = get_refund(tx, company, refund_id, false)?;
    let handoff = candidate
        .response
        .handoff_id
        .ok_or_else(|| Error::conflict("Provider reconciliation record cannot be dispatched"))?;
    storefront_orders::find(tx, handoff, company, true)?;
    let mut refund = get_refund(tx, company, refund_id, true)?;
    if matches!(
        refund.response.status,
        RefundStatus::Succeeded | RefundStatus::Failed | RefundStatus::NeedsReview
    ) {
        return Ok(refund.response);
    }
    let prev = refund.response.status;
    refund.response.status = prev.advance_dispatch(incoming);
    let mut changed = refund.response.status != prev;
    if let Some(failure) = failure {
        changed |= refund.response.failure_code.as_ref() != Some(&failure);
        refund.response.failure_code = Some(failure);
    }
    if changed {
        let now = tx.now();
        db::save(tx, &refund, now)?;
    }
    Ok(refund.response)
}

struct Cancellation {
    handoff: Uuid,
    refund: Uuid,
    actor: Option<Uuid>,
}
enum Recorded {
    Duplicate(StorefrontRefundProviderEventResponse),
    New {
        company: Uuid,
        key: String,
        cancellation: Option<Cancellation>,
    },
}

/// Financial evidence and its journal commit together. Physical release then commits
/// separately, with a durable staff-review state when release fails.
pub fn record_event(
    state: &AppState,
    request: &MachineRequest,
    event: ProviderEvent,
) -> Result<StorefrontRefundProviderEventResponse> {
    let recorded = ops_commerce::machine(state, request, |tx, company| {
        stage_event(tx, company, &event)
    })?;
    let (company, key, cancellation) = match recorded {
        Recorded::Duplicate(response) => return Ok(response),
        Recorded::New {
            company,
            key,
            cancellation,
        } => (company, key, cancellation),
    };
    if let Some(cancellation) = cancellation {
        finish_cancellation(state, company, cancellation)?;
    }
    state.tx(Some(company), |tx| {
        let observation = db::find_event(tx, &key, event.webhook_id.as_deref())?
            .ok_or_else(|| Error::internal("Stored storefront observation not found"))?;
        event_response(tx, observation, false)
    })
}

fn stage_event(tx: &mut Tx<'_>, company: Uuid, event: &ProviderEvent) -> Result<Recorded> {
    let key = event.key()?;
    if let Some(duplicate) = existing_event(tx, company, &key, event)? {
        return Ok(Recorded::Duplicate(duplicate));
    }
    let requested = event
        .request_id
        .map(|id| get_refund(tx, company, id, false))
        .transpose()?;
    let provider = provider_refund(tx, company, &event.provider_refund_id, false)?;
    let handoff_id = match (&requested, provider) {
        (Some(row), _) => row.response.handoff_id,
        (_, Some(row)) => row.response.handoff_id,
        _ => db::handoff_for_capture(tx, company, &event.referenced_capture_id)?,
    };

    db::lock_provider_event(tx, &key, &event.provider_refund_id)?;
    let handoff = handoff_id
        .map(|id| storefront_orders::find(tx, id, company, true))
        .transpose()?;
    if let Some(duplicate) = existing_event(tx, company, &key, event)? {
        return Ok(Recorded::Duplicate(duplicate));
    }
    let provider = provider_refund(tx, company, &event.provider_refund_id, true)?;
    let mut order = handoff
        .as_ref()
        .map(|row| get_sales_order(tx, row.sales_order_id, true))
        .transpose()?;
    let evidence = order
        .as_ref()
        .map(|row| credit_evidence(tx, row, true))
        .transpose()?
        .flatten();

    let mut refund = requested
        .map(|row| get_refund(tx, company, row.response.id, true))
        .transpose()?;
    let mut binding = refund
        .as_ref()
        .filter(|row| row.response.handoff_id != handoff_id)
        .map(|_| "binding_refund_handoff_mismatch");
    let mut mismatch = None;
    if let Some(provider) = provider {
        if refund
            .as_ref()
            .is_some_and(|row| provider.response.id != row.response.id)
        {
            binding = Some("binding_provider_refund_id_reused");
            refund = None;
        } else {
            refund = Some(provider);
        }
    } else if refund.is_none() {
        match &handoff {
            Some(handoff) => {
                let (created, issue) = register_unbound(tx, event, handoff)?;
                refund = Some(created);
                mismatch = issue.map(str::to_owned);
            }
            None => binding = Some("binding_capture_not_uniquely_matched"),
        }
    }

    let mut cancellation = None;
    if let Some(refund) = &mut refund {
        if refund.response.status == RefundStatus::NeedsReview && mismatch.is_none() {
            mismatch = refund.response.failure_code.clone();
        }
        binding = binding_error(&refund.response, handoff_id, handoff.as_ref(), event).or(binding);
        if binding.is_none() {
            let handoff = handoff
                .as_ref()
                .ok_or_else(|| Error::internal("Bound refund has no storefront handoff"))?;
            let order = order
                .as_mut()
                .ok_or_else(|| Error::internal("Bound refund has no sales order"))?;
            cancellation = settle(
                tx,
                refund,
                handoff,
                order,
                evidence.as_ref(),
                event,
                mismatch,
            )?;
        }
    }

    let now = tx.now();
    let observation = Observation {
        id: Uuid::new_v4(),
        company_id: company,
        handoff_id,
        refund_id: refund.as_ref().map(|row| row.response.id),
        provider_refund_id: event.provider_refund_id.clone(),
        event_key: key.clone(),
        webhook_id: event.webhook_id.clone(),
        referenced_capture_id: event.referenced_capture_id.clone(),
        amount_minor: db::checked_minor(event.amount_minor)?,
        currency_code: event.currency_code.clone(),
        result_code: event.result_code.clone(),
        outcome: event.outcome.as_str().into(),
        canonical_sha256: event.canonical_sha256.clone(),
        resolution_code: binding.map(str::to_owned),
        provider_event_at: event.timestamp,
        signature_verified: true,
        financial_journal_id: refund
            .as_ref()
            .and_then(|row| row.response.financial_journal_id),
        received_at: now,
    };
    db::observe(tx, &observation)?;
    Ok(Recorded::New {
        company,
        key,
        cancellation,
    })
}

fn provider_refund(tx: &mut Tx<'_>, company: Uuid, id: &str, lock: bool) -> Result<Option<Refund>> {
    let row = db::by_provider(tx, id, lock)?;
    if row.as_ref().is_some_and(|row| row.company_id != company) {
        return Err(Error::conflict(
            "Payment provider refund ID is already linked to another company",
        ));
    }
    Ok(row)
}

fn existing_event(
    tx: &mut Tx<'_>,
    company: Uuid,
    key: &str,
    event: &ProviderEvent,
) -> Result<Option<StorefrontRefundProviderEventResponse>> {
    let Some(observation) = db::find_event(tx, key, event.webhook_id.as_deref())? else {
        return Ok(None);
    };
    if observation.canonical_sha256 != event.canonical_sha256 {
        return Err(Error::conflict(
            "Payment provider reused a refund event ID with different transaction data",
        ));
    }
    if observation.company_id != company {
        return Err(Error::conflict(
            "Payment provider refund event ID is already linked to another company",
        ));
    }
    event_response(tx, observation, true).map(Some)
}

fn register_unbound(
    tx: &mut Tx<'_>,
    event: &ProviderEvent,
    handoff: &CommerceOrder,
) -> Result<(Refund, Option<&'static str>)> {
    let outstanding = db::outstanding_intents(tx, handoff.id)?;
    let prior = db::for_handoff(tx, handoff.id)?;
    let prior_allocations = sum_allocations(
        prior
            .iter()
            .filter(|row| row.response.status.is_committed())
            .map(|row| &row.response.allocation),
    );
    let (allocation, mismatch) = match allocate_refund_cents(
        &handoff.payload,
        &json!(event.amount_minor),
        &prior_allocations,
    ) {
        Ok(allocation) => (
            allocation,
            (!outstanding.is_empty()).then_some("provider_event_not_correlated_to_local_intent"),
        ),
        Err(error) if error.is(Kind::Validation) => (
            Allocation::new(),
            Some("provider_refund_exceeds_remaining_capture"),
        ),
        Err(error) => return Err(error),
    };
    let refund = Refund {
        company_id: handoff.company_id,
        sales_order_id: handoff.sales_order_id,
        requested_by_user_id: None,
        request_origin: "provider".into(),
        idempotency_key: hex(&Sha256::digest(event.provider_refund_id.as_bytes())),
        sales_order_balance_adjusted: false,
        response: StorefrontRefundResponse {
            id: Uuid::new_v4(),
            handoff_id: Some(handoff.id),
            amount_minor: event.amount_minor,
            provider_amount_minor: Some(event.amount_minor),
            currency_code: event.currency_code.clone(),
            allocation,
            selected_lines: Allocation::new(),
            cancel_order: false,
            status: if mismatch.is_some() {
                RefundStatus::NeedsReview
            } else {
                RefundStatus::Unknown
            },
            provider_outcome: Some(event.outcome),
            provider_refund_id: Some(event.provider_refund_id.clone()),
            provider_result_code: None,
            failure_code: mismatch.map(str::to_owned),
            signature_verified: true,
            financial_journal_id: None,
            created_at: tx.now(),
            completed_at: None,
        },
    };
    db::insert(tx, &refund)?;
    Ok((refund, mismatch))
}

fn settle(
    tx: &mut Tx<'_>,
    refund: &mut Refund,
    handoff: &CommerceOrder,
    order: &mut SalesOrder,
    evidence: Option<&InvoiceEvidence>,
    event: &ProviderEvent,
    mut mismatch: Option<String>,
) -> Result<Option<Cancellation>> {
    let data = &mut refund.response;
    if data.amount_minor != event.amount_minor && mismatch.is_none() {
        mismatch = Some("provider_event_amount_differs_from_intent".into());
    }
    let outcome = ProviderOutcome::advance(data.provider_outcome, event.outcome);
    data.provider_result_code = Some(event.result_code.clone());
    data.signature_verified = true;
    data.provider_amount_minor = Some(event.amount_minor);
    data.provider_outcome = Some(outcome);
    data.provider_refund_id
        .get_or_insert_with(|| event.provider_refund_id.clone());
    data.status = match (mismatch.is_some(), outcome) {
        (false, ProviderOutcome::Succeeded) => RefundStatus::Succeeded,
        (false, ProviderOutcome::Failed) => RefundStatus::Failed,
        (false, ProviderOutcome::Pending) => RefundStatus::Pending,
        _ => RefundStatus::NeedsReview,
    };
    data.failure_code = mismatch;

    let now = tx.now();
    if outcome == ProviderOutcome::Succeeded {
        if data.financial_journal_id.is_none() {
            if let Some(code) =
                ledger_refusal(tx, data, handoff, order, evidence, event.amount_minor)?
            {
                data.status = RefundStatus::NeedsReview;
                data.failure_code.get_or_insert_with(|| code.into());
            } else {
                post_refund(tx, data, order, evidence, event, now)?;
            }
        }
        if !refund.sales_order_balance_adjusted {
            let before = order.clone();
            order.amount_paid =
                (order.amount_paid - money(data.effective_amount())).max(Decimal::ZERO);
            orders::save(tx, &before, order, now)?;
            refund.sales_order_balance_adjusted = true;
        }
    }
    if matches!(
        outcome,
        ProviderOutcome::Succeeded | ProviderOutcome::Failed
    ) {
        data.completed_at.get_or_insert(now);
    }
    let cancellation = (data.status == RefundStatus::Succeeded
        && data.financial_journal_id.is_some()
        && data.cancel_order)
        .then_some(Cancellation {
            handoff: handoff.id,
            refund: data.id,
            actor: refund.requested_by_user_id,
        });
    db::save(tx, refund, now)?;
    Ok(cancellation)
}

fn ledger_refusal(
    tx: &mut Tx<'_>,
    data: &StorefrontRefundResponse,
    handoff: &CommerceOrder,
    order: &SalesOrder,
    evidence: Option<&InvoiceEvidence>,
    amount: i64,
) -> Result<Option<&'static str>> {
    if order.invoice_id.is_some() && evidence.is_none() {
        return Ok(Some("invoice_requires_accepted_return_reconciliation"));
    }
    if order.invoice_id.is_none() && order.amount_paid < money(amount) {
        return Ok(Some("deposit_balance_below_verified_refund"));
    }
    let prior = db::for_handoff(tx, handoff.id)?;
    let exposure = data.exposure()
        + prior
            .iter()
            .map(|row| &row.response)
            .filter(|other| other.id != data.id && other.status.is_committed())
            .map(StorefrontRefundResponse::exposure)
            .sum::<i64>();
    if exposure > i64::from(handoff.captured_amount_minor) {
        return Ok(Some("verified_refund_exceeds_capture"));
    }
    if let Some(evidence) = evidence
        && exposure > credit_limit(evidence)?
    {
        return Ok(Some("verified_refund_exceeds_return_credit"));
    }
    let today = tx.today();
    match books_periods::assert_date_postable(tx, today) {
        Err(error) if error.is(Kind::Conflict) => Ok(Some("refund_date_requires_reconciliation")),
        other => other.map(|()| None),
    }
}

fn post_refund(
    tx: &mut Tx<'_>,
    data: &mut StorefrontRefundResponse,
    order: &SalesOrder,
    evidence: Option<&InvoiceEvidence>,
    event: &ProviderEvent,
    now: Timestamp,
) -> Result<()> {
    let debit = if order.invoice_id.is_some() {
        CODE_AR
    } else {
        CODE_DEPOSITS
    };
    let amount = money(event.amount_minor);
    let memo = format!("Verified Storefront refund {}", event.provider_refund_id);
    let lines = [
        PostingLine::debit(debit, amount),
        PostingLine::credit(CODE_STOREFRONT_CLEARING, amount),
    ];
    data.financial_journal_id = Some(ledger::post(
        tx,
        &Posting::new(JournalDocumentType::Payment, data.id, &memo, &lines)
            .from_source("storefront_refund"),
    )?);
    data.completed_at = Some(now);
    if let Some(evidence) = evidence {
        let mut next = evidence.invoice.clone();
        next.amount_paid = cents(next.amount_paid - amount).max(Decimal::ZERO);
        tax_invoices::save(tx, &evidence.invoice, &next, now)?;
    }
    Ok(())
}

fn finish_cancellation(state: &AppState, company: Uuid, cancel: Cancellation) -> Result<()> {
    let released = state.tx(Some(company), |tx| {
        let handoff = storefront_orders::find(tx, cancel.handoff, company, true)?;
        let mut refund = get_refund(tx, company, cancel.refund, true)?;
        let data = &mut refund.response;
        if handoff.cancelled_at.is_some()
            || !data.cancel_order
            || data.provider_outcome != Some(ProviderOutcome::Succeeded)
            || data.status != RefundStatus::Succeeded
        {
            return Ok(());
        }
        let order = get_sales_order(tx, refund.sales_order_id, true)?;
        let actor = cancel.actor.ok_or_else(|| {
            Error::conflict("Storefront cancellation has no authorized staff actor")
        })?;
        sales_orders::complete_storefront_cancel_after_refund(tx, order, actor)?;
        let now = tx.now();
        db::set_cancelled(tx, handoff.id, now)?;
        storefront_fulfillment::mark_cancelled(tx, &handoff)?;
        if data.failure_code.take().is_some() {
            db::save(tx, &refund, now)?;
        }
        Ok(())
    });
    if released.is_err() {
        state.tx(Some(company), |tx| {
            let mut refund = get_refund(tx, company, cancel.refund, true)?;
            refund.response.status = RefundStatus::NeedsReview;
            refund.response.failure_code = Some("physical_release_requires_staff_review".into());
            let now = tx.now();
            db::save(tx, &refund, now)
        })?;
    }
    Ok(())
}

fn event_response(
    tx: &mut Tx<'_>,
    event: Observation,
    duplicate: bool,
) -> Result<StorefrontRefundProviderEventResponse> {
    let refund = event
        .refund_id
        .map(|id| db::by_id(tx, event.company_id, id, false))
        .transpose()?
        .flatten();
    let handoff = event
        .handoff_id
        .map(|id| orders::handoffs::by_id(tx, id, false))
        .transpose()?
        .flatten();
    let refund = refund.map(|row| row.response);
    let binding_conflict = event.resolution_code.is_some();
    let status = if binding_conflict {
        EventStatus::NeedsReview
    } else {
        refund
            .as_ref()
            .map_or(EventStatus::NeedsReview, |row| row.status.event_status())
    };
    let provider_outcome = refund
        .as_ref()
        .and_then(|row| row.provider_outcome)
        .or_else(|| ProviderOutcome::parse(&event.outcome))
        .ok_or_else(|| Error::internal("Invalid stored provider outcome"))?;
    Ok(StorefrontRefundProviderEventResponse {
        status,
        provider_outcome,
        resolution_code: event.resolution_code,
        request_id: refund.filter(|_| !binding_conflict).map(|row| row.id),
        external_order_id: handoff
            .as_ref()
            .filter(|_| !binding_conflict)
            .map(|row| row.external_order_id.clone()),
        handoff_id: handoff.filter(|_| !binding_conflict).map(|row| row.id),
        amount_minor: event.amount_minor.into(),
        currency_code: event.currency_code,
        provider_refund_id: event.provider_refund_id,
        duplicate,
    })
}
