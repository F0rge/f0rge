from __future__ import annotations

import asyncio
import datetime
import uuid
from decimal import ROUND_HALF_UP, Decimal
from typing import Optional

from fastapi import UploadFile
from fastapi.responses import Response
from sqlalchemy import func, select, true
from sqlalchemy.ext.asyncio import AsyncSession
from sqlalchemy.orm import selectinload

from app.shop_dates import shop_today
from app.crud.account import AccountCRUD
from app.crud.bill import BillCRUD
from app.crud.books_period import BooksPeriodCRUD
from app.crud.supplier import SupplierCRUD
from app.services.party_archive import require_active_supplier
from app.services.archive_documents import assert_operational_document, bill_display_number
from app.crud.journal import JournalCRUD
from app.models.bill import (
    Bill,
    BillApprovalStatus,
    BillAttachment,
    BillLine,
    bill_frees_supplier_ref,
)
from app.models.books_event import BooksDocumentType, BooksEventAction
from app.models.account import Account, AccountType
from app.models.journal import JournalDocumentType
from app.models.payment import Payment
from app.models.purchase_order import PurchaseOrder
from app.schemas.bill import (
    BillAttachmentResponse,
    BillCreate,
    BillLineCreate,
    BillLineResponse,
    BillListItem,
    BillResponse,
    BillSummary,
    BillUpdate,
)
from app.schemas.account import AccountOption
from app.schemas.page import Page, PageParams
from app.schemas.purchase_order import PurchaseOrderBillLink
from app.services.books_events import BooksEventService
from app.services.books_periods import BooksPeriodLockedError, assert_date_postable
from app.services.chart_of_accounts import (
    CODE_AP,
    CODE_INVENTORY,
    CODE_VAT,
    LedgerPostingService,
)
from app.services.document_intake.extract import (
    MAX_UPLOAD_BYTES,
    magic_content_type,
    stored_extension,
)
from app.services.object_storage import delete_object, save_bytes
from app.services.packing_sheet import convert_bill_to_zar
from app.services.journals import JournalService
from app.services.settlement import SettlementStatus, cents, format_money
from app.services.stored_pdf import media_type_for_storage_key, serve_stored_pdf
from app.services.suppliers import SupplierService
from app.services.vat import CENT, current_vat_rate
from f0rge_core.exceptions import ConflictError, NotFoundError, ValidationError
from f0rge_db.crud import unit_of_work

DEFAULT_DUE_DAYS = 30
DUE_SOON_DAYS = 7
# BillUpdate fields that only a bill not yet approved (so not yet posted) may change.
DRAFT_ONLY_FIELDS = frozenset(
    {"supplier_ref", "issue_date", "currency", "fx_to_zar", "lines", "purchase_order_id"}
)


def _day(value: datetime.date) -> str:
    """12 Dec 2026, as the screens show dates."""
    return f"{value.day} {value:%b %Y}"


def void_or(bill: Bill, balance: Decimal) -> Decimal:
    return Decimal(0) if bill.voided_at is not None else balance


def bill_account_refusal(account: Account) -> Optional[str]:
    """Why a bill line can't use this account: only Inventory or a user's expense or asset.

    System accounts (receivables, payables, VAT control, sales, cost of sales) and bank
    accounts are posted by their own documents, never by a bill line.
    """
    if account.code == CODE_INVENTORY and not account.is_archived:
        return None
    if (
        account.is_archived
        or account.is_system
        or account.is_bank
        or account.type not in {AccountType.EXPENSE, AccountType.ASSET}
    ):
        return f"Account {account.code} {account.name} can't be used on a bill line."
    return None


async def linked_bills(db: AsyncSession, po_id: uuid.UUID) -> list[PurchaseOrderBillLink]:
    """Bills linked to a purchase order that still stand: not void, not a freed archived draft."""
    bills = await db.scalars(
        select(Bill)
        .options(selectinload(Bill.supplier))
        .where(
            Bill.purchase_order_id == po_id,
            Bill.voided_at.is_(None),
            ~bill_frees_supplier_ref(),
        )
        .order_by(Bill.bill_number)
    )
    today = shop_today()
    return [
        PurchaseOrderBillLink(
            id=bill.id,
            bill_number=bill.bill_number,
            supplier_name=bill.supplier.name,
            supplier_ref=bill.supplier_ref,
            status=bill_status(bill, today),
        )
        for bill in bills
    ]


