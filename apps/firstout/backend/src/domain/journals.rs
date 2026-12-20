//! Journals: balanced double entries in rand, and what may be done to them.

use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use super::{
    error::{Error, Result},
    money::cents,
    time::Timestamp,
};
use crate::text_enum;

text_enum! {
    pub enum JournalDocumentType {
        Invoice = "invoice",
        CreditNote = "credit_note",
        Bill = "bill",
        Payment = "payment",
        StockAdjustment = "stock_adjustment",
        Manual = "manual",
    }
}

text_enum! {
    pub enum JournalStatus { Draft = "draft", Posted = "posted", Voided = "voided" }
}

/// Which journals a reader may see. Get the caller's with `application::ledger::journal_scope`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum JournalScope {
    #[default]
    All,
    /// For readers without `stock.cost.view`: leaves out every journal with a line on
    /// Inventory (cost of sales, stock adjustments, returns to stock and their reversals).
    /// Supplier bills stay, as their amounts are readable anyway.
    WithoutStockCost,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Journal {
    pub id: Uuid,
    pub document_type: JournalDocumentType,
    pub document_id: Uuid,
    pub memo: Option<String>,
    pub status: JournalStatus,
    pub source: Option<String>,
    pub journal_number: Option<String>,
    pub entry_date: NaiveDate,
    /// The journal that reversed this one.
    pub voided_by_id: Option<Uuid>,
    pub created_at: Timestamp,
    pub lines: Vec<JournalLine>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = JournalLineResponse)]
pub struct JournalLine {
    pub id: Uuid,
    pub account_id: Uuid,
    pub account_code: String,
    pub account_name: String,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub debit_zar: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub credit_zar: Decimal,
}

impl Journal {
    /// Debits and credits. `0` without lines, else two decimals.
    pub fn totals(&self) -> (Decimal, Decimal) {
        (
            self.lines.iter().map(|line| line.debit_zar).sum(),
            self.lines.iter().map(|line| line.credit_zar).sum(),
        )
    }

    /// The number as a sentence shows it.
    pub fn label(&self) -> &str {
        self.journal_number.as_deref().unwrap_or("None")
    }

    /// Every account of the journal, once.
    pub fn account_ids(&self) -> Vec<Uuid> {
        distinct(self.lines.iter().map(|line| line.account_id))
    }

    pub fn require_draft(&self, refusal: &str) -> Result<()> {
        if self.status != JournalStatus::Draft {
            return Err(Error::validation(refusal));
        }
        Ok(())
    }

    /// Whether staff may void it. `reverses` is the journal this one reversed, if any.
    pub fn require_voidable(&self, reverses: Option<&ReversedJournal>) -> Result<()> {
        if self.document_type != JournalDocumentType::Manual {
            return Err(Error::validation("Only manual journals can be voided"));
        }
        if self.status != JournalStatus::Posted {
            return Err(Error::validation("Only posted journals can be voided"));
        }
        if let Some(original) = reverses {
            // Voiding a reversal would put the original's money back while it reads Voided.
            let original = original.journal_number.as_deref().unwrap_or("None");
            return Err(Error::validation(format!(
                "{} reverses {original} and cannot be reversed. \
                 To bring {original} back, copy it to a new journal.",
                self.label()
            )));
        }
        Ok(())
    }
}

/// The journal a void's reversing entry reversed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReversedJournal {
    pub id: Uuid,
    pub journal_number: Option<String>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct JournalListItem {
    pub id: Uuid,
    pub document_type: JournalDocumentType,
    pub document_id: Uuid,
    pub memo: Option<String>,
    pub status: JournalStatus,
    pub source: Option<String>,
    pub journal_number: Option<String>,
    pub entry_date: NaiveDate,
    pub voided_by_id: Option<Uuid>,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub debit_total_zar: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub credit_total_zar: Decimal,
    pub created_at: Timestamp,
}

