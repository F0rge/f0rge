from __future__ import annotations

import datetime
import uuid
from decimal import Decimal
from typing import Optional

from fastapi.responses import Response
from sqlalchemy import select
from sqlalchemy.ext.asyncio import AsyncSession

from app.shop_dates import shop_today
from app.crud.account import AccountCRUD
from app.crud.bill import BillCRUD
from app.crud.journal import JournalCRUD
from app.crud.payment import PaymentCRUD
from app.crud.team_settings import TeamSettingsCRUD
from app.crud.user import TeamCRUD
from app.crud.tax_invoice import TaxInvoiceCRUD
from app.models.bill import Bill, BillApprovalStatus
from app.models.credit_note import CreditNote
from app.models.books_event import BooksDocumentType, BooksEventAction
from app.models.journal import JournalDocumentType
from app.models.payment import Payment, PaymentAllocation, PaymentDirection
from app.models.tax_invoice import TaxInvoice
from app.schemas.page import Page, PageParams
from app.schemas.payment import (
    PaymentAllocationResponse,
    PaymentCreate,
    PaymentOnAccountApply,
    PaymentOpenDocument,
    PaymentResponse,
    PaymentSummary,
)
from app.services.books_events import BooksEventService
from app.services.chart_of_accounts import (
    CODE_AP,
    CODE_AR,
    CODE_BANK,
    CODE_DEPOSITS,
    CODE_FX,
    LedgerPostingService,
)
from app.services.packing_sheet import convert_bill_to_zar
from app.services.books_periods import assert_date_postable
from app.services.settings import SettingsService
from app.services.document_pdf import DocumentData, DocumentParty
from app.services.settlement import (
    assert_payment_cents,
    booked_portion,
    cents,
    is_fully_credited,
    overpayment_message,
)
from app.services.suppliers import SupplierService
from app.services.archive_documents import assert_operational_document, bill_display_number
from app.services.journals import JournalService, journals_visible_to
from app.services.party_archive import require_active_customer, require_active_supplier
from app.services.tax_invoice_issue import Deposits, TaxInvoiceIssue
from f0rge_core.exceptions import NotFoundError, ValidationError
from f0rge_db.crud import unit_of_work


TENDER_LABELS = {
    "eft": "EFT",
    "card": "Card",
    "cash": "Cash",
    "deposit": "Deposit",
    "other": "Other",
}


