//! Payments: money in from customers and out to suppliers, and the documents it settles.

use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use super::{
    accounts::{CODE_AP, CODE_FX},
    document_template::DocumentKind,
    error::{Error, Result},
    journals::PostingLine,
    pricing::two_decimals,
    printed_document::{DocumentData, DocumentParty, DocumentStatus, Row},
    tax_invoices::{TaxInvoice, settlement_rows},
    time::{Timestamp, UtcTimestamp},
};
use crate::text_enum;

text_enum! {
    /// `In` from a customer, `Out` to a supplier.
    pub enum PaymentDirection: Literal { In = "in", Out = "out" }
}

text_enum! {
    /// How staff say they were paid.
    pub enum PaymentMethod: Literal { Eft = "eft", Card = "card", Cash = "cash", Other = "other" }
}

text_enum! {
    /// How a stored payment was made; `Deposit` comes from laybys and orders only.
    pub enum PaymentTender: Literal {
        Cash = "cash",
        Card = "card",
        Deposit = "deposit",
        Eft = "eft",
        Other = "other",
    }
}

impl From<PaymentMethod> for PaymentTender {
    fn from(method: PaymentMethod) -> Self {
        match method {
            PaymentMethod::Eft => Self::Eft,
            PaymentMethod::Card => Self::Card,
            PaymentMethod::Cash => Self::Cash,
            PaymentMethod::Other => Self::Other,
        }
    }
}

impl PaymentTender {
    fn label(self) -> &'static str {
        match self {
            Self::Eft => "EFT",
            Self::Card => "Card",
            Self::Cash => "Cash",
            Self::Deposit => "Deposit",
            Self::Other => "Other",
        }
    }
}

/// A payment settles one invoice or one bill, or belongs to a customer or supplier and is
/// allocated to several of their documents.
#[derive(Debug, Clone, PartialEq)]
pub struct Payment {
    pub id: Uuid,
    pub payment_number: String,
    pub direction: PaymentDirection,
    pub invoice_id: Option<Uuid>,
    pub bill_id: Option<Uuid>,
    pub customer_id: Option<Uuid>,
    pub supplier_id: Option<Uuid>,
    pub bank_account_code: Option<String>,
    pub amount: Decimal,
    pub currency: String,
    pub fx_to_zar: Decimal,
    pub amount_zar: Decimal,
    /// The booked rand that was cleared less the rand that was paid.
    pub fx_gain_loss_zar: Decimal,
    pub paid_on: NaiveDate,
    pub tender: Option<PaymentTender>,
    pub reference: Option<String>,
    pub is_reconciled: bool,
    pub reconciled_at: Option<Timestamp>,
    pub voided_at: Option<UtcTimestamp>,
    pub voided_by_id: Option<Uuid>,
    pub void_reason: Option<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    /// In the order of their IDs.
    pub allocations: Vec<PaymentAllocation>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PaymentAllocation {
    pub id: Uuid,
    pub invoice_id: Option<Uuid>,
    pub bill_id: Option<Uuid>,
    /// In the payment's currency.
    pub amount: Decimal,
    /// Its part of the rand that was paid.
    pub amount_zar: Decimal,
    /// The booked rand it took off the document.
    pub cleared_zar: Decimal,
    /// Set when money on account was applied later.
    pub applied_on: Option<NaiveDate>,
    pub reversed_at: Option<UtcTimestamp>,
}

impl PaymentAllocation {
    /// Money on account applied to an invoice, and not undone since.
    pub fn is_active_application(&self) -> bool {
        self.applied_on.is_some() && self.reversed_at.is_none()
    }
}

impl Payment {
    /// A customer's money that no invoice has taken yet.
    pub fn amount_on_account(&self) -> Decimal {
        if self.customer_id.is_none() || self.voided_at.is_some() {
            return Decimal::ZERO;
        }
        let taken = self
            .allocations
            .iter()
            .filter(|row| row.reversed_at.is_none());
        self.amount - taken.map(|row| row.amount).sum::<Decimal>()
    }
}

/// Only the payments of these documents or this customer.
#[derive(Debug, Clone, Copy, Default)]
pub struct PaymentFilter {
    pub invoice_id: Option<Uuid>,
    pub bill_id: Option<Uuid>,
    pub customer_id: Option<Uuid>,
}

/// A payment to record.
#[derive(Debug, Clone)]
pub struct NewPayment {
    pub direction: PaymentDirection,
    pub invoice_id: Option<Uuid>,
    pub bill_id: Option<Uuid>,
    /// A customer or supplier, with `allocations` to their documents.
    pub party_id: Option<Uuid>,
    /// Documents and amounts.
    pub allocations: Option<Vec<(Uuid, Decimal)>>,
    pub amount: Decimal,
    pub currency: String,
    pub fx_to_zar: Option<Decimal>,
    pub paid_on: NaiveDate,
    pub tender: Option<PaymentTender>,
    pub reference: Option<String>,
}

impl NewPayment {
    /// The rest is empty: `NewPayment { invoice_id, ..NewPayment::new(..) }`.
    pub fn new(
        direction: PaymentDirection,
        amount: Decimal,
        currency: impl Into<String>,
        paid_on: NaiveDate,
    ) -> Self {
        Self {
            direction,
            invoice_id: None,
            bill_id: None,
            party_id: None,
            allocations: None,
            amount,
            currency: currency.into(),
            fx_to_zar: None,
            paid_on,
            tender: None,
            reference: None,
        }
    }

