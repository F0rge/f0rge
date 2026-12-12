from __future__ import annotations

import datetime
import uuid
from collections.abc import Sequence
from typing import Optional

from sqlalchemy import ColumnElement, func, or_, select
from sqlalchemy.ext.asyncio import AsyncSession
from sqlalchemy.orm import selectinload

from app.models.journal import JournalDocumentType, JournalEntry, JournalLine, JournalStatus
from f0rge_db.crud import BaseCRUD


class JournalCRUD(BaseCRUD):
    def __init__(self, db: AsyncSession) -> None:
        super().__init__(db)

    def _with_lines(self):
        return select(JournalEntry).options(
            selectinload(JournalEntry.lines).selectinload(JournalLine.account)
        )

    async def get_entry_by_id(
        self, entry_id: uuid.UUID, *, for_update: bool = False
    ) -> Optional[JournalEntry]:
        statement = self._with_lines().where(JournalEntry.id == entry_id)
        if for_update:
            statement = statement.with_for_update().execution_options(populate_existing=True)
        return (await self.db.execute(statement)).scalar_one_or_none()

    async def list_posted_for_document(
        self,
        document_type: JournalDocumentType,
        document_id: uuid.UUID,
        *,
        where: Sequence[ColumnElement[bool]] = (),
    ) -> list[JournalEntry]:
        result = await self.db.execute(
            self._with_lines().where(
                JournalEntry.document_type == document_type,
                JournalEntry.document_id == document_id,
                JournalEntry.status == JournalStatus.POSTED,
                *where,
            )
        )
        return list(result.scalars().all())

    async def list_all(self) -> list[JournalEntry]:
        result = await self.db.execute(
            self._with_lines().order_by(JournalEntry.created_at.desc(), JournalEntry.id.desc())
        )
        return list(result.scalars().all())

    async def list_page(
        self,
        *,
        limit: int,
        offset: int,
        q: Optional[str] = None,
        where: Sequence[ColumnElement[bool]] = (),
    ) -> tuple[list[JournalEntry], int]:
        filters = list(where)
        if q:
            pattern = f"%{q}%"
            filters.append(
                or_(
                    JournalEntry.journal_number.ilike(pattern),
                    JournalEntry.memo.ilike(pattern),
                )
            )
        count_stmt = select(func.count(JournalEntry.id))
        if filters:
            count_stmt = count_stmt.where(*filters)
        total = await self.db.scalar(count_stmt) or 0

        stmt = select(JournalEntry).options(selectinload(JournalEntry.lines))
        if filters:
            stmt = stmt.where(*filters)
        stmt = (
            stmt.order_by(
                JournalEntry.entry_date.desc(),
                JournalEntry.journal_number.desc().nulls_last(),
            )
            .limit(limit)
            .offset(offset)
        )
        result = await self.db.execute(stmt)
        return list(result.scalars().unique().all()), total

    async def list_by_ids(self, journal_ids: list[uuid.UUID]) -> list[JournalEntry]:
        """Loaded for list items, like ``list_page``."""
        result = await self.db.execute(
            select(JournalEntry)
            .options(selectinload(JournalEntry.lines))
            .where(JournalEntry.id.in_(journal_ids))
        )
        return list(result.scalars().unique().all())

    async def get_next_journal_number(self) -> str:
        from app.services.document_numbering import DocumentNumberingService

        return await DocumentNumberingService(self.db).allocate("journal")

    async def add_line(self, line: JournalLine) -> None:
        await self.add_and_flush(line)

    async def get_posted_for_source_month(
        self, source: str, entry_date: datetime.date
    ) -> Optional[JournalEntry]:
        start = entry_date.replace(day=1)
        if start.month == 12:
            end = datetime.date(start.year + 1, 1, 1)
        else:
            end = datetime.date(start.year, start.month + 1, 1)
        result = await self.db.execute(
            select(JournalEntry)
            .where(
                JournalEntry.source == source,
                JournalEntry.status == JournalStatus.POSTED,
                JournalEntry.entry_date >= start,
                JournalEntry.entry_date < end,
            )
            .limit(1)
        )
        return result.scalar_one_or_none()
