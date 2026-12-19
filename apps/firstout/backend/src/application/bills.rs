//! Supplier bills: drafts, approval into the books, voiding and their files.

use uuid::Uuid;

use super::{
    books_events, books_periods::assert_date_postable, ledger, numbering, party_archive,
    ports::Storage, team_settings,
};
use crate::{
    domain::{
        accounts::AccountOption,
        bills::{
            Bill, BillApproval, BillAttachment, BillChange, BillLine, BillListItem, BillResponse,
            BillSummary, NewBill, NewBillLine, PurchaseOrderBillLink, accepted_file,
            account_refusal, attachment_name, day_text, default_due_date, posting_lines,
            require_due_after_issue, stored_extension, total,
        },
        books_events::{BooksDocumentType, BooksEventAction},
        error::{Error, Found, Result},
        journals::{JournalDocumentType, JournalScope, Posting},
        landed_cost::{convert_bill_to_zar, resolve_fx},
        money::format_money,
        numbering::DocumentType,
        page::{Page, PageParams},
        settlement::SettlementStatus,
        suppliers::normalize_currency,
        tax_invoices::tidy_note,
        text::strip,
        time::UtcTimestamp,
    },
    infrastructure::{
        db::{Tx, accounts, bills, books_periods, journals, payments, suppliers},
        storage::StorageError,
    },
};

const NOT_FOUND: &str = "Bill not found";
const NO_ATTACHMENT: &str = "Bill attachment not found";

// Reading.

pub fn list(tx: &mut Tx<'_>, params: &PageParams) -> Result<Page<BillListItem>> {
    let page = bills::list_page(tx, params)?;
    Ok(Page {
        items: list_items(tx, page.items)?,
        total: page.total,
    })
}

/// In no particular order, and unlike `list` with imports.
pub fn list_by_ids(tx: &mut Tx<'_>, ids: &[Uuid]) -> Result<Vec<BillListItem>> {
    let found = bills::list_by_ids(tx, ids)?;
    list_items(tx, found)
}

fn list_items(tx: &mut Tx<'_>, found: Vec<(Bill, String)>) -> Result<Vec<BillListItem>> {
    let ids: Vec<Uuid> = found.iter().map(|(bill, _)| bill.id).collect();
    let files = bills::attachments(tx, &ids)?;
    let today = tx.today();
    Ok(found
        .into_iter()
        .map(|(bill, supplier_name)| {
            let files = files.get(&bill.id).map(Vec::as_slice).unwrap_or_default();
            BillListItem::new(bill, supplier_name, files, today)
        })
        .collect())
}

pub fn get(tx: &mut Tx<'_>, id: Uuid) -> Result<BillResponse> {
    let bill = bills::by_id(tx, id)?.found(NOT_FOUND)?;
    let lines = bills::lines(tx, id)?;
    let files = files_of(tx, id)?;
    let names = suppliers::names_by_ids(tx, &[bill.supplier_id])?;
    let supplier_name = names.get(&bill.supplier_id).cloned().unwrap_or_default();
    let today = tx.today();
    Ok(BillResponse::new(bill, supplier_name, lines, &files, today))
}

fn files_of(tx: &mut Tx<'_>, id: Uuid) -> Result<Vec<BillAttachment>> {
    Ok(bills::attachments(tx, &[id])?
        .remove(&id)
        .unwrap_or_default())
}

pub fn summary(tx: &mut Tx<'_>) -> Result<BillSummary> {
    let today = tx.today();
    Ok(BillSummary::of(&bills::list_active(tx)?, today))
}

/// The accounts a bill line may use.
pub fn line_accounts(tx: &mut Tx<'_>) -> Result<Vec<AccountOption>> {
    let team_id = tx.team_id()?;
    Ok(accounts::list(tx, team_id)?
        .into_iter()
        .filter(|account| account_refusal(account).is_none())
        .map(AccountOption::from)
        .collect())
}

/// The bills that stand for a purchase order: not void, and no archived draft.
pub fn linked_to_order(tx: &mut Tx<'_>, order_id: Uuid) -> Result<Vec<PurchaseOrderBillLink>> {
    let today = tx.today();
    Ok(bills::list_for_order(tx, order_id)?
        .into_iter()
        .map(|(bill, supplier_name)| PurchaseOrderBillLink {
            status: bill.status(today),
            id: bill.id,
            bill_number: bill.bill_number,
            supplier_name,
            supplier_ref: bill.supplier_ref,
        })
        .collect())
}

// Capturing and changing.