    /// A receipt in rand for one invoice.
    pub fn for_invoice(invoice_id: Uuid, amount: Decimal, paid_on: NaiveDate) -> Self {
        Self {
            invoice_id: Some(invoice_id),
            ..Self::new(PaymentDirection::In, amount, "ZAR", paid_on)
        }
    }
}

/// The journal lines of money out: the booked amounts off Accounts payable, the bank, and the
/// difference as an exchange gain or loss.
pub fn outgoing_lines(
    bank_account_code: &str,
    settlement_zar: Decimal,
    booked: &[Decimal],
) -> Vec<PostingLine> {
    let mut lines: Vec<PostingLine> = booked
        .iter()
        .map(|cleared| PostingLine::debit(CODE_AP, *cleared))
        .collect();
    lines.push(PostingLine::credit(bank_account_code, settlement_zar));
    let difference = settlement_zar - booked.iter().sum::<Decimal>();
    if difference > Decimal::ZERO {
        lines.push(PostingLine::debit(CODE_FX, difference));
    } else if difference < Decimal::ZERO {
        lines.push(PostingLine::credit(CODE_FX, -difference));
    }
    lines
}

pub fn require_reducing(amount_zar: Decimal) -> Result<Decimal> {
    if amount_zar <= Decimal::ZERO {
        return Err(Error::validation(
            "Payment is too small to reduce this bill.",
        ));
    }
    Ok(amount_zar)
}

/// The invoice of a payment or an allocation, as far as a payment shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct PaidInvoice {
    pub id: Uuid,
    pub number: String,
    pub customer_name: String,
}

/// The same of a bill. An import goes by the supplier's own number.
#[derive(Debug, Clone, PartialEq)]
pub struct PaidBill {
    pub id: Uuid,
    pub number: String,
    pub supplier_name: String,
}

/// What payments name: loaded once for a whole list.
#[derive(Debug, Clone, Default)]
pub struct PaymentDocuments {
    pub invoices: Vec<PaidInvoice>,
    pub bills: Vec<PaidBill>,
    /// Customers and suppliers of payments with a party.
    pub parties: Vec<(Uuid, String)>,
}

impl PaymentDocuments {
    fn invoice(&self, id: Option<Uuid>) -> Option<&PaidInvoice> {
        self.invoices.iter().find(|invoice| Some(invoice.id) == id)
    }

    fn bill(&self, id: Option<Uuid>) -> Option<&PaidBill> {
        self.bills.iter().find(|bill| Some(bill.id) == id)
    }

    fn party(&self, payment: &Payment) -> Option<&(Uuid, String)> {
        let id = payment.customer_id.or(payment.supplier_id)?;
        self.parties.iter().find(|(party, _)| *party == id)
    }

    fn number(&self, allocation: &PaymentAllocation) -> String {
        let invoice = self.invoice(allocation.invoice_id);
        let bill = || self.bill(allocation.bill_id).map(|bill| &bill.number);
        let number = invoice.map(|invoice| &invoice.number).or_else(bill);
        number.cloned().unwrap_or_default()
    }
}

/// An invoice or bill that still has a balance a payment can settle.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct PaymentOpenDocument {
    pub kind: PaidDocumentKind,
    pub document_id: Uuid,
    pub number: String,
    pub contact_name: String,
    pub party_id: Option<Uuid>,
    pub issue_date: NaiveDate,
    pub currency: String,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub fx_to_zar: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub outstanding_foreign: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub outstanding_zar: Decimal,
}

