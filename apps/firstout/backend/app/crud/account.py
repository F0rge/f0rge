from __future__ import annotations

import datetime
import uuid
from collections.abc import Collection, Sequence
from decimal import Decimal
from typing import Optional

from sqlalchemy import Row, func, select
from sqlalchemy.ext.asyncio import AsyncSession
from sqlalchemy.sql import ColumnElement

from app.models.account import Account
from app.models.journal import JournalEntry, JournalLine, JournalStatus
from f0rge_db.crud import BaseCRUD
from f0rge_db.organisation import tenant_id_ctx


class AccountCRUD(BaseCRUD):
    def __init__(self, db: AsyncSession) -> None:
        super().__init__(db)

    async def get_by_id(
        self, account_id: uuid.UUID, *, for_update: bool = False
    ) -> Optional[Account]:
        statement = select(Account).where(
            Account.id == account_id, Account.team_id == tenant_id_ctx.get()
        )
        if for_update:
            statement = statement.with_for_update().execution_options(populate_existing=True)
        return (await self.db.execute(statement)).scalar_one_or_none()

    async def get_by_code(self, code: str) -> Optional[Account]:
        return (
            await self.db.execute(select(Account).where(Account.code == code))
        ).scalar_one_or_none()

    async def list_all(self) -> list[Account]:
        result = await self.db.execute(select(Account).order_by(Account.code))
        return list(result.scalars().all())

    async def lock_posting_accounts_by_id(
        self, ids: Collection[uuid.UUID]
    ) -> dict[uuid.UUID, Account]:
        accounts = await self._lock_posting_accounts(Account.id.in_(ids))
        return {account.id: account for account in accounts}

    async def lock_posting_accounts_by_code(self, codes: Collection[str]) -> dict[str, Account]:
        accounts = await self._lock_posting_accounts(Account.code.in_(codes))
        return {account.code: account for account in accounts}

    async def _lock_posting_accounts(self, criterion: ColumnElement[bool]) -> list[Account]:
        # FOR SHARE lets postings overlap while serializing them with an archive.
        statement = (
            select(Account)
            .where(criterion, Account.team_id == tenant_id_ctx.get())
            .order_by(Account.id)
            .with_for_update(read=True)
            .execution_options(populate_existing=True)
        )
        return list((await self.db.scalars(statement)).all())

    async def list_options(self) -> list[Row]:
        stmt = (
            select(
                Account.id,
                Account.code,
                Account.name,
                Account.type,
                Account.is_bank,
                Account.tax_treatment,
                Account.is_archived,
            )
            .where(Account.team_id == tenant_id_ctx.get())
            .order_by(Account.code)
        )
        return list((await self.db.execute(stmt)).all())

    async def count(self) -> int:
        result = await self.db.execute(select(func.count()).select_from(Account))
        return int(result.scalar_one())

    async def get_balances(
        self,
        account_id: Optional[uuid.UUID] = None,
        *,
        account_ids: Optional[list[uuid.UUID]] = None,
        from_date: Optional[datetime.date] = None,
        as_of: Optional[datetime.date] = None,
        journal_scope: Sequence[ColumnElement[bool]] = (),
    ) -> dict[uuid.UUID, Decimal]:
        """Return net balances for accounts with journal activity, including zero nets."""
        statement = (
            select(
                JournalLine.account_id,
                func.coalesce(func.sum(JournalLine.debit_zar), 0)
                - func.coalesce(func.sum(JournalLine.credit_zar), 0),
            )
            .select_from(JournalLine)
            .join(JournalEntry, JournalLine.entry_id == JournalEntry.id)
            .where(JournalEntry.status != JournalStatus.DRAFT)
            .group_by(JournalLine.account_id)
        )
        if account_id is not None:
            statement = statement.where(JournalLine.account_id == account_id)
        if account_ids is not None:
            statement = statement.where(JournalLine.account_id.in_(account_ids))
        if from_date is not None:
            statement = statement.where(JournalEntry.entry_date >= from_date)
        if as_of is not None:
            statement = statement.where(JournalEntry.entry_date <= as_of)
        if journal_scope:
            statement = statement.where(
                JournalEntry.id.in_(select(JournalEntry.id).where(*journal_scope))
            )
        result = await self.db.execute(statement)
        return {row[0]: Decimal(row[1]) for row in result.all()}
