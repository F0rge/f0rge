"""Competing bank document matches on separate PostgreSQL connections."""

from __future__ import annotations

import asyncio
from datetime import date
from decimal import Decimal

import pytest
from sqlalchemy import select, text
from sqlalchemy.ext.asyncio import async_sessionmaker, create_async_engine

from app.database import Base, TenantSession
from app.models.customer import Customer
from app.models.journal import JournalDocumentType, JournalEntry
from app.models.payment import Payment
from app.models.tax_invoice import TaxInvoice
from app.models.team import Team
from app.models.user import User
from app.schemas.bank_import import BankMatchDocumentRequest
from app.schemas.invoice import InvoiceCreate, InvoiceLineCreate
from app.services.bank_imports import BankImportService
from app.services.chart_of_accounts import ChartOfAccountsSeedService
from app.services.invoices import InvoiceService
from app.services.users import BootstrapService
from f0rge_core.exceptions import ValidationError
from f0rge_db.crud import unit_of_work
from f0rge_db.organisation import tenant_id_ctx


async def test_concurrent_document_match_records_one_payment(second_postgres_url: str) -> None:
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
            actor_id = await setup.scalar(select(User.id))
            assert team_id is not None
            assert actor_id is not None
        token = tenant_id_ctx.set(team_id)
        try:
            async with maker() as setup:
                accounts = ChartOfAccountsSeedService(setup)
                await accounts.seed_if_empty()
                await accounts.ensure_bank_accounts()
                customer = Customer(name="Concurrent Match Fixture")
                async with unit_of_work(setup):
                    setup.add(customer)
                invoice = await InvoiceService(setup).create(
                    InvoiceCreate(
                        customer_id=customer.id,
                        issue_date=date(2026, 9, 1),
                        lines=[
                            InvoiceLineCreate(description="Desk", qty=1, unit_ex_vat=Decimal(1000))
                        ],
                    ),
                    actor_id,
                )
                bank_import = await BankImportService(setup).create_from_csv(
                    "concurrent-match.csv",
                    b"Date,Description,Amount\n2026-09-02,Partial payment,400.00\n",
                )
            line_id = bank_import.lines[0].id
            request = BankMatchDocumentRequest(invoice_id=invoice.id)

            async with maker() as blocker, maker() as first, maker() as second:
                # The document can accept two partial payments. Hold it until both
                # requests are waiting inside PostgreSQL, then let them proceed.
                await blocker.scalar(
                    select(TaxInvoice.id).where(TaxInvoice.id == invoice.id).with_for_update()
                )
                first_pid = await first.scalar(text("SELECT pg_backend_pid()"))
                second_pid = await second.scalar(text("SELECT pg_backend_pid()"))
                tasks = [
                    asyncio.create_task(
                        BankImportService(session).match_document(
                            bank_import.id, line_id, request, actor_id
                        )
                    )
                    for session in (first, second)
                ]
                try:
                    async with asyncio.timeout(10):
                        for pid in (first_pid, second_pid):
                            while not await blocker.scalar(
                                text("SELECT cardinality(pg_blocking_pids(:pid)) > 0"),
                                {"pid": pid},
                            ):
                                await asyncio.sleep(0.01)
                finally:
                    await blocker.rollback()
                    results = await asyncio.wait_for(
                        asyncio.gather(*tasks, return_exceptions=True), 10
                    )

            async with maker() as check:
                payments = (
                    await check.scalars(select(Payment).where(Payment.invoice_id == invoice.id))
                ).all()
                assert len(payments) == 1
                payment = payments[0]
                assert payment.is_reconciled
                assert payment.amount_zar == Decimal("400.00")
                journals = (
                    await check.scalars(
                        select(JournalEntry).where(
                            JournalEntry.document_type == JournalDocumentType.PAYMENT,
                            JournalEntry.document_id == payment.id,
                        )
                    )
                ).all()
                assert len(journals) == 1
                persisted_invoice = await check.get(TaxInvoice, invoice.id)
                assert persisted_invoice is not None
                assert persisted_invoice.amount_paid == Decimal("400.00")
                saved_line = (await BankImportService(check).get(bank_import.id)).lines[0]
                assert saved_line.matched_payment_id == payment.id
                assert [allocation.payment_id for allocation in saved_line.allocations] == [
                    payment.id
                ]
            errors = [result for result in results if isinstance(result, BaseException)]
            assert len(errors) == 1
            with pytest.raises(ValidationError, match="Line is already matched"):
                raise errors[0]
        finally:
            tenant_id_ctx.reset(token)
    finally:
        await engine.dispose()
