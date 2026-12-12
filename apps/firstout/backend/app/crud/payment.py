from __future__ import annotations

import datetime
import uuid
from decimal import Decimal
from typing import Optional

from sqlalchemy import Numeric, String, any_, case, cast, func, or_, select
from sqlalchemy.dialects.postgresql import ARRAY
from sqlalchemy.ext.asyncio import AsyncSession
from sqlalchemy.orm import selectinload

from app.models.bill import Bill
from app.models.customer import Customer
from app.models.payment import Payment, PaymentAllocation, PaymentDirection
from app.models.supplier import Supplier
from app.models.tax_invoice import TaxInvoice
from f0rge_db.crud import BaseCRUD
from f0rge_db.organisation import current_tenant_id

# Party and document number are shown with every payment.
_DOCUMENTS = (
    selectinload(Payment.invoice).selectinload(TaxInvoice.customer),
    selectinload(Payment.bill).selectinload(Bill.supplier),
    selectinload(Payment.customer),
    selectinload(Payment.supplier),
    selectinload(Payment.allocations).selectinload(PaymentAllocation.invoice),
    selectinload(Payment.allocations).selectinload(PaymentAllocation.bill),
)


class PaymentCRUD(BaseCRUD):
    def __init__(self, db: AsyncSession) -> None:
        super().__init__(db)

    async def get_by_id(
        self, payment_id: uuid.UUID, *, for_update: bool = False
    ) -> Optional[Payment]:
        stmt = (
            select(Payment)
            .options(*_DOCUMENTS)
            .where(Payment.id == payment_id)
            .execution_options(populate_existing=True)
        )
        if for_update:
            stmt = stmt.with_for_update()
        return (await self.db.execute(stmt)).scalar_one_or_none()

    async def bank_suggestion_candidates(self, amounts: set[Decimal]) -> list[Payment]:
        if not amounts:
            return []
        result = await self.db.scalars(
            select(Payment)
            .options(*_DOCUMENTS)
            .where(
                Payment.team_id == current_tenant_id(),
                Payment.voided_at.is_(None),
                Payment.is_reconciled.is_(False),
                Payment.amount_zar == any_(cast(list(amounts), ARRAY(Numeric))),
            )
        )
        return list(result.all())

    async def bank_referenced_numbers(self, tokens: set[str]) -> list[str]:
        if not tokens:
            return []
        result = await self.db.scalars(
            select(Payment.payment_number).where(
                Payment.team_id == current_tenant_id(),
                func.upper(func.btrim(Payment.payment_number))
                == any_(cast(list(tokens), ARRAY(String))),
            )
        )
        return list(result.all())

    async def list_by_ids(self, payment_ids: list[uuid.UUID]) -> list[Payment]:
        result = await self.db.execute(
            select(Payment).options(*_DOCUMENTS).where(Payment.id.in_(payment_ids))
        )
        return list(result.scalars().all())

    async def summary(
        self, start: datetime.date, end: datetime.date
    ) -> tuple[dict[PaymentDirection, tuple[int, Decimal]], int, Decimal]:
        """Live (unvoided) totals paid in ``[start, end)`` per direction, and unreconciled."""
        live = Payment.voided_at.is_(None)
        month = await self.db.execute(
            select(Payment.direction, func.count(), func.coalesce(func.sum(Payment.amount_zar), 0))
            .where(live, Payment.paid_on >= start, Payment.paid_on < end)
            .group_by(Payment.direction)
        )
        signed = case(
            (Payment.direction == PaymentDirection.IN, Payment.amount_zar),
            else_=-Payment.amount_zar,
        )
        count, net = (
            await self.db.execute(
                select(func.count(), func.coalesce(func.sum(signed), 0)).where(
                    live, Payment.is_reconciled.is_(False)
                )
            )
        ).one()
        return {row[0]: (row[1], row[2]) for row in month.all()}, count, net

    async def list_page(
        self,
        *,
        limit: int,
        offset: int,
        q: Optional[str] = None,
        invoice_id: Optional[uuid.UUID] = None,
        bill_id: Optional[uuid.UUID] = None,
        customer_id: Optional[uuid.UUID] = None,
    ) -> tuple[list[Payment], int]:
        filters = []
        if invoice_id is not None:
            filters.append(
                or_(
                    Payment.invoice_id == invoice_id,
                    Payment.allocations.any(
                        (PaymentAllocation.invoice_id == invoice_id)
                        & PaymentAllocation.reversed_at.is_(None)
                    ),
                )
            )
        if bill_id is not None:
            filters.append(
                or_(
                    Payment.bill_id == bill_id,
                    Payment.allocations.any(PaymentAllocation.bill_id == bill_id),
                )
            )
        if customer_id is not None:
            filters.append(
                or_(
                    Payment.customer_id == customer_id,
                    Payment.invoice.has(TaxInvoice.customer_id == customer_id),
                )
            )
        if q:
            pattern = f"%{q}%"
            filters.append(
                or_(
                    Payment.payment_number.ilike(pattern),
                    Payment.customer.has(Customer.name.ilike(pattern)),
                    Payment.supplier.has(Supplier.name.ilike(pattern)),
                    Payment.invoice.has(TaxInvoice.customer.has(Customer.name.ilike(pattern))),
                    Payment.bill.has(Bill.supplier.has(Supplier.name.ilike(pattern))),
                )
            )
        total = await self.db.scalar(select(func.count(Payment.id)).where(*filters)) or 0
        stmt = select(Payment).options(*_DOCUMENTS).where(*filters)
        stmt = (
            stmt.order_by(Payment.paid_on.desc(), Payment.payment_number.desc())
            .limit(limit)
            .offset(offset)
        )
        result = await self.db.execute(stmt)
        return list(result.scalars().unique().all()), total

    async def get_next_payment_number(self) -> str:
        from app.services.document_numbering import DocumentNumberingService

        return await DocumentNumberingService(self.db).allocate("payment")
