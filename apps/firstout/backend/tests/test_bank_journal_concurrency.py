"""Competing bank journal matches on separate PostgreSQL connections."""

from __future__ import annotations

import asyncio
from datetime import date
from decimal import Decimal

from sqlalchemy import select, text
from sqlalchemy.ext.asyncio import async_sessionmaker, create_async_engine

from app.crud.account import AccountCRUD
from app.database import Base, TenantSession
from app.models.journal import JournalEntry, JournalStatus
from app.models.team import Team
from app.schemas.bank_import import BankImportMatchRequest, BankImportLineResponse
from app.schemas.journal import JournalCreate, JournalLineCreate
from app.services.bank_imports import BankImportService
from app.services.chart_of_accounts import ChartOfAccountsSeedService
from app.services.journals import JournalService
from app.services.users import BootstrapService
from f0rge_core.exceptions import ValidationError
from f0rge_db.organisation import tenant_id_ctx


async def test_concurrent_manual_matches_can_only_claim_one_journal_side(
    second_postgres_url: str,
) -> None:
    engine = create_async_engine(second_postgres_url)
    maker = async_sessionmaker(engine, expire_on_commit=False, sync_session_class=TenantSession)
    try:
        async with engine.begin() as conn:
            await conn.execute(text("CREATE EXTENSION citext"))
            await conn.execute(text("CREATE EXTENSION pg_trgm"))
            await conn.run_sync(Base.metadata.create_all)
        async with maker() as setup:
            await BootstrapService(setup).seed_if_empty()
            team_id = await setup.scalar(select(Team.id))
            assert team_id is not None
        token = tenant_id_ctx.set(team_id)
        try:
            async with maker() as setup:
                accounts = ChartOfAccountsSeedService(setup)
                await accounts.seed_if_empty()
                await accounts.ensure_bank_accounts()
                bank = await AccountCRUD(setup).get_by_code("1100")
                expense = await AccountCRUD(setup).get_by_code("5000")
                assert bank is not None and expense is not None
                journal = await JournalService(setup).create(
                    JournalCreate(
                        entry_date=date(2026, 9, 2),
                        status=JournalStatus.POSTED,
                        lines=[
                            JournalLineCreate(account_id=expense.id, debit_zar=Decimal("250")),
                            JournalLineCreate(account_id=bank.id, credit_zar=Decimal("250")),
                        ],
                    )
                )
                bank_import = await BankImportService(setup).create_from_csv(
                    "competing-lines.csv",
                    b"Date,Description,Amount\n2026-09-02,First,-250\n2026-09-02,Second,-250\n",
                    account_id=bank.id,
                )

            async with maker() as blocker, maker() as first, maker() as second:
                await blocker.scalar(
                    select(JournalEntry.id).where(JournalEntry.id == journal.id).with_for_update()
                )
                pids = [
                    await session.scalar(text("SELECT pg_backend_pid()"))
                    for session in (first, second)
                ]
                requests = [
                    asyncio.create_task(
                        BankImportService(session).match_line(
                            bank_import.id, line.id, BankImportMatchRequest(journal_id=journal.id)
                        )
                    )
                    for session, line in zip((first, second), bank_import.lines, strict=True)
                ]
                try:
                    async with asyncio.timeout(10):
                        for pid in pids:
                            while not await blocker.scalar(
                                text("SELECT cardinality(pg_blocking_pids(:pid)) > 0"),
                                {"pid": pid},
                            ):
                                await asyncio.sleep(0.01)
                finally:
                    await blocker.rollback()
                    results = await asyncio.wait_for(
                        asyncio.gather(*requests, return_exceptions=True), 10
                    )

            assert sum(isinstance(result, BankImportLineResponse) for result in results) == 1, (
                results
            )
            assert sum(isinstance(result, ValidationError) for result in results) == 1, results
            async with maker() as check:
                lines = (await BankImportService(check).get(bank_import.id)).lines
                assert sum(line.matched_journal_id == journal.id for line in lines) == 1
        finally:
            tenant_id_ctx.reset(token)
    finally:
        await engine.dispose()
