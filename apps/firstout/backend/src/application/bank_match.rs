//! Reconciliation of payments, journals and open documents with a bank line.

use std::collections::{BTreeSet, HashMap, HashSet};

use rust_decimal::Decimal;
use uuid::Uuid;

use super::{
    bank_imports::{account, line_response, lock_unmatched, require_import},
    payments,
};
use crate::{
    domain::{
        accounts::{Account, CODE_FX},
        bank_imports::{
            AutoMatchConfirmResult, AutoMatchKind, AutoMatchPreview, AutoMatchPreviewItem,
            AutoMatchSelection, BankDocumentSuggestion, BankDocumentTarget, BankImport,
            BankImportLineResponse, BankLine, BankLineAllocationResponse, BankMatchCandidates,
            DocumentMatch, MatchTarget, SplitAllocation,
        },
        bank_match::{normalized_payment_number, payment_reference_tokens, unique_auto_match},
        error::{Error, Found, Result},
        journals::{JournalDocumentType, JournalScope},
        money::{HALF_EVEN, cents, divide, quantize},
        payments::{NewPayment, Payment, PaymentDirection, PaymentOpenDocument},
    },
    infrastructure::db::{
        Tx, accounts, bank_imports as statements, bank_match as movement, bills, journals,
        payments as payment_rows, tax_invoices as invoices,
    },
};

const LINE_NOT_FOUND: &str = "Bank import line not found";
const DEPOSIT_ONLY: &str = "A customer invoice can only match money in.";
const WITHDRAWAL_ONLY: &str = "A supplier bill can only match money out.";
const FOREIGN_DIFFERENCE: &str =
    "A foreign bill settles at the statement's rate, without a difference.";

pub(super) fn open_documents(tx: &mut Tx<'_>) -> Result<Vec<PaymentOpenDocument>> {
    let mut documents = payments::open_documents(tx, PaymentDirection::In)?;
    documents.extend(payments::open_documents(tx, PaymentDirection::Out)?);
    Ok(documents)
}

#[derive(Default)]
pub(super) struct Suggestions {
    referenced: HashMap<String, usize>,
    by_amount: HashMap<Decimal, Vec<movement::SuggestiblePayment>>,
}

#[derive(Default)]
struct PaymentSuggestion<'a> {
    payment: Option<&'a movement::SuggestiblePayment>,
    referenced: bool,
    has_nearby_payment: bool,
}

impl Suggestions {
    pub(super) fn load<'a>(
        tx: &mut Tx<'_>,
        lines: impl IntoIterator<Item = &'a BankLine>,
    ) -> Result<Self> {
        let mut tokens = HashSet::new();
        let mut amounts = HashSet::new();
        for line in lines.into_iter().filter(|line| line.is_unmatched()) {
            tokens.extend(payment_reference_tokens(
                &line.description,
                line.reference.as_deref(),
            ));
            amounts.insert(line.amount_zar.abs());
        }
        let team = tx.team_id()?;
        let mut found = Self::default();
        for number in
            movement::referenced_numbers(tx, team, &tokens.into_iter().collect::<Vec<_>>())?
        {
            *found
                .referenced
                .entry(normalized_payment_number(&number))
                .or_default() += 1;
        }
        for payment in
            movement::suggestion_payments(tx, team, &amounts.into_iter().collect::<Vec<_>>())?
        {
            found
                .by_amount
                .entry(payment.signed_amount())
                .or_default()
                .push(payment);
        }
        Ok(found)
    }

    fn payment<'a>(
        &'a self,
        tx: &mut Tx<'_>,
        line: &BankLine,
        account_id: Uuid,
    ) -> Result<PaymentSuggestion<'a>> {
        if !line.is_unmatched() {
            return Ok(PaymentSuggestion::default());
        }
        let tokens: HashSet<_> =
            payment_reference_tokens(&line.description, line.reference.as_deref()).collect();
        let referenced: usize = tokens
            .iter()
            .filter_map(|token| self.referenced.get(token))
            .sum();
        let candidates = self
            .by_amount
            .get(&line.amount_zar)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let team = tx.team_id()?;
        if referenced != 0 {
            let mut suggestion = PaymentSuggestion {
                referenced: true,
                ..Default::default()
            };
            // Competing, voided and reconciled references prevent automatic document posting.
            if referenced == 1
                && let Some(candidate) = candidates
                    .iter()
                    .find(|p| tokens.contains(&normalized_payment_number(&p.payment_number)))
                && movement::payment_posted(tx, team, account_id, candidate.id, line.amount_zar)?
            {
                suggestion.payment = Some(candidate);
            }
            return Ok(suggestion);
        }
        let mut nearby = PaymentSuggestion::default();
        for candidate in candidates {
            if (candidate.paid_on - line.transaction_date).num_days().abs() <= 3
                && movement::payment_posted(tx, team, account_id, candidate.id, line.amount_zar)?
            {
                if nearby.has_nearby_payment {
                    nearby.payment = None;
                    break;
                }
                nearby.payment = Some(candidate);
                nearby.has_nearby_payment = true;
            }
        }
        Ok(nearby)
    }

    pub(super) fn enrich(
        &self,
        tx: &mut Tx<'_>,
        line: &BankLine,
        account: Uuid,
        documents: &[PaymentOpenDocument],
        response: &mut BankImportLineResponse,
    ) -> Result<()> {
        let payment = self.payment(tx, line, account)?;
        if let Some(suggested) = payment.payment {
            response.suggested_payment_id = Some(suggested.id);
            response.suggested_payment_number = Some(suggested.payment_number.clone());
            response.suggested_payment_exact = payment.referenced;
        }
        let ranked = line.rank(documents, Some(5));
        let auto = unique_auto_match(&ranked).map(|m| m.document.document_id);
        response.needs_payment_review = auto.is_some() && payment.has_nearby_payment;
        let auto = if payment.referenced || response.needs_payment_review {
            None
        } else {
            auto
        };
        response.document_suggestions = ranked
            .into_iter()
            .map(|rank| {
                let auto = Some(rank.document.document_id) == auto;
                BankDocumentSuggestion::new(rank, auto)
            })
            .collect();
        Ok(())
    }
}