/// Captures a bill, and posts it when it is approved from the start. `note` replaces the line
/// that its history starts with.
pub fn create(
    tx: &mut Tx<'_>,
    new: &NewBill,
    user_id: Option<Uuid>,
    note: Option<&str>,
) -> Result<BillResponse> {
    let id = stage_create(tx, new, user_id, note)?;
    get(tx, id)
}

/// Stages the bill, its optional posting and its history for the caller's transaction.
pub fn stage_create(
    tx: &mut Tx<'_>,
    new: &NewBill,
    user_id: Option<Uuid>,
    note: Option<&str>,
) -> Result<Uuid> {
    party_archive::require_active_supplier(tx, new.supplier_id)?;
    let currency = normalize_currency(Some(&new.currency));
    let fx_to_zar = resolve_fx(&currency, new.fx_to_zar)?;
    require_free_reference(tx, new.supplier_id, &new.supplier_ref, None)?;
    if let Some(order_id) = new.purchase_order_id {
        require_linkable(tx, order_id, new.supplier_id, &new.supplier_ref)?;
    }
    let lines = price_lines(tx, &new.lines)?;
    let amount_foreign = total(&lines)?;
    let now = tx.now();
    let bill = Bill {
        id: Uuid::new_v4(),
        bill_number: numbering::allocate(tx, DocumentType::Bill)?,
        is_archive: false,
        supplier_id: new.supplier_id,
        supplier_ref: new.supplier_ref.clone(),
        issue_date: new.issue_date,
        due_date: Some(
            new.due_date
                .unwrap_or_else(|| default_due_date(new.issue_date)),
        ),
        amount_zar: convert_bill_to_zar(amount_foreign, &currency, fx_to_zar),
        currency,
        fx_to_zar,
        fx_rate_known: true,
        amount_foreign,
        amount_paid_zar: Default::default(),
        amount_paid_foreign: Default::default(),
        payment_status: SettlementStatus::Unpaid, // Worked out when it is stored.
        pdf_storage_key: None,
        approval_status: new.approval_status,
        archived_at: None,
        archived_by_id: None,
        voided_at: None,
        voided_by_id: None,
        notes: tidy_note(new.notes.as_deref()),
        purchase_order_id: new.purchase_order_id,
        created_at: now,
        updated_at: now,
    };
    bills::insert(tx, &bill, &lines)?;
    if bill.is_approved() {
        post(tx, &bill, &lines)?;
    }
    let saved = match new.approval_status {
        BillApproval::Draft => Some("Saved as a draft"),
        BillApproval::AwaitingApproval => Some("Saved for approval"),
        BillApproval::Approved => None,
    };
    let note = note.filter(|note| !note.is_empty()).or(saved);
    log(tx, bill.id, BooksEventAction::Created, user_id, note)?;
    Ok(bill.id)
}

/// Changes the due date and notes of any bill, and the rest of one that is not yet approved.
pub fn update(tx: &mut Tx<'_>, id: Uuid, change: BillChange, user_id: Option<Uuid>) -> Result<()> {
    let before = lock_active(tx, id)?;
    let is_draft_change = change.touches_draft_fields();
    if is_draft_change && before.is_approved() {
        return Err(Error::validation(
            "An approved bill can only change its due date and notes. \
             Its amounts, dates and reference are already in the books.",
        ));
    }
    change.require_filled()?;

    let mut bill = before.clone();
    let reference = change.supplier_ref.clone().flatten();
    if let Some(reference) = &reference {
        require_free_reference(tx, bill.supplier_id, reference, Some(id))?;
    }
    let order_id = change.purchase_order_id.unwrap_or(bill.purchase_order_id);
    if let Some(order_id) = order_id
        && (change.purchase_order_id.is_some() || change.supplier_ref.is_some())
    {
        let reference = reference.as_ref().unwrap_or(&bill.supplier_ref);
        require_linkable(tx, order_id, bill.supplier_id, reference)?;
    }
    bill.issue_date = change.issue_date.flatten().unwrap_or(bill.issue_date);
    if let Some(due_date) = change.due_date {
        bill.due_date = Some(due_date.ok_or_else(|| Error::validation("A bill needs a due date"))?);
    }
    if let Some(due_date) = bill.due_date {
        require_due_after_issue(bill.issue_date, due_date)?;
    }
    if change.currency.is_some() || change.fx_to_zar.is_some() || change.lines.is_some() {
        let typed = change.currency.as_ref().and_then(Option::as_deref);
        let currency = normalize_currency(Some(typed.unwrap_or(&bill.currency)));
        // A new currency needs its own rate: the old one is never carried across.
        let rate = match change.fx_to_zar {
            Some(rate) => rate,
            None => (currency == bill.currency).then_some(bill.fx_to_zar),
        };
        bill.fx_to_zar = resolve_fx(&currency, rate)?;
        bill.amount_foreign = match change.lines.flatten() {
            Some(lines) => {
                let lines = price_lines(tx, &lines)?;
                let amount = total(&lines)?;
                bills::replace_lines(tx, id, &lines)?;
                amount
            }
            None => total(&bills::lines(tx, id)?)?,
        };
        bill.amount_zar = convert_bill_to_zar(bill.amount_foreign, &currency, bill.fx_to_zar);
        bill.currency = currency;
    }
    if let Some(reference) = reference {
        bill.supplier_ref = reference;
    }
    if let Some(order_id) = change.purchase_order_id {
        bill.purchase_order_id = order_id;
    }
    if let Some(notes) = change.notes {
        bill.notes = tidy_note(notes.as_deref());
    }
    save(tx, &before, &bill)?;
    if is_draft_change {
        let action = BooksEventAction::Updated;
        log(tx, id, action, user_id, Some("Draft changed"))?;
    }
    Ok(())
}

