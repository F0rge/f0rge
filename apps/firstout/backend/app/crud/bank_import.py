from __future__ import annotations

import datetime
import uuid
from collections import Counter
from collections.abc import Sequence
from decimal import Decimal
from typing import Optional

from sqlalchemy import Select, case, delete, func, select
from sqlalchemy.engine import RowMapping
from sqlalchemy.ext.asyncio import AsyncSession
from sqlalchemy.orm import lazyload, selectinload
from sqlalchemy.sql.selectable import CTE

from app.models.bank_import import BankImport, BankImportLine
from app.models.journal import JournalDocumentType, JournalEntry, JournalLine, JournalStatus
from app.models.payment import Payment, PaymentDirection
from f0rge_db.crud import BaseCRUD
from f0rge_db.organisation import current_tenant_id


_MATCHED_JOURNAL_NUMBER = (
    selectinload(BankImportLine.matched_journal)
    .load_only(JournalEntry.journal_number, JournalEntry.source)
    .lazyload(JournalEntry.lines)
)

BankLineKey = tuple[datetime.date, Decimal, str, str | None]


class BankImportCRUD(BaseCRUD):
    def __init__(self, db: AsyncSession) -> None:
        super().__init__(db)

    async def lock_import(self, import_id: uuid.UUID) -> BankImport | None:
        return await self.db.scalar(
            select(BankImport)
            .options(lazyload(BankImport.account))
            .where(BankImport.id == import_id, BankImport.team_id == current_tenant_id())
            .with_for_update()
        )

    async def lock_and_count_matches(self, import_id: uuid.UUID) -> int:
        # Match writes lock the line first. Read its current state once locked.
        rows = await self.db.execute(
            select(BankImportLine.matched_payment_id, BankImportLine.matched_journal_id)
            .where(
                BankImportLine.import_id == import_id,
                BankImportLine.team_id == current_tenant_id(),
            )
            .order_by(BankImportLine.id)
            .with_for_update()
        )
        return sum(payment is not None or journal is not None for payment, journal in rows)

    async def delete_import(self, import_id: uuid.UUID) -> None:
        await self.db.execute(
            delete(BankImport).where(
                BankImport.id == import_id, BankImport.team_id == current_tenant_id()
            )
        )

    async def latest_statement_closing(
        self, account_id: uuid.UUID
    ) -> tuple[datetime.date, Decimal] | None:
        result = await self.db.execute(
            select(BankImport.closing_date, BankImport.closing_balance_zar)
            .where(
                BankImport.account_id == account_id,
                BankImport.team_id == current_tenant_id(),
                BankImport.closing_date.is_not(None),
                BankImport.closing_balance_zar.is_not(None),
            )
            .order_by(BankImport.closing_date.desc(), BankImport.created_at.desc(), BankImport.id)
            .limit(1)
        )
        row = result.one_or_none()
        return (row.closing_date, row.closing_balance_zar) if row else None

    async def imported_line_counts(
        self, account_id: uuid.UUID, dates: set[datetime.date]
    ) -> Counter[BankLineKey]:
        team_id = current_tenant_id()
        key_columns = (
            BankImportLine.transaction_date,
            BankImportLine.amount_zar,
            BankImportLine.description,
            BankImportLine.reference,
        )
        result = await self.db.execute(
            select(*key_columns, func.count())
            .join(BankImport, BankImport.id == BankImportLine.import_id)
            .where(
                BankImport.account_id == account_id,
                BankImport.team_id == team_id,
                BankImportLine.team_id == team_id,
                BankImportLine.transaction_date.in_(dates),
            )
            .group_by(*key_columns)
        )
        return Counter(
            {
                (date, amount, description, ref): count
                for date, amount, description, ref, count in result
            }
        )

    async def get_by_id(self, import_id: uuid.UUID) -> Optional[BankImport]:
        return (
            await self.db.execute(
                select(BankImport)
                .options(
                    selectinload(BankImport.account),
                    selectinload(BankImport.lines).selectinload(BankImportLine.matched_payment),
                    selectinload(BankImport.lines).options(_MATCHED_JOURNAL_NUMBER),
                    selectinload(BankImport.lines).selectinload(BankImportLine.allocations),
                )
                .where(BankImport.id == import_id)
            )
        ).scalar_one_or_none()

    async def list_all(self) -> list[BankImport]:
        result = await self.db.execute(
            select(BankImport)
            .options(
                selectinload(BankImport.account),
                selectinload(BankImport.lines),
            )
            .order_by(BankImport.created_at.desc())
        )
        return list(result.scalars().all())

    async def get_line_by_id(self, line_id: uuid.UUID) -> Optional[BankImportLine]:
        return (
            await self.db.execute(
                select(BankImportLine)
                .options(
                    selectinload(BankImportLine.matched_payment),
                    selectinload(BankImportLine.allocations),
                )
                .where(BankImportLine.id == line_id)
            )
        ).scalar_one_or_none()