pub fn match_candidates(tx: &mut Tx<'_>, import: Uuid, id: Uuid) -> Result<BankMatchCandidates> {
    let (line, account) = statements::line_for_matching(tx, import, id)?.found(LINE_NOT_FOUND)?;
    line.require_unmatched()?;
    let team = tx.team_id()?;
    let (payments, journals) = movement::manual_candidates(tx, team, account, line.amount_zar)?;
    let open = open_documents(tx)?;
    let documents = line
        .rank(&open, None)
        .into_iter()
        .map(|m| BankDocumentSuggestion::new(m, false))
        .collect();
    Ok(BankMatchCandidates {
        payments,
        journals,
        documents,
    })
}

/// Link and read a statement line in the caller's transaction, for playground seeding.
pub fn match_line(
    tx: &mut Tx<'_>,
    import: Uuid,
    id: Uuid,
    target: MatchTarget,
) -> Result<BankImportLineResponse> {
    stage_match_line(tx, import, id, target)?;
    line_response(tx, import, id)
}

/// Link a statement line to an already-posted payment or the eligible side of a journal.
pub fn stage_match_line(
    tx: &mut Tx<'_>,
    import: Uuid,
    id: Uuid,
    target: MatchTarget,
) -> Result<()> {
    let import = require_import(tx, import)?;
    let line = lock_unmatched(tx, import.id, id)?;
    let bank = import.account_id;
    match target {
        MatchTarget::Payment(id) => match_payment(tx, &line, bank, id)?,
        MatchTarget::Journal(id) => {
            let team = tx.team_id()?;
            let linked = movement::journal_target(tx, team, id)?.found("Journal not found")?;
            if let Some(payment) = linked {
                // A void also locks payment first and journal second.
                match_payment(tx, &line, bank, payment)?;
            }
            if !movement::lock_eligible_journal(tx, team, bank, id, line.amount_zar)? {
                return Err(Error::validation(
                    "Journal has no eligible unmatched movement for this bank line",
                ));
            }
            if linked.is_none() {
                let now = tx.now();
                statements::link_journal(tx, line.id, id, now)?;
            }
        }
    }
    Ok(())
}

