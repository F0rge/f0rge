from __future__ import annotations

import uuid
from decimal import Decimal
from typing import Optional

from sqlalchemy import Row, func, select
from sqlalchemy.ext.asyncio import AsyncSession

from app.models.account import Account
from app.models.journal import JournalEntry, JournalLine, JournalStatus
from f0rge_db.crud import BaseCRUD
from f0rge_db.organisation import tenant_id_ctx


class AccountCRUD(BaseCRUD):
    def __init__(self, db: AsyncSession) -> None:
        super().__init__(db)

    async def get_by_id(self, account_id: uuid.UUID) -> Optional[Account]:
        return (
            await self.db.execute(
                select(Account).where(
                    Account.id == account_id, Account.team_id == tenant_id_ctx.get()
                )
            )
        ).scalar_one_or_none()

    async def get_by_code(self, code: str) -> Optional[Account]:
        return (
            await self.db.execute(select(Account).where(Account.code == code))
        ).scalar_one_or_none()

    async def list_all(self) -> list[Account]:
        result = await self.db.execute(select(Account).order_by(Account.code))
        return list(result.scalars().all())

    async def list_options(self) -> list[Row]:
        stmt = (
            select(
                Account.id,
                Account.code,
                Account.name,
                Account.type,
                Account.is_bank,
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
    ) -> dict[uuid.UUID, Decimal]:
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
        result = await self.db.execute(statement)
        return {row[0]: Decimal(row[1]) for row in result.all()}
