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
from app.models.payment import Payment, PaymentDirection
from app.models.tax_invoice import TaxInvoice
from app.schemas.page import Page, PageParams
from app.schemas.payment import (
    PaymentCreate,
    PaymentOpenDocument,
    PaymentResponse,
    PaymentSummary,
)
from app.services.books_events import BooksEventService
from app.services.chart_of_accounts import (
    CODE_AP,
    CODE_AR,
    CODE_BANK,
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
from app.services.journals import JournalService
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
    ) -> Page[PaymentResponse]:
        payments, total = await self.crud.list_page(
            limit=params.limit,
            offset=params.offset,
            q=params.q,
            invoice_id=invoice_id,
            bill_id=bill_id,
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
        payment.payment_number = await self.crud.get_next_payment_number()
        await self.crud.add_and_flush(payment)
        await self.posting.post(
            JournalDocumentType.PAYMENT,
            payment.id,
            f"Payment {payment.payment_number} received",
            [
                (bank_account_code, amount, Decimal(0)),
                (CODE_AR, Decimal(0), amount),
            ],
            entry_date=payment.paid_on,
        )
        invoice.amount_paid = cents(invoice.amount_paid + amount)
        await self.events.record(
            BooksDocumentType.PAYMENT,
            payment.id,
            BooksEventAction.CREATED,
            actor_user_id=user_id,
        )
        return payment

    async def _prepare_payment_in(self, data: PaymentCreate) -> tuple[Payment, TaxInvoice]:
        if data.invoice_id is None:
            raise ValidationError("invoice_id is required for payment in")
        if data.bill_id is not None:
            raise ValidationError("bill_id must not be set for payment in")

        currency = SupplierService.normalize_currency(data.currency)
        if currency != "ZAR":
            raise ValidationError("Invoice payments must be in ZAR")

        # Locked until commit so a concurrent payment or void cannot lose this update.
        invoice = await self.invoice_crud.get_by_id(data.invoice_id, for_update=True)
        if invoice is None:
            raise NotFoundError("Invoice not found")
        assert_operational_document(invoice)

        amount = assert_payment_cents(data.amount)
        remaining = await self.assert_invoice_owing(invoice)
        if amount > remaining:
            raise ValidationError(overpayment_message(remaining, "ZAR", invoice.invoice_number))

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
        payment.payment_number = await self.crud.get_next_payment_number()
        await self.crud.add_and_flush(payment)
        await self.posting.post(
            JournalDocumentType.PAYMENT,
            payment.id,
            f"Payment {payment.payment_number} sent",
            journal_lines,
            entry_date=payment.paid_on,
        )
        bill.amount_paid_zar = cents(bill.amount_paid_zar + cleared_zar)
        bill.amount_paid_foreign = cents(bill.amount_paid_foreign + payment.amount)
        await self.events.record(
            BooksDocumentType.PAYMENT,
            payment.id,
            BooksEventAction.CREATED,
            actor_user_id=user_id,
        )
        return payment

    async def _prepare_payment_out(
        self, data: PaymentCreate, *, bank_account_code: str = CODE_BANK
    ) -> tuple[Payment, Bill, Decimal, list[tuple[str, Decimal, Decimal]]]:
        if data.bill_id is None:
            raise ValidationError("bill_id is required for payment out")
        if data.invoice_id is not None:
            raise ValidationError("invoice_id must not be set for payment out")

        bill = await self.bill_crud.get_by_id(data.bill_id, for_update=True)
        if bill is None:
            raise NotFoundError("Bill not found")
        assert_operational_document(bill)
        if bill.approval_status != BillApprovalStatus.APPROVED:
            raise ValidationError("Approve this bill before recording a payment against it.")
        if bill.archived_at is not None:
            raise ValidationError("Restore this bill before recording a payment against it.")

        currency = SupplierService.normalize_currency(data.currency)
        if currency != bill.currency:
            raise ValidationError("Payment currency must match bill currency")

        amount = assert_payment_cents(data.amount)
        remaining_foreign = cents(bill.amount_foreign - bill.amount_paid_foreign)
        if remaining_foreign <= 0:
            raise ValidationError("Bill is already fully paid")
        if amount > remaining_foreign:
            raise ValidationError(
                overpayment_message(remaining_foreign, currency, bill.bill_number)
            )

        fx_to_zar = self._resolve_fx(currency, data.fx_to_zar)
        cleared_zar = booked_portion(
            amount=amount,
            amount_foreign=bill.amount_foreign,
            amount_zar=bill.amount_zar,
            amount_paid_foreign=bill.amount_paid_foreign,
            amount_paid_zar=bill.amount_paid_zar,
        )
        if cleared_zar <= 0:
            raise ValidationError("Payment is too small to reduce this bill.")
        settlement_zar = cents(convert_bill_to_zar(amount, currency, fx_to_zar))
        if settlement_zar <= 0:
            raise ValidationError("Payment is too small to reduce this bill.")
        diff = settlement_zar - cleared_zar
        fx_gain_loss = cleared_zar - settlement_zar

        journal_lines: list[tuple[str, Decimal, Decimal]] = [
            (CODE_AP, cleared_zar, Decimal(0)),
            (bank_account_code, Decimal(0), settlement_zar),
        ]
        if diff > 0:
            journal_lines.append((CODE_FX, diff, Decimal(0)))
        elif diff < 0:
            journal_lines.append((CODE_FX, Decimal(0), abs(diff)))

        payment = Payment(
            payment_number="",
            direction=PaymentDirection.OUT,
            bill_id=bill.id,
            bank_account_code=bank_account_code,
            amount=amount,
            currency=currency,
            fx_to_zar=fx_to_zar,
            amount_zar=settlement_zar,
            fx_gain_loss_zar=fx_gain_loss,
            paid_on=data.paid_on,
            tender=data.tender,
            reference=data.reference,
        )

        return payment, bill, cleared_zar, journal_lines

    async def void(
        self, payment_id: uuid.UUID, reason: str, user_id: Optional[uuid.UUID] = None
    ) -> PaymentResponse:
        """Keep the payment on record, reverse its ledger effect and reopen the balance."""
        payment = await self.crud.get_by_id(payment_id, for_update=True)
        if payment is None:
            raise NotFoundError("Payment not found")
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
        return [PaymentOpenDocument.model_validate(document) for document in documents]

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
        rows = [(f"Payment against {against}", amount)]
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
    def _to_response(payment: Payment) -> PaymentResponse:
        party_name = document_number = None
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
