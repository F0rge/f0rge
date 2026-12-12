from __future__ import annotations

import uuid
from collections.abc import Collection
from decimal import ROUND_HALF_UP, Decimal
from typing import Optional

from sqlalchemy import ColumnElement, and_, exists, not_, select, update
from sqlalchemy.ext.asyncio import AsyncSession

from app.crud.account import AccountCRUD
from app.crud.journal import JournalCRUD
from app.models.account import Account
from app.models.bank_import import BankImportLine
from app.models.books_event import BooksDocumentType, BooksEventAction
from app.models.journal import (
    JournalDocumentType,
    JournalEntry,
    JournalLine,
    JournalStatus,
)
from app.permissions import STOCK_COST_VIEW
from app.services.accounts import require_postable_account
from app.services.books_events import BooksEventService
from app.services.books_periods import assert_date_postable
from app.schemas.journal import (
    JournalCreate,
    JournalLineCreate,
    JournalLineResponse,
    JournalListItem,
    JournalResponse,
    JournalUpdate,
)
from app.schemas.page import Page, PageParams
from app.services.chart_of_accounts import CODE_INVENTORY
from app.services.permissions import PermissionService
from app.services.vat import CENT
from f0rge_core.exceptions import NotFoundError, ValidationError
from f0rge_db.crud import unit_of_work
from f0rge_db.organisation import tenant_id_ctx


def moves_stock_at_cost() -> ColumnElement[bool]:
    """A journal with a line on Inventory: cost of sales, stock adjustments, returns to stock
    and their reversals. Supplier bills are left out, as their amounts are readable anyway."""
    return and_(
        JournalEntry.document_type != JournalDocumentType.BILL,
        exists().where(
            JournalLine.entry_id == JournalEntry.id,
            JournalLine.team_id == JournalEntry.team_id,
            Account.id == JournalLine.account_id,
            Account.team_id == JournalEntry.team_id,
            Account.code == CODE_INVENTORY,
        ),
    )


async def journals_visible_to(db: AsyncSession, viewer_id: uuid.UUID) -> list[ColumnElement[bool]]:
    """Journals follow cost visibility: without stock.cost.view, journals that move stock at
    cost are left out. Every journal read (list, get, report, workspace) filters with this."""
    if await PermissionService(db).has_permission(viewer_id, STOCK_COST_VIEW):
        return []
    return [not_(moves_stock_at_cost())]