impl From<Journal> for JournalListItem {
    fn from(journal: Journal) -> Self {
        let (debit_total_zar, credit_total_zar) = journal.totals();
        Self {
            id: journal.id,
            document_type: journal.document_type,
            document_id: journal.document_id,
            memo: journal.memo,
            status: journal.status,
            source: journal.source,
            journal_number: journal.journal_number,
            entry_date: journal.entry_date,
            voided_by_id: journal.voided_by_id,
            debit_total_zar,
            credit_total_zar,
            created_at: journal.created_at,
        }
    }
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct JournalResponse {
    pub id: Uuid,
    pub document_type: JournalDocumentType,
    pub document_id: Uuid,
    pub memo: Option<String>,
    pub status: JournalStatus,
    pub source: Option<String>,
    pub journal_number: Option<String>,
    pub entry_date: NaiveDate,
    pub voided_by_id: Option<Uuid>,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub debit_total_zar: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub credit_total_zar: Decimal,
    pub lines: Vec<JournalLine>,
    pub created_at: Timestamp,
    /// Set on the reversing entry a void posted: the journal it reverses.
    pub reverses_id: Option<Uuid>,
    pub reverses_number: Option<String>,
}

impl JournalResponse {
    pub fn new(journal: Journal, reverses: Option<ReversedJournal>) -> Self {
        let (debit_total_zar, credit_total_zar) = journal.totals();
        let (reverses_id, reverses_number) = match reverses {
            Some(original) => (Some(original.id), original.journal_number),
            None => (None, None),
        };
        Self {
            id: journal.id,
            document_type: journal.document_type,
            document_id: journal.document_id,
            memo: journal.memo,
            status: journal.status,
            source: journal.source,
            journal_number: journal.journal_number,
            entry_date: journal.entry_date,
            voided_by_id: journal.voided_by_id,
            debit_total_zar,
            credit_total_zar,
            lines: journal.lines,
            created_at: journal.created_at,
            reverses_id,
            reverses_number,
        }
    }
}

/// A journal row to insert.
#[derive(Debug, Clone)]
pub struct NewJournal<'a> {
    pub id: Uuid,
    pub document_type: JournalDocumentType,
    pub document_id: Uuid,
    pub memo: Option<&'a str>,
    pub status: JournalStatus,
    pub source: Option<&'a str>,
    pub journal_number: Option<&'a str>,
    pub entry_date: NaiveDate,
}

/// An amount for one account, by its ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AccountAmount {
    pub account_id: Uuid,
    pub debit: Decimal,
    pub credit: Decimal,
}

/// Each account of some lines, once.
pub fn account_ids(lines: &[AccountAmount]) -> Vec<Uuid> {
    distinct(lines.iter().map(|line| line.account_id))
}

fn distinct(ids: impl Iterator<Item = Uuid>) -> Vec<Uuid> {
    let mut ids: Vec<Uuid> = ids.collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

/// A journal written by hand, by an import or from a bank line.
#[derive(Debug, Clone)]
pub struct ManualJournal {
    pub entry_date: NaiveDate,
    pub memo: Option<String>,
    pub source: String,
    pub status: JournalStatus,
    pub lines: Vec<AccountAmount>,
}

/// The lines in cents, when each is a debit or a credit and both sides are equal.
pub fn balanced_lines(lines: &[AccountAmount]) -> Result<Vec<AccountAmount>> {
    if lines.len() < 2 {
        return Err(Error::validation("Journal must have at least two lines"));
    }
    let lines: Vec<AccountAmount> = lines
        .iter()
        .map(|line| AccountAmount {
            debit: cents(line.debit),
            credit: cents(line.credit),
            ..*line
        })
        .collect();
    if !lines
        .iter()
        .all(|line| is_one_sided(line.debit, line.credit))
    {
        return Err(Error::validation(
            "Each line must be debit or credit, not both",
        ));
    }
    require_balance(lines.iter().map(|line| line.debit - line.credit))?;
    Ok(lines)
}

/// An amount above zero on exactly one side.
pub fn is_one_sided(debit: Decimal, credit: Decimal) -> bool {
    (debit > Decimal::ZERO && credit.is_zero()) || (credit > Decimal::ZERO && debit.is_zero())
}

fn require_balance(nets: impl Iterator<Item = Decimal>) -> Result<()> {
    if nets.sum::<Decimal>().is_zero() {
        Ok(())
    } else {
        Err(Error::validation("Journal entry must balance"))
    }
}

/// One line of a system posting, by account code. Python's `(code, debit, credit)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostingLine {
    pub code: String,
    pub debit: Decimal,
    pub credit: Decimal,
}

impl PostingLine {
    pub fn debit(code: impl Into<String>, amount: Decimal) -> Self {
        Self {
            code: code.into(),
            debit: amount,
            credit: Decimal::ZERO,
        }
    }