fn match_payment(tx: &mut Tx<'_>, line: &BankLine, bank: Uuid, id: Uuid) -> Result<()> {
    let payment = payments::lock(tx, id)?;
    if payment.voided_at.is_some() {
        return Err(Error::validation("Payment is voided"));
    }
    if payment.is_reconciled {
        return Err(Error::validation("Payment is already reconciled"));
    }
    let signed = match payment.direction {
        PaymentDirection::In => payment.amount_zar,
        PaymentDirection::Out => -payment.amount_zar,
    };
    if signed != line.amount_zar {
        return Err(Error::validation(format!(
            "Amount mismatch: bank line {} vs payment {signed}",
            line.amount_zar
        )));
    }
    let team = tx.team_id()?;
    if !movement::payment_posted(tx, team, bank, id, line.amount_zar)? {
        return Err(Error::validation(
            "Payment is not posted to this bank account",
        ));
    }
    let now = tx.now();
    let mut matched = payment.clone();
    matched.is_reconciled = true;
    matched.reconciled_at = Some(now);
    statements::link_payment(tx, line.id, id, now)?;
    Ok(payment_rows::save(tx, &payment, &matched, now)?)
}

pub fn match_document(
    tx: &mut Tx<'_>,
    import: Uuid,
    id: Uuid,
    data: DocumentMatch,
) -> Result<BankImportLineResponse> {
    let import = require_import(tx, import)?;
    let line = lock_unmatched(tx, import.id, id)?;
    let bank_abs = cents(line.amount_zar.abs());
    let difference = match data.difference_account_id {
        Some(id) => {
            let difference = account(tx, id)?;
            if difference.id == import.account_id {
                return Err(Error::validation(
                    "Post the difference to an account other than this bank account.",
                ));
            }
            difference.require_bank_coding()?;
            let amount = outstanding_zar(tx, data.target)?;
            if data.foreign_amount.is_some() {
                return Err(Error::validation(FOREIGN_DIFFERENCE));
            }
            Some((difference, amount))
        }
        None => None,
    };
    let amount = difference.as_ref().map_or(bank_abs, |(_, amount)| *amount);
    let planned = prepare_payment(tx, &line, data.target, amount, data.foreign_amount)?;
    let reconciled = stage_reconciliation(tx, &line, &import, vec![planned])?;
    if let Some((difference, _)) = difference.filter(|(_, amount)| *amount != bank_abs) {
        post_difference(
            tx,
            reconciled.first_id,
            import.account_id,
            bank_abs,
            &difference,
        )?;
    }
    Ok(reconciled.response(line))
}

fn outstanding_zar(tx: &mut Tx<'_>, target: BankDocumentTarget) -> Result<Decimal> {
    match target {
        BankDocumentTarget::Invoice(id) => {
            let invoice = invoices::lock(tx, id)?.found("Invoice not found")?;
            payments::invoice_owing(tx, &invoice)
        }
        BankDocumentTarget::Bill(id) => {
            let bill = bills::lock(tx, id)?.found("Bill not found")?;
            if !bill.currency.eq_ignore_ascii_case("ZAR") {
                return Err(Error::validation(FOREIGN_DIFFERENCE));
            }
            Ok(cents(bill.amount_foreign - bill.amount_paid_foreign))
        }
    }
}

fn post_difference(
    tx: &mut Tx<'_>,
    payment: Uuid,
    bank: Uuid,
    bank_abs: Decimal,
    account: &Account,
) -> Result<()> {
    let entries = journals::list_posted_for_document(
        tx,
        JournalDocumentType::Payment,
        payment,
        JournalScope::All,
    )?;
    let entry = entries
        .first()
        .ok_or_else(|| Error::internal("Missing payment journal"))?;
    let bank_line = entry
        .lines
        .iter()
        .find(|line| line.account_id == bank)
        .ok_or_else(|| Error::internal("Missing bank side of payment journal"))?;
    let debit = bank_line.debit_zar > Decimal::ZERO;
    movement::update_bank_side(tx, bank_line.id, debit, bank_abs)?;
    ledger_difference_account(tx, account.id)?;
    let (debits, credits) = entry.totals();
    let imbalance = debits - credits
        + if debit {
            bank_abs - bank_line.debit_zar
        } else {
            bank_line.credit_zar - bank_abs
        };
    Ok(movement::insert_difference(
        tx, entry.id, account.id, imbalance,
    )?)
}

fn ledger_difference_account(tx: &mut Tx<'_>, id: Uuid) -> Result<()> {
    let team = tx.team_id()?;
    accounts::lock_for_posting(tx, team, &[id])?
        .pop()
        .found("Account not found")?
        .require_postable()
}

