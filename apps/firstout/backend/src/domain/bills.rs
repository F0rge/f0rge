//! Supplier bills: drafts and approval, their lines, what they post and what is owed.

use chrono::{Datelike, NaiveDate, TimeDelta};
use rust_decimal::Decimal;
use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use super::{
    accounts::{Account, AccountType, CODE_AP, CODE_INVENTORY, CODE_VAT},
    archive_documents::{assert_operational_document, bill_display_number},
    error::{Error, Result},
    journals::PostingLine,
    landed_cost::convert_bill_to_zar,
    money::cents,
    quantity::Quantity,
    settlement::{BookedBill, SettlementStatus, bill_settlement_status},
    stored_files::media_type_for_storage_key,
    text::strip,
    time::{Timestamp, UtcTimestamp},
};
use crate::text_enum;

pub const DEFAULT_DUE_DAYS: i64 = 30;
const DUE_SOON_DAYS: i64 = 7;
pub const MAX_UPLOAD_BYTES: usize = 8 * 1024 * 1024;

text_enum! {
    /// Only an approved bill is in the books and can be paid.
    pub enum BillApproval: Literal {
        Draft = "draft",
        AwaitingApproval = "awaiting_approval",
        Approved = "approved",
    }
}

text_enum! {
    pub enum BillSettlement: Literal {
        Unpaid = "unpaid",
        PartiallyPaid = "partially_paid",
        Paid = "paid",
        Unknown = "unknown",
    }
}

text_enum! {
    /// Approval first, then settlement. Overdue is approved, unpaid and past its due date.
    pub enum BillStatus: Literal {
        Draft = "draft",
        AwaitingApproval = "awaiting_approval",
        Unpaid = "unpaid",
        PartiallyPaid = "partially_paid",
        Overdue = "overdue",
        Paid = "paid",
        Void = "void",
        Unknown = "unknown",
    }
}