text_enum! {
    pub enum PaidDocumentKind: Literal { Invoice = "invoice", Bill = "bill" }
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct PaymentSummary {
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub received_this_month_zar: Decimal,
    pub received_this_month_count: i64,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub paid_this_month_zar: Decimal,
    pub paid_this_month_count: i64,
    pub unreconciled_count: i64,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub unreconciled_net_zar: Decimal,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct PaymentAllocationResponse {
    pub id: Uuid,
    pub invoice_id: Option<Uuid>,
    pub bill_id: Option<Uuid>,
    pub document_number: String,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub amount: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub amount_zar: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub fx_gain_loss_zar: Decimal,
    pub applied_on: Option<NaiveDate>,
    pub reversed_at: Option<UtcTimestamp>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct PaymentResponse {
    pub id: Uuid,
    pub payment_number: String,
    pub direction: PaymentDirection,
    pub invoice_id: Option<Uuid>,
    pub bill_id: Option<Uuid>,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub amount: Decimal,
    pub currency: String,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub fx_to_zar: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub amount_zar: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub fx_gain_loss_zar: Decimal,
    pub paid_on: NaiveDate,
    pub tender: Option<PaymentTender>,
    pub reference: Option<String>,
    pub bank_account_code: Option<String>,
    pub party_id: Option<Uuid>,
    pub allocations: Vec<PaymentAllocationResponse>,
    #[schema(value_type = String, pattern = r"^(?!^[-+.]*$)[+-]?0*\d*\.?\d*$", default = "0")]
    pub amount_on_account: Decimal,
    pub party_name: Option<String>,
    pub document_number: Option<String>,
    pub is_reconciled: bool,
    pub reconciled_at: Option<Timestamp>,
    pub is_voided: bool,
    pub voided_at: Option<UtcTimestamp>,
    pub void_reason: Option<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl PaymentResponse {
    pub fn new(payment: Payment, documents: &PaymentDocuments) -> Self {
        let party = documents.party(&payment);
        let invoice = documents.invoice(payment.invoice_id);
        let bill = documents.bill(payment.bill_id);
        let (party_name, document_number) = match (invoice, bill) {
            (Some(invoice), _) => (Some(&invoice.customer_name), Some(&invoice.number)),
            (None, Some(bill)) => (Some(&bill.supplier_name), Some(&bill.number)),
            (None, None) => (party.map(|(_, name)| name), None),
        };
        Self {
            party_id: party.map(|(id, _)| *id),
            party_name: party_name.cloned(),
            document_number: document_number.cloned(),
            amount_on_account: payment.amount_on_account(),
            is_voided: payment.voided_at.is_some(),
            allocations: payment
                .allocations
                .iter()
                .map(|row| PaymentAllocationResponse {
                    id: row.id,
                    invoice_id: row.invoice_id,
                    bill_id: row.bill_id,
                    document_number: documents.number(row),
                    amount: row.amount,
                    amount_zar: row.amount_zar,
                    fx_gain_loss_zar: row.cleared_zar - row.amount_zar,
                    applied_on: row.applied_on,
                    reversed_at: row.reversed_at,
                })
                .collect(),
            id: payment.id,
            payment_number: payment.payment_number,
            direction: payment.direction,
            invoice_id: payment.invoice_id,
            bill_id: payment.bill_id,
            amount: payment.amount,
            currency: payment.currency,
            fx_to_zar: payment.fx_to_zar,
            amount_zar: payment.amount_zar,
            fx_gain_loss_zar: payment.fx_gain_loss_zar,
            paid_on: payment.paid_on,
            tender: payment.tender,
            reference: payment.reference,
            bank_account_code: payment.bank_account_code,
            is_reconciled: payment.is_reconciled,
            reconciled_at: payment.reconciled_at,
            voided_at: payment.voided_at,
            void_reason: payment.void_reason,
            created_at: payment.created_at,
            updated_at: payment.updated_at,
        }
    }
}

/// What a receipt says about the one document its payment settled.
#[derive(Debug, Clone)]
pub enum Settled<'a> {
    Invoice(&'a TaxInvoice),
    Bill {
        number: String,
        currency: &'a str,
        amount_foreign: Decimal,
        amount_paid_foreign: Decimal,
    },
}

/// What a receipt prints. `name` and `address` are the other party's.
pub fn document(
    payment: &Payment,
    documents: &PaymentDocuments,
    settled: Option<Settled<'_>>,
    (name, address): (String, Option<String>),
) -> DocumentData {
    let money = |amount: Decimal, currency: &str| format!("{} {currency}", two_decimals(amount));
    let received = payment.direction == PaymentDirection::In;
    let amount = money(payment.amount, &payment.currency);
    let mut details: Vec<Row> = Vec::new();
    if let Some(tender) = payment.tender {
        details.push(("Method".into(), tender.label().into()));
    }
    if let Some(reference) = payment.reference.as_deref().filter(|text| !text.is_empty()) {
        details.push(("Reference".into(), reference.to_owned()));
    }
    let mut payments: Vec<Row> = Vec::new();
    let mut what = "Payment".to_owned();
    match settled {
        None => {}
        Some(Settled::Invoice(invoice)) => {
            let number = &invoice.invoice_number;
            details.push(("Against".into(), format!("Invoice {number}")));
            what = format!("Payment against invoice {number}");
            payments.push(("Invoice total".into(), two_decimals(invoice.total_inc_vat)));
            payments.extend(settlement_rows("Paid to date", invoice));
        }
        Some(Settled::Bill {
            number,
            currency,
            amount_foreign,
            amount_paid_foreign,
        }) => {
            details.push(("Against".into(), format!("Bill {number}")));
            what = format!("Payment against bill {number}");
            payments = [
                ("Bill total", amount_foreign),
                ("Paid to date", amount_paid_foreign),
                ("Balance owing", amount_foreign - amount_paid_foreign),
            ]
            .map(|(label, amount)| (label.into(), money(amount, currency)))
            .into();
        }
    }
    if !payment.allocations.is_empty() {
        let active = payment
            .allocations
            .iter()
            .filter(|row| row.reversed_at.is_none());
        payments = active
            .map(|row| (documents.number(row), money(row.amount, &payment.currency)))
            .collect();
    }
    let on_account = payment.amount_on_account();
    if !on_account.is_zero() {
        payments.push(("Stays on account".into(), money(on_account, "ZAR")));
    }
    let mut amount_rows = vec![(what, amount.clone())];
    if payment.currency != "ZAR" {
        amount_rows.push(("ZAR equivalent".into(), money(payment.amount_zar, "ZAR")));
    }
    let labels = if received {
        ("Received from", "Amount received")
    } else {
        ("Paid to", "Amount paid")
    };
    let party = DocumentParty {
        label: labels.0.into(),
        name,
        address,
        vat_number: None,
    };
    DocumentData {
        details,
        amount_rows,
        total_label: labels.1.into(),
        payments,
        status: Some(match payment.voided_at {
            Some(_) => DocumentStatus::Void,
            None => DocumentStatus::Paid,
        }),
        ..DocumentData::new(
            DocumentKind::Receipt,
            payment.payment_number.as_str(),
            payment.paid_on.to_string(),
            party,
            amount,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(value: &str) -> Decimal {
        value.parse().unwrap()
    }

    /// Accounts payable gives up what was booked, the bank what was paid, and 6100 has the rest.
    #[test]
    fn money_out_posts_the_exchange_difference() {
        let lines = |paid: &str, booked: &[&str]| -> Vec<(String, String, String)> {
            let booked: Vec<Decimal> = booked.iter().map(|amount| d(amount)).collect();
            let lines = outgoing_lines("1100", d(paid), &booked);
            let side = |amount: Decimal| amount.normalize().to_string();
            assert_eq!(
                lines.iter().map(|line| line.debit).sum::<Decimal>(),
                lines.iter().map(|line| line.credit).sum::<Decimal>()
            );
            let shown = |line: PostingLine| (line.code, side(line.debit), side(line.credit));
            lines.into_iter().map(shown).collect()
        };
        let row = |code: &str, debit: &str, credit: &str| {
            (code.to_owned(), debit.to_owned(), credit.to_owned())
        };
        let even = [row("2100", "18", "0"), row("1100", "0", "18")];
        assert_eq!(lines("18", &["18"]), even);
        let loss = lines("19.5", &["10", "8"]);
        assert_eq!(
            loss[2..],
            [row("1100", "0", "19.5"), row("6100", "1.5", "0")]
        );
        assert_eq!(lines("17", &["18"])[2], row("6100", "0", "1"));
    }
}
