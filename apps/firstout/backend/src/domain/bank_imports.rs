//! Bank statements, candidate documents and reconciliation requests.

use std::collections::HashMap;

use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use super::{
    bank_match::{RankedMatch, rank_documents},
    error::{Error, Result},
    payments::{PaidDocumentKind, PaymentOpenDocument},
    time::{Timestamp, UtcTimestamp},
};
use crate::text_enum;

pub const RULE_JOURNAL: &str = "bank-rule";
pub const LINE_JOURNAL: &str = "bank-line";

pub fn created_journal(source: Option<&str>) -> bool {
    matches!(source, Some(RULE_JOURNAL | LINE_JOURNAL))
}

#[derive(Debug)]
pub struct BankImport {
    pub id: Uuid,
    pub filename: String,
    pub line_count: i32,
    pub account_id: Uuid,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub closing: BankStatementClosing,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct BankStatementClosing {
    pub closing_balance_zar: Option<Decimal>,
    pub closing_date: Option<NaiveDate>,
}

impl BankStatementClosing {
    pub fn validate(self) -> Result<Self> {
        if self.closing_date.is_some() != self.closing_balance_zar.is_some() {
            return Err(Error::validation(
                "Enter both the closing balance and its date.",
            ));
        }
        Ok(self)
    }
}

#[derive(Debug, Clone)]
pub struct BankLine {
    pub id: Uuid,
    pub import_id: Uuid,
    pub transaction_date: NaiveDate,
    pub description: String,
    pub reference: Option<String>,
    pub amount_zar: Decimal,
    pub matched_payment_id: Option<Uuid>,
    pub matched_journal_id: Option<Uuid>,
    pub excluded_at: Option<UtcTimestamp>,
}

impl BankLine {
    pub fn is_matched(&self) -> bool {
        self.matched_payment_id.is_some() || self.matched_journal_id.is_some()
    }

    pub fn is_unmatched(&self) -> bool {
        !self.is_matched() && self.excluded_at.is_none()
    }

    pub fn require_unmatched(&self) -> Result<()> {
        if self.is_matched() {
            return Err(Error::validation("Line is already matched"));
        }
        if self.excluded_at.is_some() {
            return Err(Error::validation(
                "Restore the excluded line before matching it.",
            ));
        }
        Ok(())
    }