pub fn split_line(
    tx: &mut Tx<'_>,
    import: Uuid,
    id: Uuid,
    allocations: &[SplitAllocation],
) -> Result<BankImportLineResponse> {
    let import = require_import(tx, import)?;
    let line = lock_unmatched(tx, import.id, id)?;
    let bank_abs = cents(line.amount_zar.abs());
    let overflow = || Error::internal("Bank split amount overflow");
    let total = allocations.iter().try_fold(Decimal::ZERO, |total, part| {
        total.checked_add(cents(part.amount)).ok_or_else(overflow)
    })?;
    if bank_abs != cents(total) {
        return Err(Error::validation(format!(
            "Split amounts must add up to the bank line of {bank_abs}."
        )));
    }
    let money_in = line.amount_zar > Decimal::ZERO;
    let mut ids = Vec::new();
    let mut totals = HashMap::new();
    for part in allocations {
        let id = match part.target {
            BankDocumentTarget::Invoice(id) if money_in => id,
            BankDocumentTarget::Bill(id) if !money_in => id,
            _ => continue,
        };
        let total = totals.entry(id).or_insert_with(|| {
            ids.push(id);
            Decimal::ZERO
        });
        *total = cents(total.checked_add(cents(part.amount)).ok_or_else(overflow)?);
    }
    if money_in {
        movement::lock_targets(tx, &[], &ids, &[])?;
    } else {
        movement::lock_targets(tx, &[], &[], &ids)?;
    }
    for id in ids {
        let amount = totals[&id];
        let (remaining, number) = if money_in {
            let invoice = invoices::by_id(tx, id)?.found("Invoice not found")?;
            (
                payments::invoice_owing(tx, &invoice)?,
                invoice.invoice_number,
            )
        } else {
            let bill = bills::by_id(tx, id)?.found("Bill not found")?;
            if !bill.currency.eq_ignore_ascii_case("ZAR") {
                return Err(Error::validation(
                    "Split a foreign bill from the single match, not a split.",
                ));
            }
            (
                cents(bill.amount_foreign - bill.amount_paid_foreign),
                bill.bill_number,
            )
        };
        if amount > remaining {
            return Err(Error::validation(format!(
                "Split is more than the {remaining} still owing on {number}."
            )));
        }
    }
    let mut planned = Vec::new();
    for allocation in allocations {
        match allocation.target {
            BankDocumentTarget::Bill(_) if money_in => {
                return Err(Error::validation(
                    "Money in can only be split across customer invoices.",
                ));
            }
            BankDocumentTarget::Invoice(_) if !money_in => {
                return Err(Error::validation(
                    "Money out can only be split across supplier bills.",
                ));
            }
            _ => {}
        }
        let payment =
            prepare_payment(tx, &line, allocation.target, cents(allocation.amount), None)?;
        payments::validate(tx, &payment.0)?;
        planned.push(payment);
    }
    Ok(stage_reconciliation(tx, &line, &import, planned)?.response(line))
}

type PlannedPayment = (NewPayment, String);

fn prepare_payment(
    tx: &mut Tx<'_>,
    line: &BankLine,
    target: BankDocumentTarget,
    amount: Decimal,
    foreign_amount: Option<Decimal>,
) -> Result<PlannedPayment> {
    match target {
        BankDocumentTarget::Invoice(id) => {
            if line.amount_zar <= Decimal::ZERO {
                return Err(Error::validation(DEPOSIT_ONLY));
            }
            // Python returns here before checking foreign_amount.
            let invoice = invoices::by_id(tx, id)?.found("Invoice not found")?;
            Ok((
                NewPayment::for_invoice(id, amount, line.transaction_date),
                invoice.invoice_number,
            ))
        }
        BankDocumentTarget::Bill(id) => {
            if line.amount_zar >= Decimal::ZERO {
                return Err(Error::validation(WITHDRAWAL_ONLY));
            }
            let bill = bills::by_id(tx, id)?.found("Bill not found")?;
            let (amount, fx_to_zar) = if !bill.currency.eq_ignore_ascii_case("ZAR") {
                let foreign =
                    cents(foreign_amount.unwrap_or(bill.amount_foreign - bill.amount_paid_foreign));
                if foreign <= Decimal::ZERO {
                    return Err(Error::validation("Bill is already fully paid"));
                }
                let rate = divide(amount, foreign)
                    .ok_or_else(|| Error::internal("Bank match exchange rate overflow"))?;
                (foreign, quantize(rate, 6, HALF_EVEN))
            } else if foreign_amount.is_some() {
                return Err(Error::validation(
                    "A foreign amount only applies to a foreign bill.",
                ));
            } else {
                (amount, bill.fx_to_zar)
            };
            Ok((
                NewPayment {
                    bill_id: Some(id),
                    fx_to_zar: Some(fx_to_zar),
                    ..NewPayment::new(
                        PaymentDirection::Out,
                        amount,
                        bill.currency,
                        line.transaction_date,
                    )
                },
                bill.bill_number,
            ))
        }
    }
}