def bill_status(bill: Bill, today: datetime.date) -> str:
    if bill.is_archive:
        return "unknown"
    if bill.voided_at is not None:
        return "void"
    if bill.approval_status != BillApprovalStatus.APPROVED:
        return bill.approval_status.value
    if bill.payment_status == SettlementStatus.PAID:
        return "paid"
    if bill.due_date is not None and bill.due_date < today:
        return "overdue"
    return bill.payment_status.value


class BillService:
    def __init__(self, db: AsyncSession) -> None:
        self.db = db
        self.crud = BillCRUD(db)
        self.supplier_crud = SupplierCRUD(db)
        self.posting = LedgerPostingService(db)
        self.events = BooksEventService(db)

    async def list(self, params: PageParams) -> Page[BillListItem]:
        bills, total = await self.crud.list_page(
            limit=params.limit,
            offset=params.offset,
            q=params.q,
        )
        return Page(
            items=[self._to_list_item(bill) for bill in bills],
            total=total,
        )

    async def list_by_ids(self, bill_ids: list[uuid.UUID]) -> list[BillListItem]:
        return [self._to_list_item(bill) for bill in await self.crud.list_by_ids(bill_ids)]

    async def get(self, bill_id: uuid.UUID) -> BillResponse:
        return self._to_response(await self._load(bill_id))

    async def summary(self) -> BillSummary:
        today = shop_today()
        soon = today + datetime.timedelta(days=DUE_SOON_DAYS)
        rows = [
            self._to_list_item(bill)
            for bill in await self.crud.list_all(include_imported=False)
            if bill.archived_at is None
        ]
        owing = [row for row in rows if row.status in {"unpaid", "partially_paid", "overdue"}]
        overdue = [row for row in owing if row.status == "overdue"]
        due_soon = [
            row
            for row in owing
            if row.status != "overdue" and row.due_date and row.due_date <= soon
        ]
        # Awaiting approval is owed too; only drafts are not yet a liability.
        awaiting = [row for row in rows if row.status == "awaiting_approval"]
        return BillSummary(
            owing_zar=cents(sum((row.balance_zar for row in owing + awaiting), Decimal(0))),
            owing_count=len(owing) + len(awaiting),
            overdue_zar=cents(sum((row.balance_zar for row in overdue), Decimal(0))),
            overdue_count=len(overdue),
            due_soon_zar=cents(sum((row.balance_zar for row in due_soon), Decimal(0))),
            due_soon_count=len(due_soon),
            awaiting_approval_count=len(awaiting),
            draft_count=sum(1 for row in rows if row.status == "draft"),
        )

    async def create(
        self,
        data: BillCreate,
        user_id: Optional[uuid.UUID] = None,
        note: Optional[str] = None,
    ) -> BillResponse:
        await require_active_supplier(self.db, data.supplier_id)
        approved = data.approval_status == BillApprovalStatus.APPROVED.value

        currency = SupplierService.normalize_currency(data.currency)
        fx_to_zar = self._resolve_fx(currency, data.fx_to_zar)
        await self._reject_duplicate_supplier_ref(data.supplier_id, data.supplier_ref)
        if data.purchase_order_id is not None:
            await self._check_purchase_order(
                data.purchase_order_id, data.supplier_id, data.supplier_ref
            )

        line_models = await self._line_models(data.lines)
        amount_foreign = self._total(line_models)
        amount_zar = convert_bill_to_zar(amount_foreign, currency, fx_to_zar)
        bill = Bill(
            bill_number="",
            supplier_id=data.supplier_id,
            supplier_ref=data.supplier_ref,
            issue_date=data.issue_date,
            due_date=data.due_date or data.issue_date + datetime.timedelta(days=DEFAULT_DUE_DAYS),
            currency=currency,
            fx_to_zar=fx_to_zar,
            amount_foreign=amount_foreign,
            amount_zar=amount_zar,
            amount_paid_zar=Decimal(0),
            approval_status=BillApprovalStatus(data.approval_status),
            notes=(data.notes or "").strip() or None,
            purchase_order_id=data.purchase_order_id,
            lines=line_models,
            attachments=[],
        )

        async with unit_of_work(self.db):
            bill.bill_number = await self.crud.get_next_bill_number()
            await self.crud.add_and_flush(bill)
            if approved:
                await self._post(bill)
            await self.events.record(
                BooksDocumentType.BILL,
                bill.id,
                BooksEventAction.CREATED,
                actor_user_id=user_id,
                note=note
                or {
                    "draft": "Saved as a draft",
                    "awaiting_approval": "Saved for approval",
                }.get(data.approval_status),
            )
            await self.crud.commit_refresh(bill)

        return await self.get(bill.id)

    async def update(
        self, bill_id: uuid.UUID, data: BillUpdate, user_id: Optional[uuid.UUID] = None
    ) -> BillResponse:
        bill = await self._load(bill_id, operational=True, for_update=True)
        fields = data.model_fields_set
        draft_fields = fields & DRAFT_ONLY_FIELDS
        if draft_fields and bill.approval_status == BillApprovalStatus.APPROVED:
            raise ValidationError(
                "An approved bill can only change its due date and notes. "
                "Its amounts, dates and reference are already in the books."
            )
        for name in draft_fields - {"fx_to_zar", "purchase_order_id"}:
            if getattr(data, name) is None:
                raise ValidationError(f"{name.replace('_', ' ').capitalize()} can't be empty")

        # Check everything before changing the bill, so a refusal leaves it as it was.
        if "supplier_ref" in fields:
            assert data.supplier_ref is not None
            await self._reject_duplicate_supplier_ref(
                bill.supplier_id, data.supplier_ref, exclude_id=bill.id
            )
        po_id = data.purchase_order_id if "purchase_order_id" in fields else bill.purchase_order_id
        if po_id is not None and fields & {"purchase_order_id", "supplier_ref"}:
            await self._check_purchase_order(
                po_id, bill.supplier_id, data.supplier_ref or bill.supplier_ref
            )
        issue_date = data.issue_date or bill.issue_date
        due_date = data.due_date if "due_date" in fields else bill.due_date
        if "due_date" in fields and due_date is None:
            raise ValidationError("A bill needs a due date")
        if due_date is not None and due_date < issue_date:
            raise ValidationError("The due date can't be before the issue date")
        if fields & {"currency", "fx_to_zar", "lines"}:
            currency = SupplierService.normalize_currency(data.currency or bill.currency)
            # A new currency needs its own rate; never carry the old one across.
            keep_rate = "fx_to_zar" not in fields and currency == bill.currency
            fx_to_zar = self._resolve_fx(currency, bill.fx_to_zar if keep_rate else data.fx_to_zar)
            lines = await self._line_models(data.lines) if data.lines is not None else None
            amount_foreign = self._total(lines if lines is not None else bill.lines)
            bill.currency, bill.fx_to_zar = currency, fx_to_zar
            if lines is not None:
                bill.lines = lines
            bill.amount_foreign = amount_foreign
            bill.amount_zar = convert_bill_to_zar(amount_foreign, currency, fx_to_zar)
        if data.supplier_ref is not None:
            bill.supplier_ref = data.supplier_ref
        bill.issue_date, bill.due_date = issue_date, due_date
        if "purchase_order_id" in fields:
            bill.purchase_order_id = data.purchase_order_id
        if "notes" in fields:
            bill.notes = (data.notes or "").strip() or None

        async with unit_of_work(self.db):
            if draft_fields:
                await self.events.record(
                    BooksDocumentType.BILL,
                    bill.id,
                    BooksEventAction.UPDATED,
                    actor_user_id=user_id,
                    note="Draft changed",
                )
        return await self.get(bill.id)

    async def discard_draft(self, bill_id: uuid.UUID, user_id: uuid.UUID) -> None:
        """Delete a bill that never reached the books; its files go with it."""
        bill = await self._load(bill_id, for_update=True)
        assert_operational_document(bill)
        if bill.approval_status == BillApprovalStatus.APPROVED:
            raise ValidationError("An approved bill is in the books and can't be discarded.")
        # Approval comes before any payment or posting, so these are guards, not workflow.
        paid = await self.db.scalar(select(Payment.id).where(Payment.bill_id == bill.id).limit(1))
        posted = await JournalCRUD(self.db).list_posted_for_document(
            JournalDocumentType.BILL, bill.id
        )
        if paid is not None or posted:
            raise ValidationError(
                "This bill has payments or ledger entries and can't be discarded."
            )
        keys = {item.storage_key for item in bill.attachments}
        if bill.pdf_storage_key:
            keys.add(bill.pdf_storage_key)
        async with unit_of_work(self.db):
            await self.events.record(
                BooksDocumentType.BILL,
                bill.id,
                BooksEventAction.UPDATED,
                actor_user_id=user_id,
                note=f"Draft {bill.bill_number} discarded",
            )
            await self.db.delete(bill)
        for key in keys:
            try:
                await asyncio.to_thread(delete_object, key)
            except FileNotFoundError:
                pass

    async def submit(self, bill_id: uuid.UUID) -> BillResponse:
        bill = await self._load(bill_id, operational=True, for_update=True)
        if bill.approval_status != BillApprovalStatus.DRAFT:
            raise ValidationError("Only a draft can be submitted for approval")
        bill.approval_status = BillApprovalStatus.AWAITING_APPROVAL
        await self.crud.commit_refresh(bill)
        return await self.get(bill.id)

    async def approve(self, bill_id: uuid.UUID, user_id: uuid.UUID) -> BillResponse:
        """Approve a draft or submitted bill and post it, as creating an approved bill does."""
        bill = await self._load(bill_id, operational=True, for_update=True)
        if bill.approval_status == BillApprovalStatus.APPROVED:
            raise ValidationError("This bill is already approved")
        locked = await BooksPeriodCRUD(self.db).find_locked_covering(bill.issue_date)
        if locked is not None:
            # Approval posts on the issue date; never into a locked period, never on a moved date.
            raise BooksPeriodLockedError(
                f"The books from {_day(locked.period_from)} to "
                f"{_day(locked.period_to)} are locked, so this bill can't be posted on "
                f"its issue date, {_day(bill.issue_date)}. Edit the bill and change "
                "its issue date to an open period, then approve it."
            )
        async with unit_of_work(self.db):
            bill.approval_status = BillApprovalStatus.APPROVED
            await self._post(bill)
            await self.events.record(
                BooksDocumentType.BILL,
                bill.id,
                BooksEventAction.POSTED,
                actor_user_id=user_id,
                note="Approved for payment",
            )
        return await self.get(bill.id)

    async def set_archived(
        self, bill_id: uuid.UUID, archived: bool, user_id: Optional[uuid.UUID] = None
    ) -> BillResponse:
        """Hide a bill from the active list. Its ledger entries and payments stay."""
        bill = await self._load(bill_id, for_update=True)
        assert_operational_document(bill)
        if bill.voided_at is not None:
            raise ValidationError("A void bill stays archived. Capture a new bill if one is owed.")
        if (bill.archived_at is not None) == archived:
            raise ValidationError(
                "This bill is already archived" if archived else "This bill is not archived"
            )
        owing = bill.amount_foreign - bill.amount_paid_foreign
        if archived and bill.approval_status == BillApprovalStatus.APPROVED and owing > 0:
            # Archiving hides it from Owing and payments, but Accounts payable still holds it.
            raise ValidationError(
                f"This bill still owes {format_money(owing, bill.currency)}. "
                "Void it or pay it first."
            )
        if not archived and bill.approval_status != BillApprovalStatus.APPROVED:
            # An archived draft gave up its supplier reference; it may be on another bill now.
            await self._reject_duplicate_supplier_ref(
                bill.supplier_id, bill.supplier_ref, exclude_id=bill.id
            )
        bill.archived_at = datetime.datetime.now(datetime.timezone.utc) if archived else None
        bill.archived_by_id = user_id if archived else None
        await self.crud.commit_refresh(bill)
        return await self.get(bill.id)

    async def void(self, bill_id: uuid.UUID, user_id: uuid.UUID) -> BillResponse:
        """Reverse an approved bill's posting and archive it; nothing may be paid on it."""
        bill = await self._load(bill_id, operational=True, for_update=True)
        if bill.approval_status != BillApprovalStatus.APPROVED:
            raise ValidationError("This bill was never approved. Discard the draft instead.")
        paid = await self.db.scalar(
            select(Payment.id)
            .where(Payment.bill_id == bill.id, Payment.voided_at.is_(None))
            .limit(1)
        )
        if paid is not None or bill.amount_paid_foreign != 0:
            raise ValidationError(
                "This bill has payments. Void its payments first, then void the bill."
            )
        entries = await JournalCRUD(self.db).list_posted_for_document(
            JournalDocumentType.BILL, bill.id
        )
        # The reversal is dated like the posting, as a journal or payment void is.
        for entry in entries:
            await assert_date_postable(self.db, entry.entry_date)
        journals = JournalService(self.db)
        now = datetime.datetime.now(datetime.timezone.utc)
        async with unit_of_work(self.db):
            for entry in entries:
                await journals.stage_reversal(
                    entry,
                    memo=f"Void of bill {bill.bill_number}",
                    document_type=JournalDocumentType.BILL,
                    document_id=bill.id,
                )
            bill.voided_at = bill.archived_at = now
            bill.voided_by_id = bill.archived_by_id = user_id
            await self.events.record(
                BooksDocumentType.BILL,
                bill.id,
                BooksEventAction.VOIDED,
                actor_user_id=user_id,
            )
        return await self.get(bill.id)

    async def add_attachment(
        self, bill_id: uuid.UUID, file: UploadFile, user_id: uuid.UUID
    ) -> BillResponse:
        bill = await self._load(bill_id, operational=True)
        data = await file.read()
        if not data:
            raise ValidationError("Choose a PDF, JPG, or PNG.")
        if len(data) > MAX_UPLOAD_BYTES:
            raise ValidationError("That file is larger than 8 MB.")
        filename = (file.filename or "attachment").strip()[-255:] or "attachment"
        # The bytes decide: a browser-declared type or extension can lie.
        content_type = magic_content_type(data)
        if content_type is None:
            raise ValidationError("Choose a PDF, JPG, or PNG.")
        attachment_id = uuid.uuid4()
        relative_path = f"bills/{bill.id}/{attachment_id}.{stored_extension(content_type)}"
        try:
            storage_key = await asyncio.to_thread(save_bytes, relative_path, data)
        except FileExistsError as exc:
            raise ConflictError("Bill attachment already exists") from exc
        bill.attachments.append(
            BillAttachment(
                id=attachment_id,
                storage_key=storage_key,
                filename=filename,
                content_type=content_type,
                uploaded_at=datetime.datetime.now(datetime.timezone.utc),
                uploaded_by_id=user_id,
            )
        )
        await self.crud.save()
        return await self.get(bill.id)

    async def serve_attachment(self, bill_id: uuid.UUID, attachment_id: uuid.UUID) -> Response:
        bill = await self._load(bill_id)
        legacy = self._legacy_attachment(bill)
        if legacy is not None and legacy.id == attachment_id:
            return await serve_stored_pdf(
                bill.pdf_storage_key, legacy.filename, "Bill attachment not found"
            )
        attachment = self._attachment(bill, attachment_id)
        return await serve_stored_pdf(
            attachment.storage_key, attachment.filename, "Bill attachment not found"
        )

    async def remove_attachment(self, bill_id: uuid.UUID, attachment_id: uuid.UUID) -> BillResponse:
        bill = await self._load(bill_id, operational=True)
        attachment = self._attachment(bill, attachment_id)
        storage_key = attachment.storage_key
        if bill.pdf_storage_key == storage_key:
            # Keep a rolled-back release from offering a file that is gone.
            bill.pdf_storage_key = None
        bill.attachments.remove(attachment)
        await self.crud.save()
        try:
            await asyncio.to_thread(delete_object, storage_key)
        except FileNotFoundError:
            pass
        return await self.get(bill.id)

    async def _post(self, bill: Bill) -> None:
        """Dr each line's account with the net and 2200 with the VAT; Cr 2100 with the gross.

        Lines are summed per account in the bill's currency, then converted, so an
        Inventory-only bill posts the same two lines as before. A foreign bill's rounding
        cent goes to its largest debit, keeping Accounts payable equal to the bill.
        """
        by_account: dict[str, Decimal] = {}
        for line in bill.lines:
            by_account[line.account_code] = (
                by_account.get(line.account_code, Decimal(0)) + line.amount_foreign
            )
        vat = sum((line.amount_vat for line in bill.lines), Decimal(0))
        if vat:
            by_account[CODE_VAT] = vat
        debits = {
            code: cents(convert_bill_to_zar(amount, bill.currency, bill.fx_to_zar))
            for code, amount in by_account.items()
        }
        owed = cents(bill.amount_zar)
        largest = max(debits, key=lambda code: debits[code])
        debits[largest] += owed - sum(debits.values())
        await self.posting.post(
            JournalDocumentType.BILL,
            bill.id,
            f"Supplier bill {bill.bill_number}",
            [
                *((code, amount, Decimal(0)) for code, amount in debits.items()),
                (CODE_AP, Decimal(0), owed),
            ],
            entry_date=bill.issue_date,
        )

    async def accounts(self) -> list[AccountOption]:
        """Accounts a bill line may use, for the bill form's picker."""
        accounts = await AccountCRUD(self.db).list_all()
        return [
            AccountOption.model_validate(account, from_attributes=True)
            for account in accounts
            if bill_account_refusal(account) is None
        ]

    async def _load(
        self, bill_id: uuid.UUID, *, operational: bool = False, for_update: bool = False
    ) -> Bill:
        bill = await self.crud.get_by_id(bill_id, for_update=for_update)
        if bill is None:
            raise NotFoundError("Bill not found")
        if operational:
            assert_operational_document(bill)
            if bill.archived_at is not None:
                raise ValidationError("Restore this bill before changing it")
        return bill

    @staticmethod
    def _legacy_attachment(bill: Bill) -> Optional[BillAttachmentResponse]:
        """A file the previous release stored only in ``pdf_storage_key``; read-only.

        107 copied existing keys into ``bill_attachments``; this covers uploads made by
        the previous release while this one rolls out.
        """
        key = (bill.pdf_storage_key or "").strip()
        if not key or any(item.storage_key == key for item in bill.attachments):
            return None
        content_type = media_type_for_storage_key(key)
        return BillAttachmentResponse(
            id=uuid.uuid5(bill.id, "legacy-pdf-storage-key"),
            filename=f"{bill.bill_number}.{stored_extension(content_type)}",
            content_type=content_type,
            uploaded_at=bill.created_at,
            uploaded_by_id=None,
            read_only=True,
        )

    @classmethod
    def _attachment_views(cls, bill: Bill) -> list[BillAttachmentResponse]:
        views = [BillAttachmentResponse.model_validate(item) for item in bill.attachments]
        legacy = cls._legacy_attachment(bill)
        return [legacy, *views] if legacy is not None else views

    @staticmethod
    def _attachment(bill: Bill, attachment_id: uuid.UUID) -> BillAttachment:
        for attachment in bill.attachments:
            if attachment.id == attachment_id:
                return attachment
        raise NotFoundError("Bill attachment not found")

    async def _reject_duplicate_supplier_ref(
        self, supplier_id: uuid.UUID, supplier_ref: str, *, exclude_id: Optional[uuid.UUID] = None
    ) -> None:
        ref = supplier_ref.strip()
        if not ref:
            return
        # Same predicate as the uq_bills_supplier_ref_ci index.
        existing = await self.db.scalar(
            select(Bill.id)
            .where(
                Bill.is_archive.is_(False),
                ~bill_frees_supplier_ref(),
                Bill.supplier_id == supplier_id,
                func.lower(Bill.supplier_ref) == ref.lower(),
                Bill.id != exclude_id if exclude_id is not None else true(),
            )
            .limit(1)
        )
        if existing is not None:
            raise ConflictError("This supplier invoice number is already on a bill.")

    async def _line_models(self, lines: list[BillLineCreate]) -> list[BillLine]:
        """Net and VAT per line, each rounded to cents (the bill total is their sum)."""
        codes = {line.account_code for line in lines}
        found = {
            account.code: account
            for account in (
                await self.db.scalars(select(Account).where(Account.code.in_(codes)))
            ).all()
        }
        for code in sorted(codes):
            account = found.get(code)
            if account is None:
                raise ValidationError(f"Account {code} not found")
            refusal = bill_account_refusal(account)
            if refusal:
                raise ValidationError(refusal)
        rate = (
            await current_vat_rate(self.db)
            if any(line.vat == "standard" for line in lines)
            else None
        )
        models = []
        for index, line in enumerate(lines):
            net = (Decimal(line.qty) * line.unit_amount).quantize(CENT, rounding=ROUND_HALF_UP)
            line_rate = rate if line.vat == "standard" else None
            models.append(
                BillLine(
                    description=line.description,
                    qty=line.qty,
                    unit_amount=line.unit_amount,
                    amount_foreign=net,
                    account_code=line.account_code,
                    vat_rate=line_rate,
                    amount_vat=(
                        (net * line_rate).quantize(CENT, rounding=ROUND_HALF_UP)
                        if line_rate is not None
                        else Decimal(0)
                    ),
                    sort_order=index,
                )
            )
        return models

    @staticmethod
    def _total(lines: list[BillLine]) -> Decimal:
        """The gross: what the supplier is owed."""
        total = sum((line.amount_foreign + line.amount_vat for line in lines), Decimal(0))
        if total <= 0:
            raise ValidationError("Bill total must be positive")
        return total

    async def _check_purchase_order(
        self, po_id: uuid.UUID, supplier_id: uuid.UUID, supplier_ref: str
    ) -> None:
        """A bill links to its supplier's PO, or to a PO whose landing invoice it is.

        Freight and clearance invoices come from other suppliers (the shipping line,
        the clearing agent); their link is proved by the landing invoice number.
        """
        po = await self.db.scalar(
            select(PurchaseOrder)
            .options(selectinload(PurchaseOrder.bills))
            .where(PurchaseOrder.id == po_id)
        )
        if po is None:
            raise NotFoundError("Purchase order not found")
        landing_refs = {landing.invoice_number.strip().lower() for landing in po.bills}
        if po.supplier_id != supplier_id and supplier_ref.strip().lower() not in landing_refs:
            raise ValidationError(
                f"{po.po_number} is for another supplier, and this bill's reference is not "
                "one of its landing invoices."
            )

    @staticmethod
    def _resolve_fx(currency: str, fx_to_zar: Optional[Decimal]) -> Decimal:
        if currency == "ZAR":
            return Decimal("1")
        if fx_to_zar is None or fx_to_zar <= 0:
            raise ValidationError("fx_to_zar is required and must be positive for foreign currency")
        return fx_to_zar

    @classmethod
    def _to_list_item(cls, bill: Bill) -> BillListItem:
        return BillListItem(
            is_archive=bill.is_archive,
            fx_rate_known=bill.fx_rate_known,
            id=bill.id,
            bill_number=bill_display_number(bill),
            supplier_id=bill.supplier_id,
            supplier_name=bill.supplier.name,
            supplier_ref=bill.supplier_ref,
            issue_date=bill.issue_date,
            due_date=bill.due_date,
            currency=bill.currency,
            fx_to_zar=bill.fx_to_zar,
            amount_foreign=bill.amount_foreign,
            amount_zar=bill.amount_zar,
            amount_paid_zar=bill.amount_paid_zar,
            amount_paid_foreign=bill.amount_paid_foreign,
            # A void bill's posting is reversed: nothing is owed on it.
            balance_zar=void_or(bill, bill.amount_zar - bill.amount_paid_zar),
            balance_foreign=void_or(bill, bill.amount_foreign - bill.amount_paid_foreign),
            payment_status="unknown" if bill.is_archive else bill.payment_status.value,
            approval_status=bill.approval_status.value,
            status=bill_status(bill, shop_today()),
            is_archived=bill.archived_at is not None,
            archived_at=bill.archived_at,
            voided_at=bill.voided_at,
            notes=bill.notes,
            attachment_count=len(cls._attachment_views(bill)),
            purchase_order_id=bill.purchase_order_id,
            created_at=bill.created_at,
            updated_at=bill.updated_at,
        )

    @classmethod
    def _to_response(cls, bill: Bill) -> BillResponse:
        return BillResponse(
            **cls._to_list_item(bill).model_dump(),
            lines=[BillLineResponse.model_validate(line) for line in bill.lines],
            attachments=cls._attachment_views(bill),
        )