    pub fn rank<'a>(
        &self,
        documents: &'a [PaymentOpenDocument],
        limit: Option<usize>,
    ) -> Vec<RankedMatch<'a>> {
        rank_documents(
            self.amount_zar,
            self.transaction_date,
            &self.description,
            self.reference.as_deref(),
            documents,
            limit,
        )
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BankDocumentSuggestion {
    #[schema(inline)]
    pub kind: PaidDocumentKind,
    pub document_id: Uuid,
    pub document_number: String,
    pub contact_name: String,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub outstanding_zar: Decimal,
    pub confidence: i32,
    pub reason: String,
    pub auto_match: bool,
    pub currency: String,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub outstanding_foreign: Option<Decimal>,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub fx_to_zar: Option<Decimal>,
}

impl BankDocumentSuggestion {
    pub fn new(item: RankedMatch<'_>, auto_match: bool) -> Self {
        let doc = item.document;
        Self {
            kind: doc.kind,
            document_id: doc.document_id,
            document_number: doc.number.clone(),
            contact_name: doc.contact_name.clone(),
            outstanding_zar: doc.outstanding_zar,
            confidence: item.confidence,
            reason: item.reason,
            auto_match,
            currency: doc.currency.clone(),
            outstanding_foreign: Some(doc.outstanding_foreign),
            fx_to_zar: Some(doc.fx_to_zar),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BankLineAllocationResponse {
    pub payment_id: Uuid,
    pub payment_number: Option<String>,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub amount_zar: Decimal,
    pub document_number: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BankImportLineResponse {
    pub id: Uuid,
    pub import_id: Uuid,
    pub transaction_date: NaiveDate,
    pub description: String,
    pub reference: Option<String>,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub amount_zar: Decimal,
    pub matched_payment_id: Option<Uuid>,
    pub excluded_at: Option<UtcTimestamp>,
    pub matched_journal_id: Option<Uuid>,
    pub matched_payment_number: Option<String>,
    pub matched_journal_number: Option<String>,
    pub match_created: bool,
    pub suggested_payment_id: Option<Uuid>,
    pub suggested_payment_number: Option<String>,
    pub suggested_payment_exact: bool,
    pub needs_payment_review: bool,
    pub suggested_rule_id: Option<Uuid>,
    pub suggested_rule_pattern: Option<String>,
    pub suggested_account_code: Option<String>,
    pub suggested_account_name: Option<String>,
    pub suggested_rule_blocked: Option<String>,
    pub document_suggestions: Vec<BankDocumentSuggestion>,
    pub allocations: Vec<BankLineAllocationResponse>,
}

impl From<BankLine> for BankImportLineResponse {
    fn from(line: BankLine) -> Self {
        Self {
            id: line.id,
            import_id: line.import_id,
            transaction_date: line.transaction_date,
            description: line.description,
            reference: line.reference,
            amount_zar: line.amount_zar,
            matched_payment_id: line.matched_payment_id,
            excluded_at: line.excluded_at,
            matched_journal_id: line.matched_journal_id,
            matched_payment_number: None,
            matched_journal_number: None,
            match_created: false,
            suggested_payment_id: None,
            suggested_payment_number: None,
            suggested_payment_exact: false,
            needs_payment_review: false,
            suggested_rule_id: None,
            suggested_rule_pattern: None,
            suggested_account_code: None,
            suggested_account_name: None,
            suggested_rule_blocked: None,
            document_suggestions: Vec::new(),
            allocations: Vec::new(),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BankImportResponse {
    pub id: Uuid,
    pub filename: String,
    pub line_count: i32,
    pub account_id: Uuid,
    pub account_code: String,
    pub account_name: String,
    pub lines: Vec<BankImportLineResponse>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub skipped_duplicate_count: usize,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub closing_balance_zar: Option<Decimal>,
    pub closing_date: Option<NaiveDate>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BankImportSummary {
    pub id: Uuid,
    pub filename: String,
    pub line_count: i32,
    pub matched_count: i64,
    pub unmatched_count: i64,
    pub excluded_count: i64,
    pub account_id: Uuid,
    pub account_code: String,
    pub account_name: String,
    pub created_at: Timestamp,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BankUnmatchedCount {
    pub account_id: Uuid,
    pub account_code: String,
    pub account_name: String,
    pub unmatched_count: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BankStatementBalance {
    pub closing_date: NaiveDate,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub closing_balance_zar: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub books_balance_zar: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub difference_zar: Decimal,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BankMatchCandidate {
    pub id: Uuid,
    pub number: Option<String>,
    pub description: Option<String>,
    pub posted_on: NaiveDate,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub amount_zar: Decimal,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BankMatchCandidates {
    pub payments: Vec<BankMatchCandidate>,
    pub journals: Vec<BankMatchCandidate>,
    pub documents: Vec<BankDocumentSuggestion>,
}

#[derive(Debug, Clone, Copy)]
pub enum MatchTarget {
    Payment(Uuid),
    Journal(Uuid),
}

#[derive(Debug, Clone, Copy)]
pub enum BankDocumentTarget {
    Invoice(Uuid),
    Bill(Uuid),
}

impl BankDocumentTarget {
    pub fn from_pair(invoice: Option<Uuid>, bill: Option<Uuid>) -> Option<Self> {
        match (invoice, bill) {
            (Some(id), None) => Some(Self::Invoice(id)),
            (None, Some(id)) => Some(Self::Bill(id)),
            _ => None,
        }
    }
}

pub struct DocumentMatch {
    pub target: BankDocumentTarget,
    pub difference_account_id: Option<Uuid>,
    pub foreign_amount: Option<Decimal>,
}

pub struct SplitAllocation {
    pub target: BankDocumentTarget,
    pub amount: Decimal,
}

text_enum! {
    pub enum AutoMatchKind: Literal { Invoice = "invoice", Bill = "bill", Payment = "payment" }
}

impl From<PaidDocumentKind> for AutoMatchKind {
    fn from(kind: PaidDocumentKind) -> Self {
        match kind {
            PaidDocumentKind::Invoice => Self::Invoice,
            PaidDocumentKind::Bill => Self::Bill,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AutoMatchPreviewItem {
    pub import_id: Uuid,
    pub line_id: Uuid,
    pub transaction_date: NaiveDate,
    pub description: String,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub amount_zar: Decimal,
    #[schema(inline)]
    pub kind: AutoMatchKind,
    pub document_id: Uuid,
    pub document_number: String,
    pub contact_name: String,
    pub confidence: i32,
    pub reason: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AutoMatchPreview {
    pub matches: Vec<AutoMatchPreviewItem>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AutoMatchTarget {
    pub kind: AutoMatchKind,
    pub document_id: Uuid,
}

impl AutoMatchPreviewItem {
    pub fn target(&self) -> AutoMatchTarget {
        AutoMatchTarget {
            kind: self.kind,
            document_id: self.document_id,
        }
    }

    pub fn document(line: &BankLine, chosen: &RankedMatch<'_>) -> Self {
        Self {
            import_id: line.import_id,
            line_id: line.id,
            transaction_date: line.transaction_date,
            description: line.description.clone(),
            amount_zar: line.amount_zar,
            kind: chosen.document.kind.into(),
            document_id: chosen.document.document_id,
            document_number: chosen.document.number.clone(),
            contact_name: chosen.document.contact_name.clone(),
            confidence: chosen.confidence,
            reason: chosen.reason.clone(),
        }
    }
}

pub struct AutoMatchSelection {
    pub line_ids: Vec<Uuid>,
    pub expected_targets: HashMap<Uuid, AutoMatchTarget>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AutoMatchConfirmResult {
    pub applied: Vec<AutoMatchPreviewItem>,
    pub skipped: Vec<String>,
}