struct Reconciliation {
    first_id: Uuid,
    first_number: String,
    allocations: Vec<BankLineAllocationResponse>,
}

impl Reconciliation {
    /// Return the payments from this write even if a later request unmatches the line.
    fn response(self, line: BankLine) -> BankImportLineResponse {
        let mut response = BankImportLineResponse::from(line);
        response.matched_payment_id = Some(self.first_id);
        response.matched_payment_number = Some(self.first_number);
        response.match_created = true;
        response.allocations = self.allocations;
        response
    }
}

fn stage_reconciliation(
    tx: &mut Tx<'_>,
    line: &BankLine,
    import: &BankImport,
    planned: Vec<PlannedPayment>,
) -> Result<Reconciliation> {
    let bank = account(tx, import.account_id)?;
    let user = Some(tx.user_id()?);
    let now = tx.now();
    let single = planned.len() == 1;
    let bank_abs = cents(line.amount_zar.abs());
    let mut first = None;
    let mut allocations = Vec::with_capacity(planned.len());
    for (new, number) in planned {
        let payment = payments::stage(tx, &new, user, &bank.code)?;
        let mut matched = Payment {
            is_reconciled: true,
            reconciled_at: Some(now),
            ..payment.clone()
        };
        if single && payment.currency != "ZAR" && payment.amount_zar != bank_abs {
            matched.fx_gain_loss_zar =
                cents(payment.fx_gain_loss_zar + payment.amount_zar - bank_abs);
            matched.amount_zar = bank_abs;
            let fx =
                accounts::by_code(tx, CODE_FX)?.found(&format!("Account {CODE_FX} not found"))?;
            post_difference(tx, payment.id, bank.id, bank_abs, &fx)?;
        }
        let updated = tx.now();
        payment_rows::save(tx, &payment, &matched, updated)?;
        if first.is_none() {
            statements::link_payment(tx, line.id, payment.id, updated)?;
            first = Some((payment.id, payment.payment_number));
        }
        statements::add_allocation(
            tx,
            line.id,
            payment.id,
            matched.amount_zar,
            &number,
            updated,
        )?;
        allocations.push(BankLineAllocationResponse {
            payment_id: payment.id,
            payment_number: None,
            amount_zar: matched.amount_zar,
            document_number: Some(number),
        });
    }
    let (first_id, first_number) =
        first.ok_or_else(|| Error::internal("No payment staged for reconciliation"))?;
    Ok(Reconciliation {
        first_id,
        first_number,
        allocations,
    })
}

fn auto_candidate(
    tx: &mut Tx<'_>,
    line: &BankLine,
    documents: &[PaymentOpenDocument],
    payment: &PaymentSuggestion<'_>,
) -> Result<Option<AutoMatchPreviewItem>> {
    if payment.referenced {
        let Some(payment) = payment.payment else {
            return Ok(None);
        };
        let contact_name = payments::list_by_ids(tx, &[payment.id])?
            .pop()
            .and_then(|payment| payment.party_name)
            .unwrap_or_default();
        return Ok(Some(AutoMatchPreviewItem {
            import_id: line.import_id,
            line_id: line.id,
            transaction_date: line.transaction_date,
            description: line.description.clone(),
            amount_zar: line.amount_zar,
            kind: AutoMatchKind::Payment,
            document_id: payment.id,
            document_number: payment.payment_number.clone(),
            contact_name,
            confidence: 100,
            reason: "exact payment number and amount".into(),
        }));
    }
    if payment.has_nearby_payment {
        return Ok(None);
    }
    let ranked = line.rank(documents, Some(5));
    Ok(unique_auto_match(&ranked).map(|rank| AutoMatchPreviewItem::document(line, rank)))
}