class JournalService:
    def __init__(self, db: AsyncSession) -> None:
        self.db = db
        self.crud = JournalCRUD(db)
        self.account_crud = AccountCRUD(db)
        self.events = BooksEventService(db)

    async def list(self, params: PageParams, viewer_id: uuid.UUID) -> Page[JournalListItem]:
        entries, total = await self.crud.list_page(
            limit=params.limit,
            offset=params.offset,
            q=params.q,
            where=await journals_visible_to(self.db, viewer_id),
        )
        return Page(
            items=[self._to_list_item(entry) for entry in entries],
            total=total,
        )

    async def list_by_ids(self, journal_ids: list[uuid.UUID]) -> list[JournalListItem]:
        return [self._to_list_item(row) for row in await self.crud.list_by_ids(journal_ids)]

    async def get(self, journal_id: uuid.UUID, viewer_id: uuid.UUID) -> JournalResponse:
        await self._require_visible(journal_id, viewer_id)
        return await self.get_response(journal_id)

    async def _require_visible(self, journal_id: uuid.UUID, viewer_id: uuid.UUID) -> None:
        """404 for a journal this viewer may not read, before any route loads or changes it."""
        scope = await journals_visible_to(self.db, viewer_id)
        if scope and not await self.db.scalar(
            select(
                exists().where(
                    JournalEntry.id == journal_id,
                    JournalEntry.team_id == tenant_id_ctx.get(),
                    *scope,
                )
            )
        ):
            raise NotFoundError("Journal not found")

    async def create(
        self, data: JournalCreate, user_id: Optional[uuid.UUID] = None
    ) -> JournalResponse:
        amounts = await self.validate_create(data)
        async with unit_of_work(self.db):
            entry = await self.stage_create(data, user_id, amounts)
        return await self.get_response(entry.id)

    async def validate_create(
        self, data: JournalCreate
    ) -> list[tuple[JournalLineCreate, Decimal, Decimal]]:
        if data.status == JournalStatus.VOIDED:
            raise ValidationError("Cannot create a voided journal")
        await assert_date_postable(self.db, data.entry_date)
        return self._validated_line_amounts(data.lines)

    async def stage_create(
        self,
        data: JournalCreate,
        user_id: Optional[uuid.UUID],
        amounts: list[tuple[JournalLineCreate, Decimal, Decimal]],
    ) -> JournalEntry:
        await self._require_postable_accounts({line.account_id for line, _, _ in amounts})
        entry_id = uuid.uuid4()
        entry = JournalEntry(
            id=entry_id,
            document_type=JournalDocumentType.MANUAL,
            document_id=entry_id,
            memo=data.memo,
            status=data.status,
            entry_date=data.entry_date,
            source=data.source,
            journal_number=None,
        )
        entry.journal_number = await self.crud.get_next_journal_number()
        await self.crud.add_and_flush(entry)
        for line, debit, credit in amounts:
            await self.crud.add_line(
                JournalLine(
                    entry_id=entry.id,
                    account_id=line.account_id,
                    debit_zar=debit,
                    credit_zar=credit,
                )
            )
        action = (
            BooksEventAction.POSTED
            if data.status == JournalStatus.POSTED
            else BooksEventAction.CREATED
        )
        await self.events.record(
            BooksDocumentType.JOURNAL,
            entry.id,
            action,
            actor_user_id=user_id,
        )

        return entry

    async def post(self, journal_id: uuid.UUID, user_id: uuid.UUID) -> JournalResponse:
        await self._require_visible(journal_id, user_id)
        entry = await self._get_or_404(journal_id, for_update=True)
        if entry.status != JournalStatus.DRAFT:
            raise ValidationError("Journal is not a draft")
        await assert_date_postable(self.db, entry.entry_date)
        async with unit_of_work(self.db):
            await self._require_postable_accounts({line.account_id for line in entry.lines})
            entry.status = JournalStatus.POSTED
            await self.events.record(
                BooksDocumentType.JOURNAL,
                entry.id,
                BooksEventAction.POSTED,
                actor_user_id=user_id,
            )
        return await self.get_response(entry.id)

    async def update(
        self, journal_id: uuid.UUID, data: JournalUpdate, user_id: uuid.UUID
    ) -> JournalResponse:
        await self._require_visible(journal_id, user_id)
        entry = await self._get_or_404(journal_id, for_update=True)
        if entry.status != JournalStatus.DRAFT:
            raise ValidationError("Only draft journals can be edited")
        await assert_date_postable(self.db, data.entry_date)
        amounts = self._validated_line_amounts(data.lines)
        async with unit_of_work(self.db):
            await self._require_postable_accounts({line.account_id for line, _, _ in amounts})
            entry.entry_date = data.entry_date
            entry.memo = data.memo
            entry.lines.clear()
            await self.db.flush()
            for line, debit, credit in amounts:
                await self.crud.add_line(
                    JournalLine(
                        entry_id=entry.id,
                        account_id=line.account_id,
                        debit_zar=debit,
                        credit_zar=credit,
                    )
                )
            await self.events.record(
                BooksDocumentType.JOURNAL,
                entry.id,
                BooksEventAction.UPDATED,
                actor_user_id=user_id,
            )
        self.db.expire(entry)
        return await self.get_response(journal_id)

    async def delete(self, journal_id: uuid.UUID, user_id: uuid.UUID) -> None:
        """A draft was never posted, so it goes without a trace in the ledger. Its JE
        number is not reused: the sequence keeps the gap."""
        await self._require_visible(journal_id, user_id)
        entry = await self._get_or_404(journal_id, for_update=True)
        if entry.status != JournalStatus.DRAFT:
            raise ValidationError("Only draft journals can be deleted")
        async with unit_of_work(self.db):
            await self.db.delete(entry)

    async def _require_postable_accounts(self, account_ids: Collection[uuid.UUID]) -> None:
        accounts = await self.account_crud.lock_posting_accounts_by_id(account_ids)
        if len(accounts) != len(account_ids):
            raise NotFoundError("Account not found")
        for account in accounts.values():
            require_postable_account(account)

    async def void(self, journal_id: uuid.UUID, user_id: uuid.UUID) -> JournalResponse:
        await self._require_visible(journal_id, user_id)
        entry = await self._get_or_404(journal_id, for_update=True)
        if entry.document_type != JournalDocumentType.MANUAL:
            raise ValidationError("Only manual journals can be voided")
        if entry.status != JournalStatus.POSTED:
            raise ValidationError("Only posted journals can be voided")
        original = await self._reversed_by(entry.id)
        if original is not None:
            # Voiding a reversal would put the original's money back while it reads Voided.
            raise ValidationError(
                f"{entry.journal_number} reverses {original.journal_number} and cannot be "
                f"reversed. To bring {original.journal_number} back, copy it to a new journal."
            )

        await assert_date_postable(self.db, entry.entry_date)

        async with unit_of_work(self.db):
            await self.stage_reversal(entry, memo=f"Void of {entry.journal_number}")
            await self.events.record(
                BooksDocumentType.JOURNAL,
                entry.id,
                BooksEventAction.VOIDED,
                actor_user_id=user_id,
            )

        return await self.get_response(entry.id)

    async def stage_reversal(
        self,
        entry: JournalEntry,
        *,
        memo: str,
        document_type: JournalDocumentType = JournalDocumentType.MANUAL,
        document_id: Optional[uuid.UUID] = None,
    ) -> JournalEntry:
        """Post the mirror image of ``entry`` on its date and mark it voided.

        Stages only; the caller owns the transaction and the period check. A manual
        void's reversal is its own document; a source document passes its own id.
        """
        # A reversal must use the original accounts, even if they have since
        # been archived. Serialize this change to their balances with archiving.
        await self.account_crud.lock_posting_accounts_by_id(
            {line.account_id for line in entry.lines}
        )
        reversing_id = uuid.uuid4()
        reversing = JournalEntry(
            id=reversing_id,
            document_type=document_type,
            document_id=document_id or reversing_id,
            memo=memo,
            status=JournalStatus.POSTED,
            entry_date=entry.entry_date,
            source="void",
            journal_number=await self.crud.get_next_journal_number(),
        )
        await self.crud.add_and_flush(reversing)
        for line in entry.lines:
            await self.crud.add_line(
                JournalLine(
                    entry_id=reversing.id,
                    account_id=line.account_id,
                    debit_zar=line.credit_zar,
                    credit_zar=line.debit_zar,
                )
            )
        entry.status = JournalStatus.VOIDED
        entry.voided_by_id = reversing.id
        # A bank line matched to this journal is no longer explained by it: back to the queue.
        await self.db.execute(
            update(BankImportLine)
            .where(
                BankImportLine.matched_journal_id == entry.id,
                BankImportLine.team_id == tenant_id_ctx.get(),
            )
            .values(matched_journal_id=None)
            .execution_options(synchronize_session="fetch")
        )
        return reversing

    async def get_response(self, journal_id: uuid.UUID) -> JournalResponse:
        entry = await self._get_or_404(journal_id)
        return self._to_response(entry, await self._reversed_by(entry.id))

    async def _reversed_by(self, reversal_id: uuid.UUID) -> Optional[JournalEntry]:
        """The journal this entry reverses, when it is a void's reversing entry."""
        return await self.db.scalar(
            select(JournalEntry).where(
                JournalEntry.voided_by_id == reversal_id,
                JournalEntry.team_id == tenant_id_ctx.get(),
            )
        )

    async def _get_or_404(self, journal_id: uuid.UUID, *, for_update: bool = False) -> JournalEntry:
        entry = await self.crud.get_entry_by_id(journal_id, for_update=for_update)
        # Row-level security scopes this in production; say it here too.
        if entry is None or entry.team_id != tenant_id_ctx.get():
            raise NotFoundError("Journal not found")
        return entry

    @staticmethod
    def _validated_line_amounts(
        lines: list[JournalLineCreate],
    ) -> list[tuple[JournalLineCreate, Decimal, Decimal]]:
        if len(lines) < 2:
            raise ValidationError("Journal must have at least two lines")
        amounts: list[tuple[JournalLineCreate, Decimal, Decimal]] = []
        total_debit = Decimal(0)
        total_credit = Decimal(0)
        for line in lines:
            debit = line.debit_zar.quantize(CENT, rounding=ROUND_HALF_UP)
            credit = line.credit_zar.quantize(CENT, rounding=ROUND_HALF_UP)
            if (debit > 0 and credit == 0) or (credit > 0 and debit == 0):
                amounts.append((line, debit, credit))
                total_debit += debit
                total_credit += credit
                continue
            raise ValidationError("Each line must be debit or credit, not both")
        if total_debit != total_credit:
            raise ValidationError("Journal entry must balance")
        return amounts

    @staticmethod
    def _to_list_item(entry: JournalEntry) -> JournalListItem:
        debit_total = sum((line.debit_zar for line in entry.lines), Decimal(0))
        credit_total = sum((line.credit_zar for line in entry.lines), Decimal(0))
        return JournalListItem(
            id=entry.id,
            document_type=entry.document_type,
            document_id=entry.document_id,
            memo=entry.memo,
            status=entry.status,
            source=entry.source,
            journal_number=entry.journal_number,
            entry_date=entry.entry_date,
            voided_by_id=entry.voided_by_id,
            debit_total_zar=debit_total,
            credit_total_zar=credit_total,
            created_at=entry.created_at,
        )

    @staticmethod
    def _to_response(
        entry: JournalEntry, reverses: Optional[JournalEntry] = None
    ) -> JournalResponse:
        line_responses = [
            JournalLineResponse(
                id=line.id,
                account_id=line.account_id,
                account_code=line.account.code,
                account_name=line.account.name,
                debit_zar=line.debit_zar,
                credit_zar=line.credit_zar,
            )
            for line in entry.lines
        ]
        debit_total = sum((line.debit_zar for line in entry.lines), Decimal(0))
        credit_total = sum((line.credit_zar for line in entry.lines), Decimal(0))
        return JournalResponse(
            id=entry.id,
            document_type=entry.document_type,
            document_id=entry.document_id,
            memo=entry.memo,
            status=entry.status,
            source=entry.source,
            journal_number=entry.journal_number,
            entry_date=entry.entry_date,
            voided_by_id=entry.voided_by_id,
            debit_total_zar=debit_total,
            credit_total_zar=credit_total,
            lines=line_responses,
            created_at=entry.created_at,
            reverses_id=reverses.id if reverses else None,
            reverses_number=reverses.journal_number if reverses else None,
        )