fn save(tx: &mut Tx<'_>, before: &Bill, bill: &Bill) -> Result<()> {
    let now = tx.now();
    Ok(bills::save(tx, before, bill, now)?)
}

/// Locks a bill for a change. An import refuses every change.
pub fn lock(tx: &mut Tx<'_>, id: Uuid) -> Result<Bill> {
    let bill = bills::lock(tx, id)?.found(NOT_FOUND)?;
    bill.require_operational()?;
    Ok(bill)
}

fn lock_active(tx: &mut Tx<'_>, id: Uuid) -> Result<Bill> {
    let bill = bills::lock(tx, id)?.found(NOT_FOUND)?;
    bill.require_active()?;
    Ok(bill)
}

/// A supplier's invoice number is on one bill only. A blank one is not checked.
fn require_free_reference(
    tx: &mut Tx<'_>,
    supplier_id: Uuid,
    reference: &str,
    except: Option<Uuid>,
) -> Result<()> {
    let reference = strip(reference);
    if !reference.is_empty() && bills::supplier_ref_is_taken(tx, supplier_id, reference, except)? {
        return Err(Error::conflict(
            "This supplier invoice number is already on a bill.",
        ));
    }
    Ok(())
}

fn require_linkable(
    tx: &mut Tx<'_>,
    order_id: Uuid,
    supplier_id: Uuid,
    supplier_ref: &str,
) -> Result<()> {
    bills::linked_order(tx, order_id)?
        .found("Purchase order not found")?
        .require_bill(supplier_id, supplier_ref)
}

/// Checks each line's account and works out its net amount and VAT.
fn price_lines(tx: &mut Tx<'_>, lines: &[NewBillLine]) -> Result<Vec<BillLine>> {
    let mut codes: Vec<&str> = lines
        .iter()
        .map(|line| line.account_code.as_str())
        .collect();
    codes.sort_unstable();
    codes.dedup();
    let known = accounts::list_by_codes(tx, &codes)?;
    for code in codes {
        let account = known.iter().find(|account| account.code == code);
        let account =
            account.ok_or_else(|| Error::validation(format!("Account {code} not found")))?;
        if let Some(refusal) = account_refusal(account) {
            return Err(Error::validation(refusal));
        }
    }
    let rate = team_settings::current_vat_rate(tx)?;
    Ok((0..)
        .zip(lines)
        .map(|(index, line)| line.priced(Uuid::new_v4(), index, rate))
        .collect())
}

fn post(tx: &mut Tx<'_>, bill: &Bill, lines: &[BillLine]) -> Result<()> {
    let memo = format!("Supplier bill {}", bill.bill_number);
    let lines = posting_lines(bill, lines);
    let posting = Posting::new(JournalDocumentType::Bill, bill.id, &memo, &lines);
    ledger::post(tx, &posting.on(bill.issue_date)).map(|_| ())
}

fn log(
    tx: &mut Tx<'_>,
    bill_id: Uuid,
    action: BooksEventAction,
    user_id: Option<Uuid>,
    note: Option<&str>,
) -> Result<()> {
    books_events::record(tx, BooksDocumentType::Bill, bill_id, action, user_id, note)
}

// From draft to the books and back.