pub fn auto_preview(tx: &mut Tx<'_>, account: Option<Uuid>) -> Result<AutoMatchPreview> {
    let lines = statements::unmatched(tx, account)?;
    let suggestions = Suggestions::load(tx, lines.iter().map(|(line, _)| line))?;
    let documents = open_documents(tx)?;
    let mut matches = Vec::new();
    for (line, account) in lines {
        let payment = suggestions.payment(tx, &line, account)?;
        matches.extend(auto_candidate(tx, &line, &documents, &payment)?);
    }
    Ok(AutoMatchPreview { matches })
}

pub fn auto_confirm(
    tx: &mut Tx<'_>,
    selection: AutoMatchSelection,
) -> Result<AutoMatchConfirmResult> {
    let mut locked = HashMap::new();
    let ids: BTreeSet<_> = selection
        .line_ids
        .iter()
        .copied()
        .filter(|id| selection.expected_targets.contains_key(id))
        .collect();
    let has_previews = !ids.is_empty();
    for id in ids {
        if let Some(line) = statements::lock_line(tx, None, id)? {
            locked.insert(id, line);
        }
    }
    let suggestions = Suggestions::load(tx, locked.values())?;
    let mut documents = if has_previews {
        open_documents(tx)?
    } else {
        Vec::new()
    };
    let mut result = AutoMatchConfirmResult {
        applied: Vec::new(),
        skipped: Vec::new(),
    };
    let mut planned = Vec::new();
    let mut selected_lines = HashSet::new();
    let mut selected_payments = HashSet::new();
    for id in selection.line_ids {
        let Some(expected) = selection.expected_targets.get(&id) else {
            result.skipped.push(format!(
                "{id}: A previewed target is required. Refresh the preview."
            ));
            continue;
        };
        let Some(line) = locked
            .get(&id)
            .filter(|line| line.is_unmatched() && !selected_lines.contains(&id))
        else {
            result.skipped.push(format!("{id} is no longer unmatched"));
            continue;
        };
        let import = require_import(tx, line.import_id)?;
        let payment = suggestions.payment(tx, line, import.account_id)?;
        let Some(chosen) = auto_candidate(tx, line, &documents, &payment)? else {
            let refusal = if payment.has_nearby_payment {
                "Match skipped. Manually review the nearby payments."
            } else {
                "The previewed target is no longer eligible."
            };
            result
                .skipped
                .push(format!("{}: {refusal}", line.description));
            continue;
        };
        if chosen.target() != *expected {
            result.skipped.push(format!(
                "{}: The match target changed. Refresh the preview.",
                line.description
            ));
            continue;
        }
        if chosen.kind == AutoMatchKind::Payment {
            if !selected_payments.insert(chosen.document_id) {
                result
                    .skipped
                    .push(format!("{id} references a payment already selected"));
                continue;
            }
        } else {
            documents.retain(|doc| doc.document_id != chosen.document_id);
        }
        planned.push((line, import, chosen));
        selected_lines.insert(id);
    }
    let targets = |kind| {
        planned
            .iter()
            .filter(|(_, _, item)| item.kind == kind)
            .map(|(_, _, item)| item.document_id)
            .collect::<Vec<_>>()
    };
    movement::lock_targets(
        tx,
        &selected_payments.into_iter().collect::<Vec<_>>(),
        &targets(AutoMatchKind::Invoice),
        &targets(AutoMatchKind::Bill),
    )?;
    let mut validated = Vec::new();
    for (line, _, item) in &planned {
        let target = match item.kind {
            AutoMatchKind::Payment => continue,
            AutoMatchKind::Invoice => BankDocumentTarget::Invoice(item.document_id),
            AutoMatchKind::Bill => BankDocumentTarget::Bill(item.document_id),
        };
        let payment = prepare_payment(tx, line, target, cents(line.amount_zar.abs()), None)?;
        payments::validate(tx, &payment.0)?;
        validated.push((line.id, payment));
    }
    let mut validated: HashMap<_, _> = validated.into_iter().collect();
    for (line, import, item) in planned {
        if item.kind == AutoMatchKind::Payment {
            match_payment(tx, line, import.account_id, item.document_id)?;
        } else {
            let payment = validated
                .remove(&line.id)
                .ok_or_else(|| Error::internal("Missing validated bank match"))?;
            stage_reconciliation(tx, line, &import, vec![payment])?;
        }
        result.applied.push(item);
    }
    Ok(result)
}
