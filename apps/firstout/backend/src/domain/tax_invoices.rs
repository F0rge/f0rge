//! Tax invoices: what is owed on them, how they read, and what they print.

use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use super::{
    archive_documents::assert_operational_document,
    customers::Customer,
    document_template::DocumentKind,
    error::{Error, Result},
    money::{HALF_EVEN, quantize},
    payments::PaymentMethod,
    pricing::{
        customer_price_warning, format_pdf_discount, format_pdf_unit, pdf_unit_basis_note,
        pdf_unit_header, shows_prices_including_vat, two_decimals,
    },
    printed_document::{DocumentData, DocumentLine, DocumentParty, DocumentStatus},
    settlement::{SettlementStatus, invoice_balance, invoice_settlement_status, is_fully_credited},
    skus::Sku,
    text::strip,
    time::{Timestamp, UtcTimestamp},
    vat::ex_to_inc,
};
use crate::text_enum;

text_enum! {
    /// `Imported` is never stored: imports are told apart by `is_archive`.
    pub enum InvoiceSource: Literal { Till = "till", Manual = "manual", Imported = "imported" }
}

text_enum! {
    /// The stored settlement as the API shows it. An import's is unknown, and an invoice that
    /// credit notes cover is credited, never paid.
    pub enum InvoiceSettlement: Literal {
        Unpaid = "unpaid",
        PartiallyPaid = "partially_paid",
        Paid = "paid",
        Credited = "credited",
        Unknown = "unknown",
    }
}

