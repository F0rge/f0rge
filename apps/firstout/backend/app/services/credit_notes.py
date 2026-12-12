from __future__ import annotations

import uuid
from decimal import Decimal
from typing import Optional

from fastapi.responses import Response
from sqlalchemy.ext.asyncio import AsyncSession

from app.shop_dates import shop_today
from app.crud.credit_note import CreditNoteCRUD
from app.crud.sku import SkuCRUD
from app.crud.tax_invoice import TaxInvoiceCRUD
from app.crud.team_settings import TeamSettingsCRUD
from app.crud.user import TeamCRUD
from app.models.credit_note import CreditNote
from app.models.journal import JournalDocumentType
from app.models.sku import Sku
from app.models.tax_invoice import TaxInvoice
from app.schemas.credit_note import CreditNoteCreate, CreditNoteResponse
from app.schemas.page import Page, PageParams
from app.services.category_posting import CategoryPostingService
from app.services.chart_of_accounts import (
    CODE_AR,
    CODE_VAT,
    LedgerPostingService,
)
from app.services.document_pdf import DocumentData, DocumentLine, DocumentParty
from app.services.sales_staff import SalesStaffService
from app.services.pricing import (
    customer_price_warning,
    format_pdf_discount,
    format_pdf_unit,
    pdf_unit_basis_note,
    pdf_unit_header,
)
from app.services.settings import SettingsService
from app.services.settlement import cents
from f0rge_core.exceptions import ConflictError, NotFoundError
from f0rge_db.crud import unit_of_work