pub fn submit(tx: &mut Tx<'_>, id: Uuid) -> Result<()> {
    let before = lock_active(tx, id)?;
    if before.approval_status != BillApproval::Draft {
        return Err(Error::validation(
            "Only a draft can be submitted for approval",
        ));
    }
    let bill = Bill {
        approval_status: BillApproval::AwaitingApproval,
        ..before.clone()
    };
    save(tx, &before, &bill)?;
    Ok(())
}

/// Approves a draft or a submitted bill and posts it on its issue date. A locked period
/// refuses it: the date is never moved for the user.
pub fn approve(tx: &mut Tx<'_>, id: Uuid, user_id: Uuid) -> Result<()> {
    let before = lock_active(tx, id)?;
    if before.is_approved() {
        return Err(Error::validation("This bill is already approved"));
    }
    if let Some(period) = books_periods::locked_covering(tx, before.issue_date)? {
        return Err(Error::conflict(format!(
            "The books from {} to {} are locked, so this bill can't be posted on its issue date, {}. \
             Edit the bill and change its issue date to an open period, then approve it.",
            day_text(period.period_from),
            day_text(period.period_to),
            day_text(before.issue_date)
        )));
    }
    let bill = Bill {
        approval_status: BillApproval::Approved,
        ..before.clone()
    };
    save(tx, &before, &bill)?;
    let lines = bills::lines(tx, id)?;
    post(tx, &bill, &lines)?;
    let action = BooksEventAction::Posted;
    log(tx, id, action, Some(user_id), Some("Approved for payment"))?;
    Ok(())
}

/// Hides a bill from the active list, or shows it again. Its journal and payments stay.
pub fn set_archived(
    tx: &mut Tx<'_>,
    id: Uuid,
    archived: bool,
    user_id: Uuid,
) -> Result<BillResponse> {
    stage_set_archived(tx, id, archived, user_id)?;
    get(tx, id)
}

pub fn stage_set_archived(tx: &mut Tx<'_>, id: Uuid, archived: bool, user_id: Uuid) -> Result<()> {
    let before = lock(tx, id)?;
    if before.voided_at.is_some() {
        return Err(Error::validation(
            "A void bill stays archived. Capture a new bill if one is owed.",
        ));
    }
    if before.archived_at.is_some() == archived {
        return Err(Error::validation(if archived {
            "This bill is already archived"
        } else {
            "This bill is not archived"
        }));
    }
    let owing = before.balance_foreign();
    if archived && before.is_approved() && owing > Default::default() {
        // Hidden from what is owing and from payments, while Accounts payable still holds it.
        return Err(Error::validation(format!(
            "This bill still owes {}. Void it or pay it first.",
            format_money(owing, &before.currency)
        )));
    }
    if !archived && !before.is_approved() {
        // An archived draft gave up its reference, which may be on another bill now.
        require_free_reference(tx, before.supplier_id, &before.supplier_ref, Some(id))?;
    }
    let now = UtcTimestamp(tx.now().and_utc());
    let bill = Bill {
        archived_at: archived.then_some(now),
        archived_by_id: archived.then_some(user_id),
        ..before.clone()
    };
    save(tx, &before, &bill)?;
    Ok(())
}

/// Reverses the posting of an approved bill on its own date, and archives it. Nothing may be
/// paid on it.
pub fn void(tx: &mut Tx<'_>, id: Uuid, user_id: Uuid) -> Result<()> {
    let before = lock_active(tx, id)?;
    if !before.is_approved() {
        return Err(Error::validation(
            "This bill was never approved. Discard the draft instead.",
        ));
    }
    if payments::bill_has_payment(tx, id, false)? || !before.amount_paid_foreign.is_zero() {
        return Err(Error::validation(
            "This bill has payments. Void its payments first, then void the bill.",
        ));
    }
    let kind = JournalDocumentType::Bill;
    let entries = journals::list_posted_for_document(tx, kind, id, JournalScope::All)?;
    for entry in &entries {
        assert_date_postable(tx, entry.entry_date)?;
    }
    let memo = format!("Void of bill {}", before.bill_number);
    for entry in &entries {
        ledger::reverse(tx, entry, &memo, Some((kind, id)))?;
    }
    let now = Some(UtcTimestamp(tx.now().and_utc()));
    let bill = Bill {
        voided_at: now,
        archived_at: now,
        voided_by_id: Some(user_id),
        archived_by_id: Some(user_id),
        ..before.clone()
    };
    save(tx, &before, &bill)?;
    log(tx, id, BooksEventAction::Voided, Some(user_id), None)?;
    Ok(())
}

