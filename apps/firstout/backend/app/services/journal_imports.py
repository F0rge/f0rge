from __future__ import annotations

import uuid
from typing import Optional

from fastapi import UploadFile
from sqlalchemy.ext.asyncio import AsyncSession

from app.crud.account import AccountCRUD
from app.crud.journal import JournalCRUD
from app.models.account import Account
from app.models.journal import JournalStatus
from app.schemas.journal import JournalCreate, JournalLineCreate, JournalResponse
from app.schemas.journal_import import (
    JournalImportPreviewJournal,
    JournalImportPreviewLine,
    JournalImportPreviewResponse,
    JournalImportRowError,
)
from app.services.books_periods import BooksPeriodLockedError
from app.services.journal_csv import (
    DEFAULT_NARRATION,
    JournalCsvParse,
    day_label,
    parse_journal_csv,
)
from app.services.journals import JournalService
from f0rge_core.exceptions import ConflictError, ValidationError
from f0rge_db.crud import unit_of_work

SIMPLEPAY_SOURCE = "import:simplepay"
DUPLICATE_MONTH_MESSAGE = "SimplePay import already exists for this month"


class JournalImportService:
    def __init__(self, db: AsyncSession) -> None:
        self.db = db
        self.crud = JournalCRUD(db)
        self.account_crud = AccountCRUD(db)
        self.journals = JournalService(db)

    async def preview(self, file: UploadFile) -> JournalImportPreviewResponse:
        parsed, errors, _accounts = await self._parse_and_validate(await file.read())
        return JournalImportPreviewResponse(
            lines=[
                JournalImportPreviewLine(
                    row=line.row,
                    account_code=line.account_code,
                    debit_zar=line.debit_zar,
                    credit_zar=line.credit_zar,
                )
                for line in parsed.lines
            ],
            errors=errors,
            balanced=_is_balanced(parsed),
            debit_total=parsed.debit_total,
            credit_total=parsed.credit_total,
            entry_date=parsed.entry_date,
            narration=parsed.narration,
            journals=[
                JournalImportPreviewJournal(
                    entry_date=group.entry_date,
                    narration=group.narration,
                    line_count=len(group.lines),
                    debit_total=group.debit_total,
                    credit_total=group.credit_total,
                )
                for group in parsed.groups
            ],
        )

    async def commit(
        self, file: UploadFile, user_id: Optional[uuid.UUID] = None
    ) -> list[JournalResponse]:
        """One posted journal per date in the file, all or nothing."""
        parsed, errors, accounts = await self._parse_and_validate(await file.read())
        if errors:
            raise ValidationError(errors[0].message)
        if not parsed.groups:
            raise ValidationError("date is required")
        several = len(parsed.groups) > 1
        staged = []
        for group in parsed.groups:
            day = day_label(group.entry_date)
            if await self.crud.get_posted_for_source_month(SIMPLEPAY_SOURCE, group.entry_date):
                raise ConflictError(
                    f"SimplePay import already exists for {group.entry_date:%B %Y}"
                    if several
                    else DUPLICATE_MONTH_MESSAGE
                )
            data = JournalCreate(
                entry_date=group.entry_date,
                memo=group.narration or DEFAULT_NARRATION,
                source=SIMPLEPAY_SOURCE,
                status=JournalStatus.POSTED,
                lines=[
                    JournalLineCreate(
                        account_id=accounts[line.account_code].id,
                        debit_zar=line.debit_zar,
                        credit_zar=line.credit_zar,
                    )
                    for line in group.lines
                ],
            )
            try:
                staged.append((data, await self.journals.validate_create(data)))
            except BooksPeriodLockedError as exc:
                if not several:
                    raise
                raise BooksPeriodLockedError(
                    f"Books period is locked for {day}. Nothing was imported."
                ) from exc
        async with unit_of_work(self.db):
            entries = [
                await self.journals.stage_create(data, user_id, amounts) for data, amounts in staged
            ]
        return [await self.journals.get_response(entry.id) for entry in entries]

    async def _parse_and_validate(
        self, content: bytes
    ) -> tuple[JournalCsvParse, list[JournalImportRowError], dict[str, Account]]:
        parsed = parse_journal_csv(content)
        errors = [
            JournalImportRowError(row=item.row, message=item.message) for item in parsed.errors
        ]
        accounts: dict[str, Account] = {}
        for line in parsed.lines:
            if not line.account_code or line.account_code in accounts:
                continue
            account = await self.account_crud.get_by_code(line.account_code)
            if account is None:
                errors.append(
                    JournalImportRowError(
                        row=line.row,
                        message=f"Account {line.account_code} not found",
                    )
                )
                continue
            accounts[line.account_code] = account
        return parsed, errors, accounts


def _is_balanced(parsed: JournalCsvParse) -> bool:
    return (
        len(parsed.lines) >= 2
        and parsed.debit_total == parsed.credit_total
        and all(g.debit_total == g.credit_total and len(g.lines) >= 2 for g in parsed.groups)
    )
