from __future__ import annotations

import datetime
import uuid
from dataclasses import dataclass
from decimal import Decimal
from typing import Optional

from sqlalchemy import Row, and_, case, func, select
from sqlalchemy.ext.asyncio import AsyncSession

from app.models.customer import Customer
from app.models.layby import Layby, LaybyStatus
from app.models.tax_invoice import TaxInvoice
from app.services.customer_match import customer_search_clause
from app.services.payment_terms import invoice_overdue_predicate
from f0rge_db.crud import BaseCRUD
from f0rge_db.organisation import tenant_id_ctx


@dataclass(frozen=True)
class CustomerInvoiceAgg:
    open_count: int = 0
    open_zar: Decimal = Decimal("0")
    overdue_count: int = 0
    overdue_zar: Decimal = Decimal("0")
    last_purchase_date: Optional[datetime.date] = None


@dataclass(frozen=True)
class CustomerLaybyAgg:
    active_count: int = 0
    active_zar: Decimal = Decimal("0")


class CustomerCRUD(BaseCRUD):
    def __init__(self, db: AsyncSession) -> None:
        super().__init__(db)

    async def get_by_id(self, customer_id: uuid.UUID) -> Optional[Customer]:
        return (
            await self.db.execute(
                select(Customer).where(
                    Customer.id == customer_id, Customer.team_id == tenant_id_ctx.get()
                )
            )
        ).scalar_one_or_none()

    async def list_all(self, q: Optional[str] = None, archived: bool = False) -> list[Customer]:
        stmt = (
            select(Customer)
            .where(Customer.team_id == tenant_id_ctx.get(), Customer.is_archived.is_(archived))
            .order_by(Customer.name)
        )
        clause = customer_search_clause(q)
        if clause is not None:
            stmt = stmt.where(clause)
        result = await self.db.execute(stmt)
        return list(result.scalars().all())

    async def list_options(self, archived: Optional[bool]) -> list[Row]:
        stmt = (
            select(
                Customer.id,
                Customer.name,
                Customer.email,
                Customer.phone,
                Customer.is_archived,
                Customer.customer_type,
                Customer.price_classification,
                Customer.price_list_id,
                Customer.payment_terms_days,
                Customer.on_hold,
            )
            .where(Customer.team_id == tenant_id_ctx.get())
            .order_by(Customer.name)
        )
        if archived is not None:
            stmt = stmt.where(Customer.is_archived.is_(archived))
        return list((await self.db.execute(stmt)).all())

    async def list_by_ids(self, customer_ids: list[uuid.UUID]) -> list[Customer]:
        result = await self.db.execute(
            select(Customer).where(
                Customer.id.in_(customer_ids), Customer.team_id == tenant_id_ctx.get()
            )
        )
        return list(result.scalars().all())

    async def archive_counts(self) -> tuple[int, int]:
        row = (
            await self.db.execute(
                select(
                    func.count().filter(Customer.is_archived.is_(False)),
                    func.count().filter(Customer.is_archived.is_(True)),
                )
                .select_from(Customer)
                .where(Customer.team_id == tenant_id_ctx.get())
            )
        ).one()
        return int(row[0]), int(row[1])

    async def invoice_aggregates_for_customers(
        self,
        customer_ids: list[uuid.UUID],
        as_of: datetime.date,
    ) -> dict[uuid.UUID, CustomerInvoiceAgg]:
        if not customer_ids:
            return {}

        # Positive balances only: credit on one invoice is not netted against another.
        balance = TaxInvoice.balance
        live = TaxInvoice.is_archive.is_(False)
        open_balance = and_(balance > 0, live)
        overdue_clause = invoice_overdue_predicate(as_of)
        stmt = (
            select(
                TaxInvoice.customer_id,
                func.count().filter(open_balance).label("open_count"),
                func.coalesce(
                    func.sum(case((open_balance, balance), else_=Decimal("0"))),
                    Decimal("0"),
                ).label("open_zar"),
                func.count().filter(overdue_clause).label("overdue_count"),
                func.coalesce(
                    func.sum(
                        case(
                            (overdue_clause, balance),
                            else_=Decimal("0"),
                        )
                    ),
                    Decimal("0"),
                ).label("overdue_zar"),
                func.max(TaxInvoice.issue_date).label("last_purchase_date"),
            )
            .where(TaxInvoice.customer_id.in_(customer_ids))
            .group_by(TaxInvoice.customer_id)
        )
        rows = (await self.db.execute(stmt)).all()
        return {
            row.customer_id: CustomerInvoiceAgg(
                open_count=int(row.open_count),
                open_zar=Decimal(row.open_zar),
                overdue_count=int(row.overdue_count),
                overdue_zar=Decimal(row.overdue_zar),
                last_purchase_date=row.last_purchase_date,
            )
            for row in rows
        }

    async def layby_aggregates_for_customers(
        self,
        customer_ids: list[uuid.UUID],
    ) -> dict[uuid.UUID, CustomerLaybyAgg]:
        if not customer_ids:
            return {}

        active_statuses = (LaybyStatus.OPEN, LaybyStatus.READY)
        balance = Layby.total_inc_vat - Layby.amount_paid
        stmt = (
            select(
                Layby.customer_id,
                func.count().filter(Layby.status.in_(active_statuses)).label("active_count"),
                func.coalesce(
                    func.sum(
                        case(
                            (Layby.status.in_(active_statuses), balance),
                            else_=Decimal("0"),
                        )
                    ),
                    Decimal("0"),
                ).label("active_zar"),
            )
            .where(Layby.customer_id.in_(customer_ids))
            .group_by(Layby.customer_id)
        )
        rows = (await self.db.execute(stmt)).all()
        return {
            row.customer_id: CustomerLaybyAgg(
                active_count=int(row.active_count),
                active_zar=Decimal(row.active_zar),
            )
            for row in rows
        }