/// Deletes a bill that never reached the books. Returns the keys of its files, for
/// `delete_files` after the commit.
pub fn discard_draft(tx: &mut Tx<'_>, id: Uuid, user_id: Uuid) -> Result<Vec<String>> {
    let bill = lock(tx, id)?;
    if bill.is_approved() {
        return Err(Error::validation(
            "An approved bill is in the books and can't be discarded.",
        ));
    }
    // Approval comes before any payment or posting, so these are guards only.
    let kind = JournalDocumentType::Bill;
    let is_used = payments::bill_has_payment(tx, id, true)?
        || !journals::list_posted_for_document(tx, kind, id, JournalScope::All)?.is_empty();
    if is_used {
        return Err(Error::validation(
            "This bill has payments or ledger entries and can't be discarded.",
        ));
    }
    let files = files_of(tx, id)?.into_iter().map(|file| file.storage_key);
    let legacy = bill.pdf_storage_key.filter(|key| !key.is_empty());
    let mut keys: Vec<String> = files.chain(legacy).collect();
    keys.sort_unstable();
    keys.dedup();
    let note = format!("Draft {} discarded", bill.bill_number);
    let action = BooksEventAction::Updated;
    log(tx, id, action, Some(user_id), Some(&note))?;
    bills::delete(tx, id)?;
    Ok(keys)
}

// Files.

/// Deletes files no bill names any more. One that is gone already is fine.
pub fn delete_files(storage: &dyn Storage, tenant: Uuid, keys: &[String]) -> Result<()> {
    keys.iter().try_for_each(|key| storage.delete(tenant, key))
}

pub fn add_attachment(
    tx: &mut Tx<'_>,
    id: Uuid,
    filename: &str,
    data: &[u8],
    user_id: Uuid,
) -> Result<()> {
    let bill = bills::by_id(tx, id)?.found(NOT_FOUND)?;
    bill.require_active()?;
    let content_type = accepted_file(data)?;
    let attachment_id = Uuid::new_v4();
    let extension = stored_extension(content_type);
    let path = format!("bills/{id}/{attachment_id}.{extension}");
    let team_id = tx.team_id()?;
    let storage_key =
        tx.ports()
            .storage
            .save(team_id, &path, data)
            .map_err(|error| match error {
                Error::Internal(ref cause)
                    if matches!(cause.downcast_ref(), Some(StorageError::Exists)) =>
                {
                    Error::conflict("Bill attachment already exists")
                }
                other => other,
            })?;
    let attachment = BillAttachment {
        id: attachment_id,
        storage_key,
        filename: attachment_name(filename),
        content_type: content_type.into(),
        uploaded_at: UtcTimestamp(tx.now().and_utc()),
        uploaded_by_id: Some(user_id),
    };
    bills::insert_attachment(tx, id, &attachment)?;
    Ok(())
}

/// Where a file is stored and the name to download it as.
pub fn attachment_file(
    tx: &mut Tx<'_>,
    id: Uuid,
    attachment_id: Uuid,
) -> Result<(Option<String>, String)> {
    let bill = bills::by_id(tx, id)?.found(NOT_FOUND)?;
    let files = files_of(tx, id)?;
    let legacy = bill.legacy_attachment(&files);
    if let Some(legacy) = legacy.filter(|legacy| legacy.id == attachment_id) {
        return Ok((bill.pdf_storage_key, legacy.filename));
    }
    let file = files.into_iter().find(|file| file.id == attachment_id);
    let file = file.found(NO_ATTACHMENT)?;
    Ok((Some(file.storage_key), file.filename))
}

/// Takes a file off a bill. Returns its key too, for `delete_files` after the commit.
pub fn remove_attachment(tx: &mut Tx<'_>, id: Uuid, attachment_id: Uuid) -> Result<String> {
    let before = bills::by_id(tx, id)?.found(NOT_FOUND)?;
    before.require_active()?;
    let files = files_of(tx, id)?;
    let file = files.into_iter().find(|file| file.id == attachment_id);
    let file = file.found(NO_ATTACHMENT)?;
    if before.pdf_storage_key.as_deref() == Some(file.storage_key.as_str()) {
        // The previous release must not offer a file that is gone.
        let bill = Bill {
            pdf_storage_key: None,
            ..before.clone()
        };
        save(tx, &before, &bill)?;
    }
    bills::delete_attachment(tx, file.id)?;
    Ok(file.storage_key)
}