    pub fn credit(code: impl Into<String>, amount: Decimal) -> Self {
        Self {
            code: code.into(),
            debit: Decimal::ZERO,
            credit: amount,
        }
    }
}

/// One line per account, in order of first use, with its net on one side. Accounts that net
/// to zero disappear.
pub fn collapse(lines: &[PostingLine]) -> Vec<PostingLine> {
    let mut nets: Vec<(&str, Decimal)> = Vec::new();
    for line in lines {
        let net = line.debit - line.credit;
        match nets.iter_mut().find(|(code, _)| *code == line.code) {
            Some((_, total)) => *total += net,
            None => nets.push((&line.code, net)),
        }
    }
    nets.into_iter()
        .filter(|(_, net)| !net.is_zero())
        .map(|(code, net)| {
            if net > Decimal::ZERO {
                PostingLine::debit(code, net)
            } else {
                PostingLine::credit(code, -net)
            }
        })
        .collect()
}

/// A journal the system posts for a document. Hand it to `application::ledger::post`.
#[derive(Debug, Clone)]
pub struct Posting<'a> {
    pub document_type: JournalDocumentType,
    pub document_id: Uuid,
    pub memo: &'a str,
    pub lines: &'a [PostingLine],
    /// `None` is the shop's today.
    pub entry_date: Option<NaiveDate>,
    pub source: Option<&'a str>,
}

impl<'a> Posting<'a> {
    pub fn new(
        document_type: JournalDocumentType,
        document_id: Uuid,
        memo: &'a str,
        lines: &'a [PostingLine],
    ) -> Self {
        Self {
            document_type,
            document_id,
            memo,
            lines,
            entry_date: None,
            source: None,
        }
    }

    pub fn on(mut self, entry_date: NaiveDate) -> Self {
        self.entry_date = Some(entry_date);
        self
    }

    pub fn from_source(mut self, source: &'a str) -> Self {
        self.source = Some(source);
        self
    }

    pub fn require_balance(&self) -> Result<()> {
        require_balance(self.lines.iter().map(|line| line.debit - line.credit))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(text: &str) -> Decimal {
        text.parse().unwrap()
    }

    fn lines(amounts: &[(&str, &str)]) -> Vec<AccountAmount> {
        let line = |(debit, credit): &(&str, &str)| AccountAmount {
            account_id: Uuid::nil(),
            debit: d(debit),
            credit: d(credit),
        };
        amounts.iter().map(line).collect()
    }

    fn refusal(amounts: &[(&str, &str)]) -> String {
        balanced_lines(&lines(amounts)).unwrap_err().to_string()
    }

    #[test]
    fn manual_lines_are_rounded_half_up_before_they_are_compared() {
        let amounts = lines(&[("10.005", "0"), ("0", "10.01")]);
        let rounded = balanced_lines(&amounts).unwrap();
        assert_eq!(rounded[0].debit.to_string(), "10.01");
        assert_eq!(rounded[0].credit.to_string(), "0.00");
    }

    #[test]
    fn manual_lines_must_be_one_sided_and_balance() {
        let one_sided = "Each line must be debit or credit, not both";
        assert_eq!(
            refusal(&[("1", "0")]),
            "Journal must have at least two lines"
        );
        for line in [("1", "1"), ("0", "0"), ("-1", "0"), ("0.004", "0")] {
            assert_eq!(refusal(&[line, ("0", "1")]), one_sided, "{line:?}");
        }
        assert_eq!(
            refusal(&[("1", "0"), ("0", "0.99")]),
            "Journal entry must balance"
        );
    }

    #[test]
    fn collapse_nets_each_account_in_order_of_first_use() {
        let posted = [
            PostingLine::debit("5000", d("10.00")),
            PostingLine::credit("1300", d("10.00")),
            PostingLine::credit("5000", d("4.00")),
            PostingLine::debit("1300", d("4.00")),
            PostingLine::debit("2200", d("1.00")),
            PostingLine::credit("2200", d("1.00")),
        ];
        assert_eq!(
            collapse(&posted),
            [
                PostingLine::debit("5000", d("6.00")),
                PostingLine::credit("1300", d("6.00")),
            ]
        );
    }

    #[test]
    fn totals_keep_two_decimals() {
        let total: Decimal = [d("0.00"), d("0.00")].into_iter().sum();
        assert_eq!(total.to_string(), "0.00");
        let total: Decimal = [d("0.00"), d("100.00")].into_iter().sum();
        assert_eq!(total.to_string(), "100.00");
    }
}