class BankImportLineCRUD(BaseCRUD):
    def __init__(self, db: AsyncSession) -> None:
        super().__init__(db)

    async def get_by_id(
        self,
        line_id: uuid.UUID,
        *,
        import_id: Optional[uuid.UUID] = None,
        for_update: bool = False,
    ) -> Optional[BankImportLine]:
        stmt = (
            select(BankImportLine)
            .options(
                selectinload(BankImportLine.matched_payment),
                _MATCHED_JOURNAL_NUMBER,
                selectinload(BankImportLine.allocations),
            )
            .where(BankImportLine.id == line_id)
            .execution_options(populate_existing=True)
        )
        if import_id is not None:
            stmt = stmt.where(BankImportLine.import_id == import_id)
        if for_update:
            stmt = stmt.with_for_update()
        return (await self.db.execute(stmt)).scalar_one_or_none()

    async def get_for_matching(
        self, import_id: uuid.UUID, line_id: uuid.UUID
    ) -> Optional[tuple[BankImportLine, uuid.UUID]]:
        team_id = current_tenant_id()
        result = await self.db.execute(
            select(BankImportLine, BankImport.account_id)
            .join(BankImport, BankImport.id == BankImportLine.import_id)
            .where(
                BankImportLine.id == line_id,
                BankImportLine.import_id == import_id,
                BankImportLine.team_id == team_id,
                BankImport.team_id == team_id,
            )
        )
        row = result.one_or_none()
        return (row[0], row[1]) if row is not None else None

    def _bank_movements(self, account_id: uuid.UUID) -> Select:
        team_id = current_tenant_id()
        # A transfer can be reconciled on both accounts. Compare only the net
        # movement on this account and check whether this side is already matched.
        used_journal = (
            select(BankImportLine.id)
            .join(BankImport, BankImport.id == BankImportLine.import_id)
            .where(
                BankImportLine.matched_journal_id == JournalEntry.id,
                BankImportLine.team_id == team_id,
                BankImport.team_id == team_id,
                BankImport.account_id == account_id,
            )
            .exists()
        )
        return (
            select(
                JournalEntry.id,
                JournalEntry.document_id,
                JournalEntry.document_type,
                func.sum(JournalLine.debit_zar - JournalLine.credit_zar).label("amount_zar"),
                used_journal.label("already_matched"),
            )
            .join(JournalLine, JournalLine.entry_id == JournalEntry.id)
            .where(
                JournalEntry.team_id == team_id,
                JournalEntry.status == JournalStatus.POSTED,
                JournalLine.team_id == team_id,
                JournalLine.account_id == account_id,
            )
            .group_by(JournalEntry.id)
        )

    @staticmethod
    def _eligible_journal_sides(movements: CTE, amount_zar: Decimal) -> Select:
        return select(movements.c.id).where(
            movements.c.amount_zar == amount_zar, ~movements.c.already_matched
        )

    @staticmethod
    def _eligible_payment_movements(movements: CTE, amount_zar: Decimal) -> Select:
        return (
            select(movements.c.document_id)
            .where(movements.c.document_type == JournalDocumentType.PAYMENT)
            .group_by(movements.c.document_id)
            .having(
                func.sum(movements.c.amount_zar) == amount_zar,
                ~func.bool_or(movements.c.already_matched),
            )
        )

    @staticmethod
    def _linked_payment() -> Select:
        # Some payment-type journals represent deposits or refunds that have
        # no corresponding Payment row. Those are matched as journals.
        return select(Payment.id).where(
            JournalEntry.document_type == JournalDocumentType.PAYMENT,
            Payment.id == JournalEntry.document_id,
            Payment.team_id == JournalEntry.team_id,
        )

    async def get_journal_match_target(
        self, journal_id: uuid.UUID
    ) -> Optional[tuple[uuid.UUID, Optional[uuid.UUID]]]:
        result = await self.db.execute(
            select(JournalEntry.id, self._linked_payment().scalar_subquery()).where(
                JournalEntry.id == journal_id, JournalEntry.team_id == current_tenant_id()
            )
        )
        row = result.one_or_none()
        return (row[0], row[1]) if row is not None else None

    async def lock_eligible_journal_side(
        self, journal_id: uuid.UUID, account_id: uuid.UUID, amount_zar: Decimal
    ) -> bool:
        # Use a separate query after acquiring the lock so it sees a prior
        # match committed by a request that held the journal lock first.
        locked = await self.db.scalar(
            select(JournalEntry.id)
            .where(JournalEntry.id == journal_id, JournalEntry.team_id == current_tenant_id())
            .with_for_update()
        )
        if locked is None:
            return False
        movement = self._bank_movements(account_id).where(JournalEntry.id == journal_id).cte()
        eligible = self._eligible_journal_sides(movement, amount_zar)
        return bool(await self.db.scalar(select(eligible.exists())))

    async def payment_posted_to_statement(
        self, payment_id: uuid.UUID, account_id: uuid.UUID, amount_zar: Decimal
    ) -> bool:
        movements = (
            self._bank_movements(account_id).where(JournalEntry.document_id == payment_id).cte()
        )
        eligible = self._eligible_payment_movements(movements, amount_zar)
        return bool(await self.db.scalar(select(eligible.exists())))

    async def match_candidates(
        self, account_id: uuid.UUID, amount_zar: Decimal
    ) -> tuple[Sequence[RowMapping], Sequence[RowMapping]]:
        team_id = current_tenant_id()
        movements = self._bank_movements(account_id).cte()

        # Payments can settle foreign bills. Use the booked ZAR value and
        # the real journal posting to establish which account moved.
        signed_payment = case(
            (Payment.direction == PaymentDirection.IN, Payment.amount_zar),
            else_=-Payment.amount_zar,
        )
        payment_candidates = await self.db.execute(
            select(
                Payment.id,
                Payment.payment_number.label("number"),
                Payment.reference.label("description"),
                Payment.paid_on.label("posted_on"),
            )
            .where(
                Payment.team_id == team_id,
                Payment.voided_at.is_(None),
                Payment.is_reconciled.is_(False),
                signed_payment == amount_zar,
                Payment.id.in_(self._eligible_payment_movements(movements, amount_zar)),
            )
            .order_by(Payment.paid_on.desc(), Payment.payment_number.desc(), Payment.id)
        )
        journal_candidates = await self.db.execute(
            select(
                JournalEntry.id,
                JournalEntry.journal_number.label("number"),
                JournalEntry.memo.label("description"),
                JournalEntry.entry_date.label("posted_on"),
            )
            .where(
                JournalEntry.id.in_(self._eligible_journal_sides(movements, amount_zar)),
                ~self._linked_payment().exists(),
            )
            .order_by(
                JournalEntry.entry_date.desc(),
                JournalEntry.journal_number.desc().nulls_last(),
                JournalEntry.id,
            )
        )
        return payment_candidates.mappings().all(), journal_candidates.mappings().all()

    async def list_unmatched(self, account_id: Optional[uuid.UUID] = None) -> list[BankImportLine]:
        stmt = (
            select(BankImportLine)
            .join(BankImport, BankImportLine.import_id == BankImport.id)
            .options(
                selectinload(BankImportLine.bank_import),
                selectinload(BankImportLine.matched_payment),
                selectinload(BankImportLine.allocations),
            )
            .where(
                BankImportLine.matched_payment_id.is_(None),
                BankImportLine.matched_journal_id.is_(None),
                BankImportLine.excluded_at.is_(None),
            )
            .order_by(BankImportLine.transaction_date.desc())
        )
        if account_id is not None:
            stmt = stmt.where(BankImport.account_id == account_id)
        result = await self.db.execute(stmt)
        return list(result.scalars().all())

    async def unmatched_counts_by_account(self) -> dict[uuid.UUID, int]:
        result = await self.db.execute(
            select(BankImport.account_id, func.count())
            .select_from(BankImportLine)
            .join(BankImport, BankImportLine.import_id == BankImport.id)
            .where(
                BankImportLine.matched_payment_id.is_(None),
                BankImportLine.matched_journal_id.is_(None),
                BankImportLine.excluded_at.is_(None),
            )
            .group_by(BankImport.account_id)
        )
        return {row[0]: int(row[1]) for row in result.all()}