class CreditNoteService:
    def __init__(self, db: AsyncSession) -> None:
        self.db = db
        self.crud = CreditNoteCRUD(db)
        self.invoice_crud = TaxInvoiceCRUD(db)
        self.sku_crud = SkuCRUD(db)
        self.posting = LedgerPostingService(db)
        self.category_posting = CategoryPostingService(db)

    async def list(
        self, params: PageParams, *, invoice_ids: Optional[list[uuid.UUID]] = None
    ) -> Page[CreditNoteResponse]:
        credit_notes, total = await self.crud.list_page(
            limit=params.limit,
            offset=params.offset,
            q=params.q,
            invoice_ids=invoice_ids,
        )
        return Page(
            items=[self._to_response(cn) for cn in credit_notes],
            total=total,
        )

    async def list_by_ids(self, credit_note_ids: list[uuid.UUID]) -> list[CreditNoteResponse]:
        return [self._to_response(row) for row in await self.crud.list_by_ids(credit_note_ids)]

    async def get(self, credit_note_id: uuid.UUID) -> CreditNoteResponse:
        credit_note = await self.crud.get_by_id(credit_note_id)
        if credit_note is None:
            raise NotFoundError("Credit note not found")
        return self._to_response(credit_note)

    async def create(self, data: CreditNoteCreate) -> CreditNoteResponse:
        invoice = await self.invoice_crud.get_by_id(data.invoice_id, for_update=True)
        if invoice is None:
            raise NotFoundError("Invoice not found")
        from app.services.archive_documents import assert_operational_document

        assert_operational_document(invoice)

        existing = await self.crud.get_by_invoice_id(data.invoice_id)
        if existing is not None:
            raise ConflictError("This invoice has already been credited")

        async with unit_of_work(self.db):
            credit_note = await self._create_and_post(
                invoice=invoice,
                reason=data.reason,
                subtotal_ex_vat=invoice.subtotal_ex_vat,
                vat_amount=invoice.vat_amount,
                total_inc_vat=invoice.total_inc_vat,
                sales_splits=[(line.sku_id, line.ex_vat) for line in invoice.lines],
            )
            await self.crud.commit_refresh(credit_note)

        reloaded = await self.crud.get_by_id(credit_note.id)
        assert reloaded is not None
        return self._to_response(reloaded)

    async def document_data(self, credit_note_id: uuid.UUID) -> DocumentData:
        credit_note = await self.crud.get_by_id(credit_note_id)
        if credit_note is None:
            raise NotFoundError("Credit note not found")
        invoice = credit_note.invoice
        customer = invoice.customer
        lines = []
        for line in invoice.lines:
            description = line.description
            printed_warning = customer_price_warning(line.price_warning)
            if printed_warning:
                description = f"{description} — {printed_warning}"
            sku = await self.sku_crud.get_by_id(line.sku_id) if line.sku_id else None
            lines.append(
                DocumentLine(
                    description=description,
                    qty=str(line.qty),
                    unit=format_pdf_unit(
                        line.unit_ex_vat, invoice.prices_include_vat, credit_note.vat_rate
                    ),
                    ex_vat=f"{line.ex_vat:.2f}",
                    vat=f"{line.vat_amount:.2f}",
                    inc_vat=f"{line.inc_vat:.2f}",
                    discount=format_pdf_discount(line.discount_percent),
                    sku_ref=sku.our_ref if sku is not None else None,
                )
            )
        details = [("Against invoice", invoice.invoice_number)]
        if credit_note.reason:
            details.append(("Reason", credit_note.reason))
        return DocumentData(
            kind="credit_note",
            number=credit_note.credit_note_number,
            issue_date=credit_note.issue_date.isoformat(),
            details=details,
            served_by=await SalesStaffService(self.db).served_by(invoice.sales_staff_id),
            party=DocumentParty(
                label="Buyer",
                name=customer.name if customer else "",
                address=customer.billing_address if customer else None,
                vat_number=customer.vat_number if customer else None,
            ),
            lines=lines,
            subtotal_ex_vat=f"{credit_note.subtotal_ex_vat:.2f}",
            vat_amount=f"{credit_note.vat_amount:.2f}",
            vat_rate=credit_note.vat_rate,
            total=f"{credit_note.total_inc_vat:.2f}",
            unit_basis_note=pdf_unit_basis_note(invoice.prices_include_vat),
            unit_header=pdf_unit_header(invoice.prices_include_vat),
        )

    async def serve_pdf(self, credit_note_id: uuid.UUID) -> Response:
        data = await self.document_data(credit_note_id)
        pdf_bytes = await SettingsService(self.db).render_document(data)
        return Response(content=pdf_bytes, media_type="application/pdf")

    async def _team_settings(self):
        team = await TeamCRUD(self.db).get_first()
        if team is None:
            raise NotFoundError("Team not found")
        return await TeamSettingsCRUD(self.db).get_or_create_for_team(team.id)

    async def create_for_return(
        self,
        invoice: TaxInvoice,
        reason: Optional[str],
        subtotal_ex_vat: Decimal,
        vat_amount: Decimal,
        total_inc_vat: Decimal,
        sales_splits: list[tuple[Optional[uuid.UUID], Decimal]],
    ) -> CreditNote:
        """Create and post a credit note inside the caller's unit_of_work."""
        return await self._create_and_post(
            invoice=invoice,
            reason=reason,
            subtotal_ex_vat=subtotal_ex_vat,
            vat_amount=vat_amount,
            total_inc_vat=total_inc_vat,
            sales_splits=sales_splits,
        )

    async def _create_and_post(
        self,
        invoice: TaxInvoice,
        reason: Optional[str],
        subtotal_ex_vat: Decimal,
        vat_amount: Decimal,
        total_inc_vat: Decimal,
        sales_splits: list[tuple[Optional[uuid.UUID], Decimal]],
    ) -> CreditNote:
        credit_note_number = await self.crud.get_next_credit_note_number()
        credit_note = CreditNote(
            credit_note_number=credit_note_number,
            invoice_id=invoice.id,
            reason=reason,
            issue_date=shop_today(),
            subtotal_ex_vat=subtotal_ex_vat,
            vat_amount=vat_amount,
            total_inc_vat=total_inc_vat,
            # A credit note reverses VAT at the invoice's rate, never today's (ADR 0003).
            vat_rate=invoice.vat_rate,
        )
        # The only writer of amount_credited: every credit note is created here, with the
        # invoice row locked by the caller, so its balance always matches account 1200.
        invoice.amount_credited = cents(invoice.amount_credited + total_inc_vat)
        await self.crud.add_and_flush(credit_note)
        sales_parts: list[tuple[str, Decimal, Decimal]] = []
        for sku_id, amount in sales_splits:
            sku = await self._sku_for_id(sku_id)
            sales_code = await self.category_posting.sales_code_for_sku(sku)
            sales_parts.append((sales_code, amount, Decimal(0)))
        await self.posting.post(
            JournalDocumentType.CREDIT_NOTE,
            credit_note.id,
            f"Credit note {credit_note_number}",
            self.category_posting.collapse(
                [
                    *sales_parts,
                    (CODE_VAT, vat_amount, Decimal(0)),
                    (CODE_AR, Decimal(0), total_inc_vat),
                ]
            ),
            entry_date=credit_note.issue_date,
        )
        return credit_note

    async def _sku_for_id(self, sku_id: Optional[uuid.UUID]) -> Optional[Sku]:
        if sku_id is None:
            return None
        return await self.sku_crud.get_by_id(sku_id)

    @staticmethod
    def _to_response(credit_note: CreditNote) -> CreditNoteResponse:
        return CreditNoteResponse(
            id=credit_note.id,
            credit_note_number=credit_note.credit_note_number,
            invoice_id=credit_note.invoice_id,
            invoice_number=credit_note.invoice.invoice_number,
            customer_email=credit_note.invoice.customer.email
            if credit_note.invoice.customer
            else None,
            reason=credit_note.reason,
            issue_date=credit_note.issue_date,
            subtotal_ex_vat=credit_note.subtotal_ex_vat,
            vat_amount=credit_note.vat_amount,
            total_inc_vat=credit_note.total_inc_vat,
            vat_rate=credit_note.vat_rate,
            created_at=credit_note.created_at,
            updated_at=credit_note.updated_at,
        )