class PaymentService:
    def __init__(self, db: AsyncSession) -> None:
        self.db = db
        self.crud = PaymentCRUD(db)
        self.invoice_crud = TaxInvoiceCRUD(db)
        self.bill_crud = BillCRUD(db)
        self.posting = LedgerPostingService(db)
        self.events = BooksEventService(db)

    async def list(
        self,
        params: PageParams,
        *,
        invoice_id: Optional[uuid.UUID] = None,
        bill_id: Optional[uuid.UUID] = None,
        customer_id: Optional[uuid.UUID] = None,
    ) -> Page[PaymentResponse]:
        payments, total = await self.crud.list_page(
            limit=params.limit,
            offset=params.offset,
            q=params.q,
            invoice_id=invoice_id,
            bill_id=bill_id,
            customer_id=customer_id,
        )
        return Page(
            items=[self._to_response(payment) for payment in payments],
            total=total,
        )

    async def create(
        self, data: PaymentCreate, user_id: Optional[uuid.UUID] = None
    ) -> PaymentResponse:
        async with unit_of_work(self.db):
            bank_account_code = CODE_BANK
            if data.bank_account_id is not None:
                accounts = await AccountCRUD(self.db).lock_posting_accounts_by_id(
                    {data.bank_account_id}
                )
                account = accounts.get(data.bank_account_id)
                if account is None or not account.is_bank or account.is_archived:
                    raise ValidationError("Choose an active bank or cash account.")
                bank_account_code = account.code
            payment = await self.stage_payment(data, user_id, bank_account_code=bank_account_code)

        # Preserve the database's decimal scale in the payment response.
        await self.crud.refresh(payment)
        reloaded = await self.crud.get_by_id(payment.id)
        assert reloaded is not None
        return self._to_response(reloaded)

    async def validate_payment(self, data: PaymentCreate) -> None:
        """Check a payment before staging any part of a reconciliation batch."""
        if data.direction == "in":
            await self._prepare_payment_in(data)
        else:
            await self._prepare_payment_out(data)
        await assert_date_postable(self.db, data.paid_on)

    async def stage_payment(
        self,
        data: PaymentCreate,
        user_id: Optional[uuid.UUID],
        *,
        bank_account_code: str = CODE_BANK,
    ) -> Payment:
        """Stage a payment and its accounting records in the caller's transaction."""
        if data.allocations is not None or data.party_id is not None:
            return await self._stage_allocated_payment(data, bank_account_code, user_id)
        if data.direction == "in":
            return await self.stage_payment_in(data, user_id, bank_account_code=bank_account_code)
        return await self._stage_payment_out(data, user_id, bank_account_code=bank_account_code)

    async def stage_payment_in(
        self,
        data: PaymentCreate,
        user_id: Optional[uuid.UUID] = None,
        *,
        bank_account_code: str = CODE_BANK,
    ) -> Payment:
        """Validate and flush a payment in without committing, so a caller can make it
        part of a larger transaction (an invoice issued already paid)."""
        payment, invoice = await self._prepare_payment_in(data)
        payment.bank_account_code = bank_account_code
        amount = payment.amount
        await self._post_receipt(
            payment,
            [(bank_account_code, amount, Decimal(0)), (CODE_AR, Decimal(0), amount)],
            user_id,
        )
        invoice.amount_paid = cents(invoice.amount_paid + amount)
        return payment

    async def _prepare_payment_in(self, data: PaymentCreate) -> tuple[Payment, TaxInvoice]:
        if data.invoice_id is None:
            raise ValidationError("invoice_id is required for payment in")
        if data.bill_id is not None:
            raise ValidationError("bill_id must not be set for payment in")

        currency = SupplierService.normalize_currency(data.currency)
        if currency != "ZAR":
            raise ValidationError("Invoice payments must be in ZAR")

        amount = assert_payment_cents(data.amount)
        invoice = await self._invoice_for_allocation(data.invoice_id, amount)

        payment = Payment(
            payment_number="",
            direction=PaymentDirection.IN,
            invoice_id=invoice.id,
            amount=amount,
            currency=currency,
            fx_to_zar=Decimal("1"),
            amount_zar=amount,
            fx_gain_loss_zar=Decimal(0),
            paid_on=data.paid_on,
            tender=data.tender,
            reference=data.reference,
        )

        return payment, invoice

    async def _invoice_for_allocation(self, invoice_id: uuid.UUID, amount: Decimal) -> TaxInvoice:
        invoice = await self.invoice_crud.get_by_id(invoice_id, for_update=True)
        if invoice is None:
            raise NotFoundError("Invoice not found")
        assert_operational_document(invoice)
        remaining = await self.assert_invoice_owing(invoice)
        if amount > remaining:
            raise ValidationError(overpayment_message(remaining, "ZAR", invoice.invoice_number))
        return invoice

    async def assert_invoice_owing(self, invoice: TaxInvoice) -> Decimal:
        """The balance still to collect; refused once payments and credit notes cover it."""
        remaining = cents(invoice.balance)
        if remaining > 0:
            return remaining
        if is_fully_credited(invoice.amount_credited, invoice.total_inc_vat):
            credit_note = await self.db.scalar(
                select(CreditNote.credit_note_number).where(CreditNote.invoice_id == invoice.id)
            )
            raise ValidationError(
                f"{invoice.invoice_number} has nothing left to pay: it was credited by {credit_note}."
            )
        raise ValidationError("Invoice is already fully paid")

    async def _stage_payment_out(
        self,
        data: PaymentCreate,
        user_id: Optional[uuid.UUID],
        *,
        bank_account_code: str,
    ) -> Payment:
        payment, bill, cleared_zar, journal_lines = await self._prepare_payment_out(
            data, bank_account_code=bank_account_code
        )
        await self._post_receipt(payment, journal_lines, user_id)
        self._settle_bill(bill, payment.amount, cleared_zar)
        return payment

    async def _prepare_payment_out(
        self, data: PaymentCreate, *, bank_account_code: str = CODE_BANK
    ) -> tuple[Payment, Bill, Decimal, list[tuple[str, Decimal, Decimal]]]:
        if data.bill_id is None:
            raise ValidationError("bill_id is required for payment out")
        if data.invoice_id is not None:
            raise ValidationError("invoice_id must not be set for payment out")

        currency = SupplierService.normalize_currency(data.currency)
        amount = assert_payment_cents(data.amount)
        bill, cleared_zar = await self._bill_for_allocation(data.bill_id, amount, currency)
        fx_to_zar = self._resolve_fx(currency, data.fx_to_zar)
        settlement_zar = cents(convert_bill_to_zar(amount, currency, fx_to_zar))
        if settlement_zar <= 0:
            raise ValidationError("Payment is too small to reduce this bill.")
        journal_lines = self._outgoing_lines(bank_account_code, settlement_zar, [cleared_zar])

        payment = Payment(
            payment_number="",
            direction=PaymentDirection.OUT,
            bill_id=bill.id,
            bank_account_code=bank_account_code,
            amount=amount,
            currency=currency,
            fx_to_zar=fx_to_zar,
            amount_zar=settlement_zar,
            fx_gain_loss_zar=cleared_zar - settlement_zar,
            paid_on=data.paid_on,
            tender=data.tender,
            reference=data.reference,
        )

        return payment, bill, cleared_zar, journal_lines

    async def _bill_for_allocation(
        self, bill_id: uuid.UUID, amount: Decimal, currency: str
    ) -> tuple[Bill, Decimal]:
        bill = await self.bill_crud.get_by_id(bill_id, for_update=True)
        if bill is None:
            raise NotFoundError("Bill not found")
        assert_operational_document(bill)
        if bill.approval_status != BillApprovalStatus.APPROVED:
            raise ValidationError("Approve this bill before recording a payment against it.")
        if bill.archived_at is not None:
            raise ValidationError("Restore this bill before recording a payment against it.")

        if currency != bill.currency:
            raise ValidationError("Payment currency must match bill currency")

        remaining_foreign = cents(bill.amount_foreign - bill.amount_paid_foreign)
        if remaining_foreign <= 0:
            raise ValidationError("Bill is already fully paid")
        if amount > remaining_foreign:
            raise ValidationError(
                overpayment_message(remaining_foreign, currency, bill.bill_number)
            )

        cleared_zar = booked_portion(
            amount=amount,
            amount_foreign=bill.amount_foreign,
            amount_zar=bill.amount_zar,
            amount_paid_foreign=bill.amount_paid_foreign,
            amount_paid_zar=bill.amount_paid_zar,
        )
        if cleared_zar <= 0:
            raise ValidationError("Payment is too small to reduce this bill.")
        return bill, cleared_zar

    @staticmethod
    def _settle_bill(bill: Bill, amount: Decimal, cleared_zar: Decimal) -> None:
        bill.amount_paid_zar = cents(bill.amount_paid_zar + cleared_zar)
        bill.amount_paid_foreign = cents(bill.amount_paid_foreign + amount)

    @staticmethod
    def _outgoing_lines(
        bank_account_code: str, settlement_zar: Decimal, booked: list[Decimal]
    ) -> list[tuple[str, Decimal, Decimal]]:
        lines = [(CODE_AP, cleared_zar, Decimal(0)) for cleared_zar in booked]
        lines.append((bank_account_code, Decimal(0), settlement_zar))
        diff = settlement_zar - sum(booked)
        if diff > 0:
            lines.append((CODE_FX, diff, Decimal(0)))
        elif diff < 0:
            lines.append((CODE_FX, Decimal(0), -diff))
        return lines

    async def _post_receipt(
        self,
        payment: Payment,
        lines: list[tuple[str, Decimal, Decimal]],
        user_id: Optional[uuid.UUID],
    ) -> None:
        payment.payment_number = await self.crud.get_next_payment_number()
        await self.crud.add_and_flush(payment)
        movement = "received" if payment.direction == PaymentDirection.IN else "sent"
        await self.posting.post(
            JournalDocumentType.PAYMENT,
            payment.id,
            f"Payment {payment.payment_number} {movement}",
            lines,
            entry_date=payment.paid_on,
        )
        await self.events.record(
            BooksDocumentType.PAYMENT,
            payment.id,
            BooksEventAction.CREATED,
            actor_user_id=user_id,
        )

    async def _stage_allocated_payment(
        self, data: PaymentCreate, bank_account_code: str, user_id: Optional[uuid.UUID]
    ) -> Payment:
        if data.party_id is None or data.invoice_id is not None or data.bill_id is not None:
            raise ValidationError("Choose a party and use allocations to select documents.")
        amount = assert_payment_cents(data.amount)
        rows = data.allocations or []
        allocations = {row.document_id: assert_payment_cents(row.amount) for row in rows}
        if len(allocations) != len(rows):
            raise ValidationError("Allocate each document only once.")
        total_allocated = sum(allocations.values(), Decimal(0))
        if total_allocated > amount:
            raise ValidationError("Allocations exceed the payment amount.")
        currency = SupplierService.normalize_currency(data.currency)
        received = data.direction == "in"
        if received:
            if currency != "ZAR":
                raise ValidationError("Invoice payments must be in ZAR")
            await require_active_customer(self.db, data.party_id)
        else:
            if total_allocated != amount:
                raise ValidationError("Allocate the full amount to bills.")
            await require_active_supplier(self.db, data.party_id)
        fx = self._resolve_fx(currency, data.fx_to_zar)
        amount_zar = cents(convert_bill_to_zar(amount, currency, fx))
        if amount_zar <= 0:
            raise ValidationError("Payment is too small to reduce this bill.")
        payment = Payment(
            payment_number="",
            direction=PaymentDirection.IN if received else PaymentDirection.OUT,
            customer_id=data.party_id if received else None,
            supplier_id=data.party_id if not received else None,
            amount=amount,
            currency=currency,
            amount_zar=amount_zar,
            fx_to_zar=fx,
            fx_gain_loss_zar=Decimal(0),
            paid_on=data.paid_on,
            tender=data.tender,
            reference=data.reference,
            bank_account_code=bank_account_code,
        )

        # Reconciliation batches lock their targets in this order too.
        running_amount = running_zar = Decimal(0)
        for document_id, portion in sorted(allocations.items()):
            if received:
                invoice = await self._invoice_for_allocation(document_id, portion)
                if invoice.customer_id != data.party_id:
                    raise ValidationError("Choose invoices for the selected customer.")
                invoice.amount_paid = cents(invoice.amount_paid + portion)
                payment.allocations.append(
                    PaymentAllocation(
                        invoice_id=invoice.id,
                        amount=portion,
                        amount_zar=portion,
                        cleared_zar=portion,
                    )
                )
            else:
                bill, booked = await self._bill_for_allocation(document_id, portion, currency)
                if bill.supplier_id != data.party_id:
                    raise ValidationError("Choose bills for the selected supplier.")
                self._settle_bill(bill, portion, booked)
                # Round the bank movement once. The per-bill portions must add to it.
                running_amount += portion
                converted = cents(convert_bill_to_zar(running_amount, currency, fx))
                cash_portion = converted - running_zar
                running_zar = converted
                payment.allocations.append(
                    PaymentAllocation(
                        bill_id=bill.id,
                        amount=portion,
                        amount_zar=cash_portion,
                        cleared_zar=booked,
                    )
                )

        if received:
            lines = [
                (bank_account_code, amount, Decimal(0)),
                *((CODE_AR, Decimal(0), portion) for portion in allocations.values()),
            ]
            if total_allocated < amount:
                lines.append((CODE_DEPOSITS, Decimal(0), amount - total_allocated))
        else:
            booked_amounts = [row.cleared_zar for row in payment.allocations]
            payment.fx_gain_loss_zar = sum(booked_amounts, Decimal(0)) - amount_zar
            lines = self._outgoing_lines(bank_account_code, amount_zar, booked_amounts)
        await self._post_receipt(payment, lines, user_id)
        return payment

    async def apply_on_account(
        self, payment_id: uuid.UUID, data: PaymentOnAccountApply, user_id: uuid.UUID
    ) -> PaymentResponse:
        async with unit_of_work(self.db):
            payment = await self._get_payment(payment_id, for_update=True)
            amount = assert_payment_cents(data.amount)
            if amount > payment.amount_on_account:
                raise ValidationError("This payment does not have that much money on account.")
            if data.applied_on < payment.paid_on:
                raise ValidationError("The application date cannot be before the payment date.")
            invoice = await self._invoice_for_allocation(data.invoice_id, amount)
            if invoice.customer_id != payment.customer_id:
                raise ValidationError("Choose an invoice for the selected customer.")
            if data.applied_on < invoice.issue_date:
                raise ValidationError("The application date cannot be before the invoice date.")
            allocation = PaymentAllocation(
                payment_id=payment.id,
                invoice_id=invoice.id,
                amount=amount,
                amount_zar=amount,
                cleared_zar=amount,
                applied_on=data.applied_on,
            )
            await self.crud.add_and_flush(allocation)
            await TaxInvoiceIssue(self.db).apply_deposits(
                Deposits(
                    allocation.id,
                    f"{payment.payment_number} applied to {invoice.invoice_number}",
                    amount,
                ),
                data.applied_on,
            )
            invoice.amount_paid = cents(invoice.amount_paid + amount)
            await self.events.record(
                BooksDocumentType.PAYMENT,
                payment.id,
                BooksEventAction.UPDATED,
                actor_user_id=user_id,
                note=f"Applied R {amount:.2f} to {invoice.invoice_number}",
            )
        return self._to_response(await self._get_payment(payment_id))

    async def reverse_application(
        self, payment_id: uuid.UUID, allocation_id: uuid.UUID, user_id: uuid.UUID
    ) -> PaymentResponse:
        async with unit_of_work(self.db):
            payment = await self._get_payment(payment_id, for_update=True)
            allocation = next((row for row in payment.allocations if row.id == allocation_id), None)
            if (
                allocation is None
                or allocation.applied_on is None
                or allocation.reversed_at is not None
            ):
                raise ValidationError("There is no active application to undo.")
            assert allocation.invoice_id is not None
            invoice = await self.invoice_crud.get_by_id(allocation.invoice_id, for_update=True)
            assert invoice is not None
            entries = await JournalCRUD(self.db).list_posted_for_document(
                JournalDocumentType.PAYMENT,
                allocation.id,
                where=await journals_visible_to(self.db, user_id),
            )
            if not entries:
                raise NotFoundError("Application journal not found")
            for entry in entries:
                await assert_date_postable(self.db, entry.entry_date)
                await JournalService(self.db).stage_reversal(
                    entry,
                    memo=f"Undo {payment.payment_number} application to {invoice.invoice_number}",
                    document_type=JournalDocumentType.PAYMENT,
                    document_id=allocation.id,
                )
            invoice.amount_paid = cents(invoice.amount_paid - allocation.amount)
            allocation.reversed_at = datetime.datetime.now(datetime.timezone.utc)
            await self.events.record(
                BooksDocumentType.PAYMENT,
                payment.id,
                BooksEventAction.UPDATED,
                actor_user_id=user_id,
                note=f"Undid application to {invoice.invoice_number}",
            )
        return self._to_response(await self._get_payment(payment_id))

    async def _get_payment(self, payment_id: uuid.UUID, *, for_update: bool = False) -> Payment:
        payment = await self.crud.get_by_id(payment_id, for_update=for_update)
        if payment is None:
            raise NotFoundError("Payment not found")
        return payment

    async def void(
        self, payment_id: uuid.UUID, reason: str, user_id: Optional[uuid.UUID] = None
    ) -> PaymentResponse:
        """Keep the payment on record, reverse its ledger effect and reopen the balance."""
        payment = await self._get_payment(payment_id, for_update=True)
        if payment.voided_at is not None:
            raise ValidationError("This payment is already voided")
        if payment.is_reconciled:
            raise ValidationError("A reconciled payment cannot be voided")
        async with unit_of_work(self.db):
            await self.stage_void(payment, reason, user_id)

        reloaded = await self.crud.get_by_id(payment.id)
        assert reloaded is not None
        return self._to_response(reloaded)

    async def stage_void(self, payment: Payment, reason: str, user_id: Optional[uuid.UUID]) -> None:
        """Void a payment the caller has locked, in the caller's transaction."""
        if any(
            row.applied_on is not None and row.reversed_at is None for row in payment.allocations
        ):
            raise ValidationError(
                "Undo the money on account applications before voiding this payment."
            )
        allocations = sorted(
            (row for row in payment.allocations if row.reversed_at is None),
            key=lambda row: row.invoice_id or row.bill_id,
        )
        for row in allocations:
            if row.invoice_id is not None:
                await self.invoice_crud.get_by_id(row.invoice_id, for_update=True)
            elif row.bill_id is not None:
                await self.bill_crud.get_by_id(row.bill_id, for_update=True)
        # Lock and refresh the document's paid totals before recalculating them.
        if payment.invoice_id is not None:
            await self.invoice_crud.get_by_id(payment.invoice_id, for_update=True)
        elif payment.bill_id is not None:
            await self.bill_crud.get_by_id(payment.bill_id, for_update=True)
        assert_operational_document(payment.invoice or payment.bill)
        entries = await JournalCRUD(self.db).list_posted_for_document(
            JournalDocumentType.PAYMENT, payment.id
        )
        for entry in entries:
            await assert_date_postable(self.db, entry.entry_date)

        journals = JournalService(self.db)
        for entry in entries:
            await journals.stage_reversal(
                entry,
                memo=f"Void of payment {payment.payment_number}",
                document_type=JournalDocumentType.PAYMENT,
                document_id=payment.id,
            )
        if payment.invoice is not None:
            payment.invoice.amount_paid = cents(payment.invoice.amount_paid - payment.amount)
        elif payment.bill is not None:
            # Recording cleared (settlement ZAR + FX gain/loss) off the bill; undo that.
            cleared_zar = payment.amount_zar + payment.fx_gain_loss_zar
            payment.bill.amount_paid_zar = cents(payment.bill.amount_paid_zar - cleared_zar)
            payment.bill.amount_paid_foreign = cents(
                payment.bill.amount_paid_foreign - payment.amount
            )
        for row in allocations:
            if row.invoice is not None:
                row.invoice.amount_paid = cents(row.invoice.amount_paid - row.amount)
            elif row.bill is not None:
                self._settle_bill(row.bill, -row.amount, -row.cleared_zar)
        payment.voided_at = datetime.datetime.now(datetime.timezone.utc)
        payment.voided_by_id = user_id
        payment.void_reason = reason
        await self.events.record(
            BooksDocumentType.PAYMENT,
            payment.id,
            BooksEventAction.VOIDED,
            actor_user_id=user_id,
            note=reason,
        )

    async def list_by_ids(self, payment_ids: list[uuid.UUID]) -> list[PaymentResponse]:
        return [self._to_response(payment) for payment in await self.crud.list_by_ids(payment_ids)]

    async def open_documents(self, direction: str) -> list[PaymentOpenDocument]:
        # Imported lazily: bank imports record their payments through this service.
        from app.services.bank_imports import BankImportService

        kind = "invoice" if direction == "in" else "bill"
        documents = [
            document
            for document in await BankImportService(self.db).open_documents()
            if document.kind == kind
        ]
        documents.sort(key=lambda document: (document.issue_date, document.number))
        model, key = (
            (TaxInvoice, TaxInvoice.customer_id) if direction == "in" else (Bill, Bill.supplier_id)
        )
        parties = dict(
            (
                await self.db.execute(
                    select(model.id, key).where(model.id.in_(doc.document_id for doc in documents))
                )
            )
            .tuples()
            .all()
        )
        return [
            PaymentOpenDocument.model_validate(doc).model_copy(
                update={"party_id": parties[doc.document_id]}
            )
            for doc in documents
            if doc.document_id in parties
        ]

    async def summary(self) -> PaymentSummary:
        start = shop_today().replace(day=1)
        end = (start + datetime.timedelta(days=32)).replace(day=1)
        month, unreconciled_count, unreconciled_net = await self.crud.summary(start, end)
        received = month.get(PaymentDirection.IN, (0, Decimal(0)))
        paid = month.get(PaymentDirection.OUT, (0, Decimal(0)))
        return PaymentSummary(
            received_this_month_count=received[0],
            received_this_month_zar=cents(received[1]),
            paid_this_month_count=paid[0],
            paid_this_month_zar=cents(paid[1]),
            unreconciled_count=unreconciled_count,
            unreconciled_net_zar=cents(unreconciled_net),
        )

    async def document_data(self, payment_id: uuid.UUID) -> DocumentData:
        payment = await self.crud.get_by_id(payment_id)
        if payment is None:
            raise NotFoundError("Payment not found")
        received = payment.direction == PaymentDirection.IN
        amount = f"{payment.amount:.2f} {payment.currency}"
        details: list[tuple[str, str]] = []
        if payment.tender:
            details.append(("Method", TENDER_LABELS.get(payment.tender, payment.tender)))
        if payment.reference:
            details.append(("Reference", payment.reference))
        party = DocumentParty(label="Received from" if received else "Paid to", name="-")
        if payment.customer is not None:
            party = DocumentParty(
                party.label, payment.customer.name, payment.customer.billing_address
            )
        elif payment.supplier is not None:
            party = DocumentParty(party.label, payment.supplier.name)
        against = "payment"
        payments: list[tuple[str, str]] = []
        if payment.invoice is not None:
            invoice = payment.invoice
            against = f"invoice {invoice.invoice_number}"
            customer = invoice.customer
            party = DocumentParty(party.label, customer.name, customer.billing_address)
            payments = [
                ("Invoice total", f"{invoice.total_inc_vat:.2f}"),
                ("Paid to date", f"{invoice.amount_paid:.2f}"),
                *(
                    [("Credited", f"{invoice.amount_credited:.2f}")]
                    if invoice.amount_credited
                    else []
                ),
                ("Balance owing", f"{invoice.balance:.2f}"),
            ]
        elif payment.bill is not None:
            bill = payment.bill
            against = f"bill {bill_display_number(bill)}"
            party = DocumentParty(party.label, bill.supplier.name)
            payments = [
                ("Bill total", f"{bill.amount_foreign:.2f} {bill.currency}"),
                ("Paid to date", f"{bill.amount_paid_foreign:.2f} {bill.currency}"),
                (
                    "Balance owing",
                    f"{bill.amount_foreign - bill.amount_paid_foreign:.2f} {bill.currency}",
                ),
            ]
        if against != "payment":
            details.append(("Against", against[0].upper() + against[1:]))
        rows = [(f"Payment against {against}" if against != "payment" else "Payment", amount)]
        if payment.allocations:
            payments = [
                (row.document_number, f"{row.amount:.2f} {payment.currency}")
                for row in self._allocation_responses(payment)
                if row.reversed_at is None
            ]
        if payment.amount_on_account:
            payments.append(("Stays on account", f"{payment.amount_on_account:.2f} ZAR"))
        if payment.currency != "ZAR":
            rows.append(("ZAR equivalent", f"{payment.amount_zar:.2f} ZAR"))
        return DocumentData(
            kind="receipt",
            number=payment.payment_number,
            issue_date=payment.paid_on.isoformat(),
            details=details,
            party=party,
            amount_rows=rows,
            total=amount,
            total_label="Amount received" if received else "Amount paid",
            payments=payments,
            status="void" if payment.voided_at else "paid",
        )

    async def serve_pdf(self, payment_id: uuid.UUID) -> Response:
        data = await self.document_data(payment_id)
        pdf_bytes = await SettingsService(self.db).render_document(data)
        return Response(content=pdf_bytes, media_type="application/pdf")

    async def _team_settings(self):
        team = await TeamCRUD(self.db).get_first()
        if team is None:
            raise NotFoundError("Team not found")
        return await TeamSettingsCRUD(self.db).get_or_create_for_team(team.id)

    @staticmethod
    def _resolve_fx(currency: str, fx_to_zar: Optional[Decimal]) -> Decimal:
        if currency == "ZAR":
            return Decimal("1")
        if fx_to_zar is None or fx_to_zar <= 0:
            raise ValidationError("fx_to_zar is required and must be positive for foreign currency")
        return fx_to_zar

    @staticmethod
    def _allocation_responses(payment: Payment) -> list[PaymentAllocationResponse]:
        return [
            PaymentAllocationResponse(
                id=row.id,
                invoice_id=row.invoice_id,
                bill_id=row.bill_id,
                document_number=(
                    row.invoice.invoice_number
                    if row.invoice is not None
                    else bill_display_number(row.bill)
                ),
                amount=row.amount,
                amount_zar=row.amount_zar,
                fx_gain_loss_zar=row.cleared_zar - row.amount_zar,
                applied_on=row.applied_on,
                reversed_at=row.reversed_at,
            )
            for row in payment.allocations
        ]

    @staticmethod
    def _to_response(payment: Payment) -> PaymentResponse:
        party = payment.customer or payment.supplier
        party_name = party.name if party is not None else None
        document_number = None
        if payment.invoice is not None:
            party_name = payment.invoice.customer.name
            document_number = payment.invoice.invoice_number
        elif payment.bill is not None:
            party_name = payment.bill.supplier.name
            document_number = bill_display_number(payment.bill)
        return PaymentResponse(
            id=payment.id,
            payment_number=payment.payment_number,
            direction=payment.direction.value,
            invoice_id=payment.invoice_id,
            bill_id=payment.bill_id,
            amount=payment.amount,
            currency=payment.currency,
            fx_to_zar=payment.fx_to_zar,
            amount_zar=payment.amount_zar,
            fx_gain_loss_zar=payment.fx_gain_loss_zar,
            paid_on=payment.paid_on,
            tender=payment.tender,
            reference=payment.reference,
            bank_account_code=payment.bank_account_code,
            party_id=party.id if party is not None else None,
            allocations=PaymentService._allocation_responses(payment),
            amount_on_account=payment.amount_on_account,
            party_name=party_name,
            document_number=document_number,
            is_reconciled=payment.is_reconciled,
            reconciled_at=payment.reconciled_at,
            is_voided=payment.voided_at is not None,
            voided_at=payment.voided_at,
            void_reason=payment.void_reason,
            created_at=payment.created_at,
            updated_at=payment.updated_at,
        )