text_enum! {
    pub enum InvoiceStatus: Literal {
        Paid = "paid",
        PartiallyPaid = "partially_paid",
        Unpaid = "unpaid",
        OnStatement = "on_statement",
        Overdue = "overdue",
        Credited = "credited",
        Unknown = "unknown",
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TaxInvoice {
    pub id: Uuid,
    pub invoice_number: String,
    pub customer_id: Uuid,
    pub issue_date: NaiveDate,
    pub due_date: Option<NaiveDate>,
    pub subtotal_ex_vat: Decimal,
    /// Four decimals, like the total: an import keeps its source's fractions of a cent.
    pub vat_amount: Decimal,
    pub total_inc_vat: Decimal,
    /// The rate the amounts were worked at (0.15 is 15%), for reprints and credit notes.
    pub vat_rate: Decimal,
    pub amount_paid: Decimal,
    /// The sum of the credit notes against it.
    pub amount_credited: Decimal,
    /// Follows from the amounts: saving an invoice sets it.
    pub payment_status: SettlementStatus,
    pub prices_include_vat: bool,
    /// Imported from the old system: read-only and without a balance.
    pub is_archive: bool,
    /// Issued unpaid, to go on the customer's statement.
    pub on_account: bool,
    /// On the document the customer receives.
    pub note_printed: Option<String>,
    /// For staff only; never printed.
    pub note_internal: Option<String>,
    pub sales_staff_id: Option<Uuid>,
    pub source: InvoiceSource,
    /// Hidden from the active list by staff. It stays in the books.
    pub archived_at: Option<UtcTimestamp>,
    pub archived_by_id: Option<Uuid>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl TaxInvoice {
    /// Left to collect after payments and credit notes, in cents; negative when in credit.
    pub fn balance(&self) -> Decimal {
        invoice_balance(self.total_inc_vat, self.amount_paid, self.amount_credited)
    }

    pub fn is_fully_credited(&self) -> bool {
        is_fully_credited(self.amount_credited, self.total_inc_vat)
    }

    /// What `payment_status` must be for the amounts.
    pub fn settlement(&self) -> SettlementStatus {
        invoice_settlement_status(self.amount_paid, self.amount_credited, self.total_inc_vat)
    }

    pub fn require_operational(&self) -> Result<()> {
        assert_operational_document(self.is_archive)
    }

    /// Python's `_payment_status`.
    pub fn shown_settlement(&self) -> InvoiceSettlement {
        if self.is_archive {
            return InvoiceSettlement::Unknown;
        }
        if self.is_fully_credited() {
            return InvoiceSettlement::Credited;
        }
        match self.payment_status {
            SettlementStatus::Unpaid => InvoiceSettlement::Unpaid,
            SettlementStatus::PartiallyPaid => InvoiceSettlement::PartiallyPaid,
            SettlementStatus::Paid => InvoiceSettlement::Paid,
        }
    }

    /// The one word a list shows. Due today is not overdue.
    pub fn status(&self, today: NaiveDate) -> InvoiceStatus {
        match self.shown_settlement() {
            InvoiceSettlement::Unknown => InvoiceStatus::Unknown,
            InvoiceSettlement::Credited => InvoiceStatus::Credited,
            InvoiceSettlement::Paid => InvoiceStatus::Paid,
            _ if self.due_date.is_some_and(|due| due < today) => InvoiceStatus::Overdue,
            InvoiceSettlement::PartiallyPaid => InvoiceStatus::PartiallyPaid,
            InvoiceSettlement::Unpaid if self.on_account => InvoiceStatus::OnStatement,
            InvoiceSettlement::Unpaid => InvoiceStatus::Unpaid,
        }
    }

    pub fn shown_source(&self) -> InvoiceSource {
        if self.is_archive {
            InvoiceSource::Imported
        } else {
            self.source
        }
    }

    /// Cents, except for an import, which shows all four stored decimals.
    pub fn shown_money(&self, value: Decimal) -> Decimal {
        if self.is_archive {
            value
        } else {
            quantize(value, 2, HALF_EVEN)
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct InvoiceLine {
    pub id: Uuid,
    pub description: String,
    pub qty: i32,
    pub unit_ex_vat: Decimal,
    /// `None` on lines from before discounts were kept: their unit is already net.
    pub discount_percent: Option<Decimal>,
    pub ex_vat: Decimal,
    pub inc_vat: Decimal,
    pub vat_amount: Decimal,
    pub sort_order: i32,
    pub sku_id: Option<Uuid>,
    pub price_warning: Option<String>,
    /// The unit cost the sale booked, so a return restocks at it. `None` when no single cost
    /// applies: kits, part-picked lines, books invoices and older sales.
    pub unit_cost_zar: Option<Decimal>,
    pub kit_fulfillment: Option<KitFulfillment>,
    pub till_no_stock_required: bool,
    /// The SKU's flag when the line was sold. Later changes of the SKU do not count.
    pub exclude_from_commission: bool,
}

/// What a virtual kit's sale took from stock. Its JSON is stored with the line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KitFulfillment {
    pub pick_id: Option<Uuid>,
    pub cogs_account_code: String,
    pub components: Vec<KitComponentWithdrawal>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KitComponentWithdrawal {
    pub sku_id: Uuid,
    pub location_id: Uuid,
    pub qty: i32,
    pub unit_cost_zar: Decimal,
    pub total_zar: Decimal,
}

/// A priced line of an invoice to issue. Its place in the list is its place on the invoice.
#[derive(Debug, Clone, PartialEq)]
pub struct NewInvoiceLine {
    pub description: String,
    pub qty: i32,
    pub unit_ex_vat: Decimal,
    /// `None` for a layby and for delivery, which know no discount.
    pub discount_percent: Option<Decimal>,
    pub ex_vat: Decimal,
    pub inc_vat: Decimal,
    pub vat_amount: Decimal,
    pub sku_id: Option<Uuid>,
    pub price_warning: Option<String>,
    pub till_no_stock_required: bool,
}

/// Customer deposits already held in 2300, to set off against an invoice.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Deposits<'a> {
    /// The layby, order or allocation the money came with.
    pub source_id: Uuid,
    pub memo: &'a str,
    pub amount: Decimal,
}

/// An invoice to issue: see `application::tax_invoice_issue::issue`.
#[derive(Debug, Clone)]
pub struct NewInvoice<'a> {
    pub customer_id: Uuid,
    /// The customer's own payment terms.
    pub terms_days: Option<i32>,
    pub issue_date: NaiveDate,
    /// `None` follows from the terms.
    pub due_date: Option<NaiveDate>,
    pub lines: Vec<NewInvoiceLine>,
    /// The rate `lines` were priced at.
    pub vat_rate: Decimal,
    pub prices_include_vat: bool,
    /// Names the sales journal: "Till tax invoice" becomes "Till tax invoice INV-0001".
    pub memo: &'a str,
    pub actor_user_id: Option<Uuid>,
    pub deposits: Option<Deposits<'a>>,
    pub sales_staff_id: Option<Uuid>,
    pub on_account: bool,
    pub note_printed: Option<String>,
    pub note_internal: Option<String>,
    pub source: InvoiceSource,
    /// For the invoice's history, such as why a credit limit was passed.
    pub event_note: Option<&'a str>,
}

impl<'a> NewInvoice<'a> {
    /// The rest is empty: `NewInvoice { deposits, ..NewInvoice::new(..) }`.
    pub fn new(
        customer: &Customer,
        issue_date: NaiveDate,
        lines: Vec<NewInvoiceLine>,
        vat_rate: Decimal,
        memo: &'a str,
        actor_user_id: Option<Uuid>,
    ) -> Self {
        Self {
            customer_id: customer.id,
            terms_days: customer.payment_terms_days,
            issue_date,
            due_date: None,
            lines,
            vat_rate,
            prices_include_vat: shows_prices_including_vat(Some(customer)),
            memo,
            actor_user_id,
            deposits: None,
            sales_staff_id: None,
            on_account: false,
            note_printed: None,
            note_internal: None,
            source: InvoiceSource::Manual,
            event_note: None,
        }
    }
}

/// An invoice as it is asked for: the prices still follow from the catalogue.
#[derive(Debug, Clone)]
pub struct InvoiceRequest {
    pub customer_id: Uuid,
    pub issue_date: NaiveDate,
    pub due_date: Option<NaiveDate>,
    pub lines: Vec<RequestedLine>,
    pub credit_override: bool,
    pub credit_override_reason: Option<String>,
    pub note_printed: Option<String>,
    pub note_internal: Option<String>,
    pub sales_staff_id: Option<Uuid>,
}

impl InvoiceRequest {
    /// The rest is empty: `InvoiceRequest { due_date, ..InvoiceRequest::new(..) }`.
    pub fn new(customer_id: Uuid, issue_date: NaiveDate, lines: Vec<RequestedLine>) -> Self {
        Self {
            customer_id,
            issue_date,
            due_date: None,
            lines,
            credit_override: false,
            credit_override_reason: None,
            note_printed: None,
            note_internal: None,
            sales_staff_id: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct RequestedLine {
    pub description: String,
    pub qty: i64,
    /// A typed unit: needed without a SKU, and a price override with one.
    pub unit_ex_vat: Option<Decimal>,
    pub sku_id: Option<Uuid>,
    pub discount_percent: Decimal,
}

/// An invoice that is paid when it is issued: one payment of the whole total.
#[derive(Debug, Clone)]
pub struct PaidAlready {
    pub tender: PaymentMethod,
    pub reference: Option<String>,
    pub paid_on: NaiveDate,
}

/// What staff may change after the issue. The outer `None` leaves a field alone.
#[derive(Debug, Clone, Default)]
pub struct InvoiceChange {
    pub note_internal: Option<Option<String>>,
    pub sales_staff_id: Option<Option<Uuid>>,
}

/// Typed text without surrounding blanks, or nothing.
pub fn tidy_note(note: Option<&str>) -> Option<String> {
    let note = strip(note?);
    (!note.is_empty()).then(|| note.to_owned())
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct InvoiceListItem {
    pub is_archive: bool,
    pub id: Uuid,
    pub invoice_number: String,
    pub customer_id: Uuid,
    pub customer_name: String,
    pub issue_date: NaiveDate,
    pub due_date: Option<NaiveDate>,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub subtotal_ex_vat: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub vat_amount: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub total_inc_vat: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub amount_paid: Decimal,
    /// Credit notes against the invoice. The balance is the total less what was paid and
    /// credited, and negative when the customer is in credit.
    #[schema(value_type = String, pattern = r"^(?!^[-+.]*$)[+-]?0*\d*\.?\d*$", default = "0")]
    pub amount_credited: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub balance: Decimal,
    pub payment_status: InvoiceSettlement,
    pub on_account: bool,
    pub source: InvoiceSource,
    pub status: InvoiceStatus,
    pub is_archived: bool,
    pub archived_at: Option<UtcTimestamp>,
    pub sales_staff_id: Option<Uuid>,
    pub sales_staff_name: Option<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl InvoiceListItem {
    pub fn new(
        invoice: TaxInvoice,
        customer_name: String,
        sales_staff_name: Option<String>,
        today: NaiveDate,
    ) -> Self {
        Self {
            vat_amount: invoice.shown_money(invoice.vat_amount),
            total_inc_vat: invoice.shown_money(invoice.total_inc_vat),
            balance: invoice.balance(),
            payment_status: invoice.shown_settlement(),
            source: invoice.shown_source(),
            status: invoice.status(today),
            is_archived: invoice.archived_at.is_some(),
            is_archive: invoice.is_archive,
            id: invoice.id,
            invoice_number: invoice.invoice_number,
            customer_id: invoice.customer_id,
            customer_name,
            issue_date: invoice.issue_date,
            due_date: invoice.due_date,
            subtotal_ex_vat: invoice.subtotal_ex_vat,
            amount_paid: invoice.amount_paid,
            amount_credited: invoice.amount_credited,
            on_account: invoice.on_account,
            archived_at: invoice.archived_at,
            sales_staff_id: invoice.sales_staff_id,
            sales_staff_name,
            created_at: invoice.created_at,
            updated_at: invoice.updated_at,
        }
    }
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct InvoiceLineResponse {
    pub id: Uuid,
    pub description: String,
    pub qty: i32,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub unit_ex_vat: Decimal,
    /// At the document's VAT rate, as the PDF prints it.
    #[schema(value_type = String, pattern = r"^(?!^[-+.]*$)[+-]?0*\d*\.?\d*$")]
    pub unit_inc_vat: Decimal,
    /// `None` on lines from before discounts were kept: their unit is already net.
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub discount_percent: Option<Decimal>,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub ex_vat: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub inc_vat: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub vat_amount: Decimal,
    pub sort_order: i32,
    pub sku_id: Option<Uuid>,
    pub price_warning: Option<String>,
    pub till_no_stock_required: bool,
    pub exclude_from_commission: bool,
    /// Worked out on reading; neither stored nor printed.
    pub suspect_price_warning: Option<String>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct InvoiceResponse {
    pub is_archive: bool,
    pub id: Uuid,
    pub invoice_number: String,
    pub customer_id: Uuid,
    pub customer_name: String,
    pub issue_date: NaiveDate,
    pub due_date: Option<NaiveDate>,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub subtotal_ex_vat: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub vat_amount: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub total_inc_vat: Decimal,
    /// The rate the amounts use (0.15 is 15%), stored with the document.
    #[schema(value_type = String, pattern = r"^(?!^[-+.]*$)[+-]?0*\d*\.?\d*$")]
    pub vat_rate: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub amount_paid: Decimal,
    /// Credit notes against the invoice. The balance is the total less what was paid and
    /// credited, and negative when the customer is in credit.
    #[schema(value_type = String, pattern = r"^(?!^[-+.]*$)[+-]?0*\d*\.?\d*$", default = "0")]
    pub amount_credited: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub balance: Decimal,
    pub payment_status: InvoiceSettlement,
    pub on_account: bool,
    pub source: InvoiceSource,
    pub status: InvoiceStatus,
    pub is_archived: bool,
    pub archived_at: Option<UtcTimestamp>,
    pub note_printed: Option<String>,
    pub note_internal: Option<String>,
    pub sales_staff_id: Option<Uuid>,
    pub sales_staff_name: Option<String>,
    pub prices_include_vat: bool,
    pub lines: Vec<InvoiceLineResponse>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl InvoiceResponse {
    /// `lines` each with its cost warning.
    pub fn new(
        invoice: TaxInvoice,
        customer_name: String,
        sales_staff_name: Option<String>,
        lines: impl IntoIterator<Item = (InvoiceLine, Option<String>)>,
        today: NaiveDate,
    ) -> Self {
        let lines = lines
            .into_iter()
            .map(|(line, suspect_price_warning)| InvoiceLineResponse {
                unit_inc_vat: ex_to_inc(line.unit_ex_vat, invoice.vat_rate),
                inc_vat: invoice.shown_money(line.inc_vat),
                vat_amount: invoice.shown_money(line.vat_amount),
                id: line.id,
                description: line.description,
                qty: line.qty,
                unit_ex_vat: line.unit_ex_vat,
                discount_percent: line.discount_percent,
                ex_vat: line.ex_vat,
                sort_order: line.sort_order,
                sku_id: line.sku_id,
                price_warning: line.price_warning,
                till_no_stock_required: line.till_no_stock_required,
                exclude_from_commission: line.exclude_from_commission,
                suspect_price_warning,
            })
            .collect();
        Self {
            vat_amount: invoice.shown_money(invoice.vat_amount),
            total_inc_vat: invoice.shown_money(invoice.total_inc_vat),
            balance: invoice.balance(),
            payment_status: invoice.shown_settlement(),
            source: invoice.shown_source(),
            status: invoice.status(today),
            is_archived: invoice.archived_at.is_some(),
            is_archive: invoice.is_archive,
            id: invoice.id,
            invoice_number: invoice.invoice_number,
            customer_id: invoice.customer_id,
            customer_name,
            issue_date: invoice.issue_date,
            due_date: invoice.due_date,
            subtotal_ex_vat: invoice.subtotal_ex_vat,
            vat_rate: invoice.vat_rate,
            amount_paid: invoice.amount_paid,
            amount_credited: invoice.amount_credited,
            on_account: invoice.on_account,
            archived_at: invoice.archived_at,
            note_printed: invoice.note_printed,
            note_internal: invoice.note_internal,
            sales_staff_id: invoice.sales_staff_id,
            sales_staff_name,
            prices_include_vat: invoice.prices_include_vat,
            lines,
            created_at: invoice.created_at,
            updated_at: invoice.updated_at,
        }
    }
}

/// Imports count nowhere: they carry no balance. Invoices staff archived are still owed.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct InvoiceSummary {
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub outstanding_zar: Decimal,
    pub outstanding_count: i64,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub overdue_zar: Decimal,
    pub overdue_count: i64,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub on_statement_zar: Decimal,
    pub on_statement_count: i64,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub paid_this_month_zar: Decimal,
    pub paid_this_month_count: i64,
}

/// The buyer on a tax invoice or a credit note.
pub(super) fn buyer(customer: &Customer) -> DocumentParty {
    DocumentParty {
        label: "Buyer".into(),
        name: customer.name.clone(),
        address: customer.billing_address.clone(),
        vat_number: customer.vat_number.clone(),
    }
}

/// A line as an invoice or its credit note prints it. `note` follows the description.
pub(super) fn printed_line(
    line: &InvoiceLine,
    sku: Option<&Sku>,
    note: &str,
    (including_vat, vat_rate): (bool, Decimal),
) -> DocumentLine {
    let mut description = format!("{}{note}", line.description);
    if let Some(warning) = line
        .price_warning
        .as_deref()
        .and_then(|warning| customer_price_warning(warning, sku.map(|s| s.our_ref.as_str())))
    {
        description = format!("{description} — {warning}");
    }
    DocumentLine {
        description,
        qty: line.qty.to_string(),
        unit: format_pdf_unit(line.unit_ex_vat, including_vat, vat_rate),
        ex_vat: two_decimals(line.ex_vat),
        vat: two_decimals(line.vat_amount),
        inc_vat: two_decimals(line.inc_vat),
        discount: format_pdf_discount(line.discount_percent),
        sku_ref: sku.map(|sku| sku.our_ref.clone()),
    }
}

pub(super) fn sku_of<'a>(line: &InvoiceLine, skus: &'a [Sku]) -> Option<&'a Sku> {
    let id = line.sku_id?;
    skus.iter().find(|sku| sku.id == id)
}

/// What a tax invoice prints. `skus` are those of the lines. An import cannot be printed.
pub fn document(
    invoice: &TaxInvoice,
    lines: &[InvoiceLine],
    customer: &Customer,
    skus: &[Sku],
    served_by: Option<String>,
) -> Result<DocumentData> {
    invoice.require_operational()?;
    let basis = (invoice.prices_include_vat, invoice.vat_rate);
    let printed = lines.iter().map(|line| {
        let sku = sku_of(line, skus);
        let cartons = match sku {
            Some(sku) if sku.carton_count > 1 => {
                let cartons = i64::from(line.qty) * i64::from(sku.carton_count);
                format!(" - Ships in {cartons} cartons")
            }
            _ => String::new(),
        };
        printed_line(line, sku, &cartons, basis)
    });
    let balance = invoice.balance();
    let status = if invoice.is_fully_credited() {
        Some(DocumentStatus::Credited)
    } else if invoice.total_inc_vat > Decimal::ZERO && balance <= Decimal::ZERO {
        Some(DocumentStatus::Paid)
    } else {
        invoice.on_account.then_some(DocumentStatus::OnStatement)
    };
    let due = invoice
        .due_date
        .map(|due| ("Due date".into(), due.to_string()));
    Ok(DocumentData {
        details: due.into_iter().collect(),
        served_by,
        lines: printed.collect(),
        subtotal_ex_vat: Some(two_decimals(invoice.subtotal_ex_vat)),
        vat_amount: Some(two_decimals(invoice.vat_amount)),
        vat_rate: Some(invoice.vat_rate),
        payments: settlement_rows("Paid", invoice),
        unit_basis_note: Some(pdf_unit_basis_note(invoice.prices_include_vat).into()),
        unit_header: pdf_unit_header(invoice.prices_include_vat).into(),
        // The internal note never reaches the document.
        note: invoice.note_printed.clone(),
        status,
        payment_reference: true,
        ..DocumentData::new(
            DocumentKind::Invoice,
            invoice.invoice_number.as_str(),
            invoice.issue_date.to_string(),
            buyer(customer),
            two_decimals(invoice.total_inc_vat),
        )
    })
}

/// What was paid, credited and is still owing, as an invoice and its receipts print it.
pub(super) fn settlement_rows(paid_label: &str, invoice: &TaxInvoice) -> Vec<(String, String)> {
    let row = |label: &str, amount: Decimal| (label.to_owned(), two_decimals(amount));
    let credited = invoice.amount_credited;
    [
        Some(row(paid_label, invoice.amount_paid)),
        (!credited.is_zero()).then(|| row("Credited", credited)),
        Some(row("Balance owing", invoice.balance())),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// Each line needs a price: a SKU's, or a typed one.
pub fn has_unit_or_sku(unit_ex_vat: Option<Decimal>, sku_id: Option<Uuid>) -> bool {
    unit_ex_vat.is_some() || sku_id.is_some()
}

pub fn require_positive(subtotal_ex_vat: Decimal) -> Result<()> {
    if subtotal_ex_vat <= Decimal::ZERO {
        return Err(Error::validation("Invoice total must be positive"));
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// An unpaid live invoice of 1 September 2026, due a month later.
    pub(crate) fn invoice(total: &str, paid: &str, credited: &str) -> TaxInvoice {
        let d = |value: &str| value.parse::<Decimal>().unwrap();
        let now = Timestamp::new("2026-09-01T08:00:00".parse().unwrap());
        let mut invoice = TaxInvoice {
            id: Uuid::nil(),
            invoice_number: "INV-0001".into(),
            customer_id: Uuid::nil(),
            issue_date: "2026-09-01".parse().unwrap(),
            due_date: "2026-10-01".parse().ok(),
            subtotal_ex_vat: Decimal::ZERO,
            vat_amount: Decimal::ZERO,
            total_inc_vat: d(total),
            vat_rate: d("0.15"),
            amount_paid: d(paid),
            amount_credited: d(credited),
            payment_status: SettlementStatus::Unpaid,
            prices_include_vat: true,
            is_archive: false,
            on_account: false,
            note_printed: None,
            note_internal: None,
            sales_staff_id: None,
            source: InvoiceSource::Manual,
            archived_at: None,
            archived_by_id: None,
            created_at: now,
            updated_at: now,
        };
        invoice.payment_status = invoice.settlement();
        invoice
    }

    #[test]
    fn test_status_and_balance_take_credit_notes_off() {
        use SettlementStatus::{Paid, PartiallyPaid, Unpaid};
        for (case, [total, paid, credited], status, balance) in [
            ("unpaid, full credit", ["115", "0", "115"], Paid, 0),
            ("unpaid, partial credit", ["115", "0", "15"], Unpaid, 100),
            (
                "partial credit, then rest paid",
                ["115", "100", "15"],
                Paid,
                0,
            ),
            (
                "part paid, partial credit",
                ["115", "50", "15"],
                PartiallyPaid,
                50,
            ),
            (
                "paid, then fully credited",
                ["115", "115", "115"],
                Paid,
                -115,
            ),
            ("no credit, unpaid", ["115", "0", "0"], Unpaid, 115),
            (
                "no credit, part paid",
                ["115", "50", "0"],
                PartiallyPaid,
                65,
            ),
            ("no credit, paid", ["115", "115", "0"], Paid, 0),
            ("zero total", ["0", "0", "0"], Unpaid, 0),
        ] {
            let invoice = invoice(total, paid, credited);
            assert_eq!(invoice.settlement(), status, "{case}");
            assert_eq!(invoice.balance(), Decimal::from(balance), "{case}");
        }
    }

    #[test]
    fn test_new_invoice_without_credit_keeps_payments_rule() {
        let invoice = invoice("115", "20", "0");
        assert_eq!(invoice.settlement(), SettlementStatus::PartiallyPaid);
        assert_eq!(invoice.balance(), Decimal::from(95));
    }

    #[test]
    fn one_word_says_how_an_invoice_stands() {
        let due: NaiveDate = "2026-10-01".parse().unwrap();
        let late = due.succ_opt().unwrap();
        let status = |total, paid, credited, today| {
            let invoice = invoice(total, paid, credited);
            invoice.status(today).to_string()
        };
        assert_eq!(status("115", "0", "0", due), "unpaid");
        assert_eq!(status("115", "0", "0", late), "overdue");
        assert_eq!(status("115", "15", "0", due), "partially_paid");
        assert_eq!(status("115", "15", "0", late), "overdue");
        assert_eq!(status("115", "15", "100", late), "paid");
        assert_eq!(status("115", "0", "115", late), "credited");
        let on_account = TaxInvoice {
            on_account: true,
            ..invoice("115", "0", "0")
        };
        assert_eq!(on_account.status(due), InvoiceStatus::OnStatement);
        let imported = TaxInvoice {
            is_archive: true,
            ..invoice("115", "0", "115")
        };
        assert_eq!(imported.status(late), InvoiceStatus::Unknown);
        assert_eq!(imported.shown_source(), InvoiceSource::Imported);
    }

    /// Python's JSON for a kit sale, as the database holds it.
    #[test]
    fn a_kit_sale_reads_what_python_stored() {
        let id = Uuid::nil();
        let stored = serde_json::json!({
            "pick_id": null,
            "cogs_account_code": "5000",
            "components": [{"sku_id": id, "location_id": id, "qty": 4, "unit_cost_zar": "100.0000", "total_zar": "400.00"}],
        });
        let read: KitFulfillment = serde_json::from_value(stored.clone()).unwrap();
        assert_eq!(serde_json::to_value(&read).unwrap(), stored);
    }
}