text_enum! {
    /// `Standard` adds the business's VAT rate as input VAT.
    pub enum BillLineVat: Literal { None = "none", Standard = "standard" }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Bill {
    pub id: Uuid,
    pub bill_number: String,
    /// Imported from the old system: read-only.
    pub is_archive: bool,
    pub supplier_id: Uuid,
    /// The supplier's own invoice number.
    pub supplier_ref: String,
    pub issue_date: NaiveDate,
    pub due_date: Option<NaiveDate>,
    pub currency: String,
    pub fx_to_zar: Decimal,
    /// False for an import in a foreign currency without a known rate: its rand amounts are 0.
    pub fx_rate_known: bool,
    /// With VAT: what the supplier is owed.
    pub amount_foreign: Decimal,
    pub amount_zar: Decimal,
    pub amount_paid_zar: Decimal,
    pub amount_paid_foreign: Decimal,
    /// Follows from the amounts: saving a bill sets it.
    pub payment_status: SettlementStatus,
    /// The one file of the previous release; new ones are attachments.
    pub pdf_storage_key: Option<String>,
    pub approval_status: BillApproval,
    /// Hidden from the active list by staff.
    pub archived_at: Option<UtcTimestamp>,
    pub archived_by_id: Option<Uuid>,
    /// Its posting is reversed. A void bill is archived too.
    pub voided_at: Option<UtcTimestamp>,
    pub voided_by_id: Option<Uuid>,
    pub notes: Option<String>,
    pub purchase_order_id: Option<Uuid>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl Bill {
    /// What `payment_status` must be for the amounts.
    pub fn settlement(&self) -> SettlementStatus {
        bill_settlement_status(
            self.amount_paid_foreign,
            self.amount_foreign,
            self.amount_paid_zar,
            self.amount_zar,
        )
    }

    pub fn booked(&self) -> BookedBill {
        BookedBill {
            amount_foreign: self.amount_foreign,
            amount_zar: self.amount_zar,
            amount_paid_foreign: self.amount_paid_foreign,
            amount_paid_zar: self.amount_paid_zar,
        }
    }

    /// Adds a payment, or takes one back with negative amounts.
    pub fn settle(&mut self, amount: Decimal, cleared_zar: Decimal) {
        self.amount_paid_zar = cents(self.amount_paid_zar + cleared_zar);
        self.amount_paid_foreign = cents(self.amount_paid_foreign + amount);
    }

    pub fn is_approved(&self) -> bool {
        self.approval_status == BillApproval::Approved
    }

    pub fn require_operational(&self) -> Result<()> {
        assert_operational_document(self.is_archive)
    }

    /// Neither an import nor archived.
    pub fn require_active(&self) -> Result<()> {
        self.require_operational()?;
        if self.archived_at.is_some() {
            return Err(Error::validation("Restore this bill before changing it"));
        }
        Ok(())
    }

    pub fn display_number(&self) -> &str {
        bill_display_number(self.is_archive, Some(&self.supplier_ref), &self.bill_number)
    }

    /// The one word a list shows. Due today is not overdue.
    pub fn status(&self, today: NaiveDate) -> BillStatus {
        if self.is_archive {
            return BillStatus::Unknown;
        }
        if self.voided_at.is_some() {
            return BillStatus::Void;
        }
        match self.approval_status {
            BillApproval::Draft => return BillStatus::Draft,
            BillApproval::AwaitingApproval => return BillStatus::AwaitingApproval,
            BillApproval::Approved => {}
        }
        match self.payment_status {
            SettlementStatus::Paid => BillStatus::Paid,
            _ if self.due_date.is_some_and(|due| due < today) => BillStatus::Overdue,
            SettlementStatus::PartiallyPaid => BillStatus::PartiallyPaid,
            SettlementStatus::Unpaid => BillStatus::Unpaid,
        }
    }

    fn shown_settlement(&self) -> BillSettlement {
        match self.payment_status {
            _ if self.is_archive => BillSettlement::Unknown,
            SettlementStatus::Unpaid => BillSettlement::Unpaid,
            SettlementStatus::PartiallyPaid => BillSettlement::PartiallyPaid,
            SettlementStatus::Paid => BillSettlement::Paid,
        }
    }

    /// Nothing is owed on a void bill.
    pub fn balance_zar(&self) -> Decimal {
        self.unless_void(self.amount_zar - self.amount_paid_zar)
    }

    pub fn balance_foreign(&self) -> Decimal {
        self.unless_void(self.amount_foreign - self.amount_paid_foreign)
    }

    fn unless_void(&self, balance: Decimal) -> Decimal {
        match self.voided_at {
            Some(_) => Decimal::ZERO,
            None => balance,
        }
    }

    /// The file only the previous release's column points to, which can be downloaded but not
    /// removed. Migration 107 copied the keys it found; this covers uploads made during a
    /// release.
    pub fn legacy_attachment(
        &self,
        attachments: &[BillAttachment],
    ) -> Option<BillAttachmentResponse> {
        let key = strip(self.pdf_storage_key.as_deref()?);
        if key.is_empty() || attachments.iter().any(|item| item.storage_key == key) {
            return None;
        }
        let content_type = media_type_for_storage_key(key);
        Some(BillAttachmentResponse {
            id: Uuid::new_v5(&self.id, b"legacy-pdf-storage-key"),
            filename: format!("{}.{}", self.bill_number, stored_extension(content_type)),
            content_type: content_type.into(),
            uploaded_at: self.created_at.to_string(),
            uploaded_by_id: None,
            read_only: true,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct BillLine {
    pub id: Uuid,
    pub description: String,
    pub qty: Quantity,
    pub unit_amount: Decimal,
    /// Without VAT. The line owes this and `amount_vat`.
    pub amount_foreign: Decimal,
    /// The account the net amount is debited to.
    pub account_code: String,
    /// The business's rate when the line was captured; `None` is no VAT.
    pub vat_rate: Option<Decimal>,
    pub amount_vat: Decimal,
    pub sort_order: i32,
}

/// A line as it is typed in.
#[derive(Debug, Clone)]
pub struct NewBillLine {
    pub description: String,
    pub qty: i64,
    pub unit_amount: Decimal,
    pub account_code: String,
    pub vat: BillLineVat,
}

impl NewBillLine {
    /// The line at its place, net and VAT each rounded to cents. `rate` is the business's.
    pub fn priced(&self, id: Uuid, sort_order: i32, rate: Decimal) -> BillLine {
        let quantity = Decimal::from(self.qty);
        let net = cents(quantity * self.unit_amount);
        let vat_rate = (self.vat == BillLineVat::Standard).then_some(rate);
        BillLine {
            id,
            description: self.description.clone(),
            qty: Quantity(quantity),
            unit_amount: self.unit_amount,
            amount_foreign: net,
            account_code: self.account_code.clone(),
            vat_rate,
            amount_vat: vat_rate.map_or(Decimal::ZERO, |rate| cents(net * rate)),
            sort_order,
        }
    }
}

/// What the supplier is owed for these lines: net and VAT.
pub fn total(lines: &[BillLine]) -> Result<Decimal> {
    let owed = |line: &BillLine| line.amount_foreign + line.amount_vat;
    let total: Decimal = lines.iter().map(owed).sum();
    if total <= Decimal::ZERO {
        return Err(Error::validation("Bill total must be positive"));
    }
    Ok(total)
}

/// The journal of an approved bill: each line's account with its net, 2200 with the VAT, and
/// the gross to Accounts payable.
///
/// Lines are added up per account in the bill's currency and converted then. A foreign bill's
/// rounding cent goes to its largest debit, so Accounts payable equals the bill.
pub fn posting_lines(bill: &Bill, lines: &[BillLine]) -> Vec<PostingLine> {
    let mut by_account: Vec<(&str, Decimal)> = Vec::new();
    for line in lines {
        match by_account
            .iter_mut()
            .find(|(code, _)| *code == line.account_code)
        {
            Some((_, sum)) => *sum += line.amount_foreign,
            None => by_account.push((&line.account_code, line.amount_foreign)),
        }
    }
    let vat: Decimal = lines.iter().map(|line| line.amount_vat).sum();
    if !vat.is_zero() {
        by_account.push((CODE_VAT, vat));
    }
    let owed = cents(bill.amount_zar);
    let in_rand =
        |amount: Decimal| cents(convert_bill_to_zar(amount, &bill.currency, bill.fx_to_zar));
    let mut debits: Vec<PostingLine> = by_account
        .into_iter()
        .map(|(code, amount)| PostingLine::debit(code, in_rand(amount)))
        .collect();
    let rounding = owed - debits.iter().map(|line| line.debit).sum::<Decimal>();
    // The first of equals, as Python's `max`.
    let largest = debits.iter_mut().reduce(|largest, line| {
        if line.debit > largest.debit {
            line
        } else {
            largest
        }
    });
    if let Some(largest) = largest {
        largest.debit += rounding;
    }
    debits.push(PostingLine::credit(CODE_AP, owed));
    debits
}

/// Why a bill line cannot use this account, when it cannot: only Inventory, or an expense or
/// asset the business made itself. System and bank accounts are posted by their own documents.
pub fn account_refusal(account: &Account) -> Option<String> {
    let is_inventory = account.code == CODE_INVENTORY;
    let is_own = !account.is_system
        && !account.is_bank
        && matches!(account.kind, AccountType::Expense | AccountType::Asset);
    if !account.is_archived && (is_inventory || is_own) {
        return None;
    }
    Some(format!(
        "Account {} {} can't be used on a bill line.",
        account.code, account.name
    ))
}

#[derive(Debug, Clone)]
pub struct NewBill {
    pub supplier_id: Uuid,
    pub supplier_ref: String,
    pub issue_date: NaiveDate,
    /// `None` is 30 days after the issue date.
    pub due_date: Option<NaiveDate>,
    pub currency: String,
    /// Needed for a foreign currency.
    pub fx_to_zar: Option<Decimal>,
    pub notes: Option<String>,
    pub approval_status: BillApproval,
    pub purchase_order_id: Option<Uuid>,
    pub lines: Vec<NewBillLine>,
}

pub fn default_due_date(issue_date: NaiveDate) -> NaiveDate {
    issue_date + TimeDelta::days(DEFAULT_DUE_DAYS)
}

/// The fields an edit sends. The outer `None` leaves a field alone.
#[derive(Debug, Clone, Default)]
pub struct BillChange {
    pub supplier_ref: Option<Option<String>>,
    pub issue_date: Option<Option<NaiveDate>>,
    pub due_date: Option<Option<NaiveDate>>,
    pub currency: Option<Option<String>>,
    pub fx_to_zar: Option<Option<Decimal>>,
    pub notes: Option<Option<String>>,
    pub lines: Option<Option<Vec<NewBillLine>>>,
    /// `Some(None)` unlinks.
    pub purchase_order_id: Option<Option<Uuid>>,
}

impl BillChange {
    /// What an approved bill has already put in the books.
    pub fn touches_draft_fields(&self) -> bool {
        self.supplier_ref.is_some()
            || self.issue_date.is_some()
            || self.currency.is_some()
            || self.fx_to_zar.is_some()
            || self.lines.is_some()
            || self.purchase_order_id.is_some()
    }

    /// Python goes through them in no fixed order; only a request that empties several shows
    /// the difference.
    pub fn require_filled(&self) -> Result<()> {
        let emptied = [
            (matches!(self.supplier_ref, Some(None)), "Supplier ref"),
            (matches!(self.issue_date, Some(None)), "Issue date"),
            (matches!(self.currency, Some(None)), "Currency"),
            (matches!(self.lines, Some(None)), "Lines"),
        ];
        match emptied.iter().find(|(is_empty, _)| *is_empty) {
            Some((_, name)) => Err(Error::validation(format!("{name} can't be empty"))),
            None => Ok(()),
        }
    }
}

pub fn require_due_after_issue(issue_date: NaiveDate, due_date: NaiveDate) -> Result<()> {
    if due_date < issue_date {
        return Err(Error::validation(
            "The due date can't be before the issue date",
        ));
    }
    Ok(())
}

/// `12 Dec 2026`, as the screens show dates.
pub fn day_text(day: NaiveDate) -> String {
    format!("{} {}", day.day(), day.format("%b %Y"))
}

#[derive(Debug, Clone, PartialEq)]
pub struct BillAttachment {
    pub id: Uuid,
    pub storage_key: String,
    pub filename: String,
    pub content_type: String,
    pub uploaded_at: UtcTimestamp,
    pub uploaded_by_id: Option<Uuid>,
}

/// The PDF, PNG or JPEG type a file's own first bytes prove.
pub fn magic_content_type(data: &[u8]) -> Option<&'static str> {
    let kinds: [(&[u8], &str); 3] = [
        (b"%PDF-", "application/pdf"),
        (b"\x89PNG\r\n\x1a\n", "image/png"),
        (b"\xff\xd8\xff", "image/jpeg"),
    ];
    let kind = kinds.iter().find(|(magic, _)| data.starts_with(magic));
    kind.map(|(_, content_type)| *content_type)
}

pub fn stored_extension(content_type: &str) -> &'static str {
    match content_type {
        "image/png" => "png",
        "image/jpeg" => "jpg",
        _ => "pdf",
    }
}

/// The type of an uploaded file, when bills take it. The browser's word does not count.
pub fn accepted_file(data: &[u8]) -> Result<&'static str> {
    if data.len() > MAX_UPLOAD_BYTES {
        return Err(Error::validation("That file is larger than 8 MB."));
    }
    magic_content_type(data).ok_or_else(|| Error::validation("Choose a PDF, JPG, or PNG."))
}

/// The last 255 characters of a file's name.
pub fn attachment_name(filename: &str) -> String {
    let name = if filename.is_empty() {
        "attachment"
    } else {
        strip(filename)
    };
    let extra = name.chars().count().saturating_sub(255);
    let kept: String = name.chars().skip(extra).collect();
    if kept.is_empty() {
        "attachment".into()
    } else {
        kept
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct BillAttachmentResponse {
    pub id: Uuid,
    pub filename: String,
    pub content_type: String,
    /// With a `Z`, except for the previous release's file: that shows the bill's own time.
    #[schema(value_type = String, format = DateTime)]
    pub uploaded_at: String,
    pub uploaded_by_id: Option<Uuid>,
    /// The previous release's single file: download only.
    pub read_only: bool,
}

impl From<&BillAttachment> for BillAttachmentResponse {
    fn from(item: &BillAttachment) -> Self {
        Self {
            id: item.id,
            filename: item.filename.clone(),
            content_type: item.content_type.clone(),
            uploaded_at: item.uploaded_at.to_string(),
            uploaded_by_id: item.uploaded_by_id,
            read_only: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct BillLineResponse {
    pub id: Uuid,
    pub description: String,
    pub qty: Quantity,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub unit_amount: Decimal,
    /// Net; the line owes `amount_foreign` and `amount_vat`.
    #[schema(value_type = String, pattern = r"^(?!^[-+.]*$)[+-]?0*\d*\.?\d*$")]
    pub amount_foreign: Decimal,
    pub account_code: String,
    #[schema(value_type = Option<crate::domain::money::DecimalText>, inline)]
    pub vat_rate: Option<Decimal>,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub amount_vat: Decimal,
    pub sort_order: i32,
}

impl From<BillLine> for BillLineResponse {
    fn from(line: BillLine) -> Self {
        Self {
            id: line.id,
            description: line.description,
            qty: line.qty,
            unit_amount: line.unit_amount,
            amount_foreign: line.amount_foreign,
            account_code: line.account_code,
            vat_rate: line.vat_rate,
            amount_vat: line.amount_vat,
            sort_order: line.sort_order,
        }
    }
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct BillListItem {
    pub is_archive: bool,
    pub fx_rate_known: bool,
    pub id: Uuid,
    pub bill_number: String,
    pub supplier_id: Uuid,
    pub supplier_name: String,
    pub supplier_ref: String,
    pub issue_date: NaiveDate,
    pub due_date: Option<NaiveDate>,
    pub currency: String,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub fx_to_zar: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub amount_foreign: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub amount_zar: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub amount_paid_zar: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub amount_paid_foreign: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub balance_zar: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub balance_foreign: Decimal,
    pub payment_status: BillSettlement,
    pub approval_status: BillApproval,
    pub status: BillStatus,
    pub is_archived: bool,
    pub archived_at: Option<UtcTimestamp>,
    pub voided_at: Option<UtcTimestamp>,
    pub notes: Option<String>,
    pub attachment_count: usize,
    pub purchase_order_id: Option<Uuid>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl BillListItem {
    pub fn new(
        bill: Bill,
        supplier_name: String,
        attachments: &[BillAttachment],
        today: NaiveDate,
    ) -> Self {
        let legacy = bill.legacy_attachment(attachments);
        Self {
            bill_number: bill.display_number().to_owned(),
            balance_zar: bill.balance_zar(),
            balance_foreign: bill.balance_foreign(),
            payment_status: bill.shown_settlement(),
            status: bill.status(today),
            is_archived: bill.archived_at.is_some(),
            attachment_count: attachments.len() + usize::from(legacy.is_some()),
            is_archive: bill.is_archive,
            fx_rate_known: bill.fx_rate_known,
            id: bill.id,
            supplier_id: bill.supplier_id,
            supplier_name,
            supplier_ref: bill.supplier_ref,
            issue_date: bill.issue_date,
            due_date: bill.due_date,
            currency: bill.currency,
            fx_to_zar: bill.fx_to_zar,
            amount_foreign: bill.amount_foreign,
            amount_zar: bill.amount_zar,
            amount_paid_zar: bill.amount_paid_zar,
            amount_paid_foreign: bill.amount_paid_foreign,
            approval_status: bill.approval_status,
            archived_at: bill.archived_at,
            voided_at: bill.voided_at,
            notes: bill.notes,
            purchase_order_id: bill.purchase_order_id,
            created_at: bill.created_at,
            updated_at: bill.updated_at,
        }
    }
}

/// The list item with its lines and files. Written out, because a flattened struct has no
/// plain list of fields in the OpenAPI document.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct BillResponse {
    pub is_archive: bool,
    pub fx_rate_known: bool,
    pub id: Uuid,
    pub bill_number: String,
    pub supplier_id: Uuid,
    pub supplier_name: String,
    pub supplier_ref: String,
    pub issue_date: NaiveDate,
    pub due_date: Option<NaiveDate>,
    pub currency: String,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub fx_to_zar: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub amount_foreign: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub amount_zar: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub amount_paid_zar: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub amount_paid_foreign: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub balance_zar: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub balance_foreign: Decimal,
    pub payment_status: BillSettlement,
    pub approval_status: BillApproval,
    pub status: BillStatus,
    pub is_archived: bool,
    pub archived_at: Option<UtcTimestamp>,
    pub voided_at: Option<UtcTimestamp>,
    pub notes: Option<String>,
    pub attachment_count: usize,
    pub purchase_order_id: Option<Uuid>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub lines: Vec<BillLineResponse>,
    /// The previous release's file first, then by upload time.
    pub attachments: Vec<BillAttachmentResponse>,
}

impl BillResponse {
    pub fn new(
        bill: Bill,
        supplier_name: String,
        lines: Vec<BillLine>,
        attachments: &[BillAttachment],
        today: NaiveDate,
    ) -> Self {
        let legacy = bill.legacy_attachment(attachments);
        let item = BillListItem::new(bill, supplier_name, attachments, today);
        Self {
            lines: lines.into_iter().map(BillLineResponse::from).collect(),
            attachments: legacy
                .into_iter()
                .chain(attachments.iter().map(BillAttachmentResponse::from))
                .collect(),
            is_archive: item.is_archive,
            fx_rate_known: item.fx_rate_known,
            id: item.id,
            bill_number: item.bill_number,
            supplier_id: item.supplier_id,
            supplier_name: item.supplier_name,
            supplier_ref: item.supplier_ref,
            issue_date: item.issue_date,
            due_date: item.due_date,
            currency: item.currency,
            fx_to_zar: item.fx_to_zar,
            amount_foreign: item.amount_foreign,
            amount_zar: item.amount_zar,
            amount_paid_zar: item.amount_paid_zar,
            amount_paid_foreign: item.amount_paid_foreign,
            balance_zar: item.balance_zar,
            balance_foreign: item.balance_foreign,
            payment_status: item.payment_status,
            approval_status: item.approval_status,
            status: item.status,
            is_archived: item.is_archived,
            archived_at: item.archived_at,
            voided_at: item.voided_at,
            notes: item.notes,
            attachment_count: item.attachment_count,
            purchase_order_id: item.purchase_order_id,
            created_at: item.created_at,
            updated_at: item.updated_at,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct BillSummary {
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub owing_zar: Decimal,
    pub owing_count: usize,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub overdue_zar: Decimal,
    pub overdue_count: usize,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub due_soon_zar: Decimal,
    pub due_soon_count: usize,
    pub awaiting_approval_count: usize,
    pub draft_count: usize,
}

impl BillSummary {
    /// `bills` without imports and archived ones. A bill that awaits approval is owed too; a
    /// draft is not yet.
    pub fn of(bills: &[Bill], today: NaiveDate) -> Self {
        let soon = today + TimeDelta::days(DUE_SOON_DAYS);
        let with = |wanted: &dyn Fn(&Bill, BillStatus) -> bool| {
            let found = bills.iter().filter(|bill| wanted(bill, bill.status(today)));
            let balances: Vec<Decimal> = found.map(Bill::balance_zar).collect();
            (cents(balances.iter().sum()), balances.len())
        };
        let is_open = |status| matches!(status, BillStatus::Unpaid | BillStatus::PartiallyPaid);
        let (owing_zar, owing_count) = with(&|_, status| {
            is_open(status) || matches!(status, BillStatus::Overdue | BillStatus::AwaitingApproval)
        });
        let (overdue_zar, overdue_count) = with(&|_, status| status == BillStatus::Overdue);
        let (due_soon_zar, due_soon_count) =
            with(&|bill, status| is_open(status) && bill.due_date.is_some_and(|due| due <= soon));
        Self {
            owing_zar,
            owing_count,
            overdue_zar,
            overdue_count,
            due_soon_zar,
            due_soon_count,
            awaiting_approval_count: with(&|_, status| status == BillStatus::AwaitingApproval).1,
            draft_count: with(&|_, status| status == BillStatus::Draft).1,
        }
    }
}

/// A standing bill as its purchase order lists it.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct PurchaseOrderBillLink {
    pub id: Uuid,
    pub bill_number: String,
    pub supplier_name: String,
    pub supplier_ref: String,
    #[schema(value_type = String)]
    pub status: BillStatus,
}

/// What a bill is checked against before it is linked to a purchase order.
#[derive(Debug, Clone)]
pub struct LinkedOrder {
    pub po_number: String,
    pub supplier_id: Uuid,
    /// The numbers of its landing invoices.
    pub landing_references: Vec<String>,
}

impl LinkedOrder {
    /// The order's own supplier may bill it, and whoever sent one of its landing invoices:
    /// the shipping line or the clearing agent.
    pub fn require_bill(&self, supplier_id: Uuid, supplier_ref: &str) -> Result<()> {
        let plain = |text: &str| strip(text).to_lowercase();
        let is_landing = || {
            let wanted = plain(supplier_ref);
            self.landing_references
                .iter()
                .any(|reference| plain(reference) == wanted)
        };
        if self.supplier_id == supplier_id || is_landing() {
            return Ok(());
        }
        Err(Error::validation(format!(
            "{} is for another supplier, and this bill's reference is not one of its landing invoices.",
            self.po_number
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(value: &str) -> Decimal {
        value.parse().unwrap()
    }

    fn bill(currency: &str, fx_to_zar: &str, amount_foreign: Decimal) -> Bill {
        let now = Timestamp::new("2026-10-01T08:00:00".parse().unwrap());
        let mut bill = Bill {
            id: Uuid::nil(),
            bill_number: "BILL-0001".into(),
            is_archive: false,
            supplier_id: Uuid::nil(),
            supplier_ref: "S-1".into(),
            issue_date: "2026-10-01".parse().unwrap(),
            due_date: "2026-10-31".parse().ok(),
            currency: currency.into(),
            fx_to_zar: d(fx_to_zar),
            fx_rate_known: true,
            amount_foreign,
            amount_zar: amount_foreign * d(fx_to_zar),
            amount_paid_zar: Decimal::ZERO,
            amount_paid_foreign: Decimal::ZERO,
            payment_status: SettlementStatus::Unpaid,
            pdf_storage_key: None,
            approval_status: BillApproval::Approved,
            archived_at: None,
            archived_by_id: None,
            voided_at: None,
            voided_by_id: None,
            notes: None,
            purchase_order_id: None,
            created_at: now,
            updated_at: now,
        };
        bill.payment_status = bill.settlement();
        bill
    }

    fn line(unit_amount: &str, account_code: &str, vat: BillLineVat) -> BillLine {
        let new = NewBillLine {
            description: "Wood".into(),
            qty: 1,
            unit_amount: d(unit_amount),
            account_code: account_code.into(),
            vat,
        };
        new.priced(Uuid::from_u128(1), 0, d("0.15"))
    }

    /// The journal of the same bill in the Python app (`fixtures/billing_bills.json`).
    #[test]
    fn a_foreign_bills_rounding_cent_goes_to_its_largest_debit() {
        let lines = [
            line("33.33", "1300", BillLineVat::None),
            line("33.33", "6000", BillLineVat::None),
            line("33.335", "1300", BillLineVat::Standard),
        ];
        let bill = bill("USD", "18.1234567", total(&lines).unwrap());
        let posted = posting_lines(&bill, &lines);
        let shown: Vec<(&str, String, String)> = posted
            .iter()
            .map(|line| {
                let side = |amount: Decimal| cents(amount).to_string();
                (line.code.as_str(), side(line.debit), side(line.credit))
            })
            .collect();
        let row = |code, debit: &str, credit: &str| (code, debit.to_owned(), credit.to_owned());
        assert_eq!(
            shown,
            [
                row("1300", "1208.29", "0.00"),
                row("6000", "604.05", "0.00"),
                row("2200", "90.62", "0.00"),
                row("2100", "0.00", "1902.96"),
            ]
        );
    }

    #[test]
    fn one_word_says_how_a_bill_stands() {
        let due: NaiveDate = "2026-10-31".parse().unwrap();
        let late = due.succ_opt().unwrap();
        let open = bill("ZAR", "1", d("100"));
        assert_eq!(open.status(due), BillStatus::Unpaid);
        assert_eq!(open.status(late), BillStatus::Overdue);
        let mut paid = open.clone();
        paid.settle(d("40"), d("40"));
        paid.payment_status = paid.settlement();
        assert_eq!(paid.status(due), BillStatus::PartiallyPaid);
        paid.settle(d("60"), d("60"));
        paid.payment_status = paid.settlement();
        assert_eq!(paid.status(late), BillStatus::Paid);
        let draft = Bill {
            approval_status: BillApproval::Draft,
            ..open.clone()
        };
        assert_eq!(draft.status(late), BillStatus::Draft);
        let void = Bill {
            voided_at: Some(UtcTimestamp(open.created_at.and_utc())),
            ..open
        };
        assert_eq!(void.status(late), BillStatus::Void);
        assert_eq!(void.balance_zar(), Decimal::ZERO);
    }

    #[test]
    fn a_file_keeps_the_end_of_its_name() {
        let long = format!("{}.pdf", "é".repeat(300));
        let kept = attachment_name(&long);
        assert_eq!(kept.chars().count(), 255);
        assert!(kept.ends_with(".pdf"));
        assert_eq!(attachment_name("  "), "attachment");
        assert_eq!(attachment_name(""), "attachment");
        assert_eq!(attachment_name(" a.pdf "), "a.pdf");
    }

    #[test]
    fn days_read_as_on_the_screens() {
        assert_eq!(day_text("2026-12-02".parse().unwrap()), "2 Dec 2026");
    }
}
