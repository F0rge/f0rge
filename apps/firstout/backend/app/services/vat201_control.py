"""Credit-positive VAT liability. Keep the team's figures independent of who locks it."""

from __future__ import annotations

import datetime
import uuid
from decimal import Decimal

from sqlalchemy import and_, func, select
from sqlalchemy.ext.asyncio import AsyncSession

from app.models.account import Account, AccountType
from app.models.journal import JournalDocumentType as Document
from app.models.journal import JournalEntry, JournalLine, JournalStatus
from app.schemas.bank_import import Vat201Draft, VatControl, VatControlEntry
from app.services.chart_of_accounts import (
    CODE_INVENTORY_CLEARING,
    CODE_STOREFRONT_CLEARING,
    CODE_SUPPLIER_CLEARING,
    CODE_VAT,
)
from app.services.journals import journals_visible_to
from f0rge_db.organisation import tenant_id_ctx

ZERO = Decimal("0.00")


async def reconcile_vat(
    db: AsyncSession, start: datetime.date, end: datetime.date, output: Decimal
) -> tuple[Decimal, VatControl]:
    """Classify whole entries, never memo text or the user-supplied source.

    Sales journals reconcile output, including credit notes. Bank-only transfers
    on a manual journal or payment settle VAT (refunds are negative). A bill
    debit, or a manual/import debit alongside an expense or non-bank asset
    debit, is input. Leave mixed VAT directions and everything else for review.
    """
    team = tenant_id_ctx.get()
    vat = Account.code == CODE_VAT
    bank = Account.is_bank & Account.code.not_in(
        (CODE_INVENTORY_CLEARING, CODE_SUPPLIER_CLEARING, CODE_STOREFRONT_CLEARING)
    )
    purchase = and_(
        JournalLine.debit_zar > 0,
        Account.type.in_((AccountType.EXPENSE, AccountType.ASSET)),
        ~Account.is_bank,
        ~vat,
    )
    ledger = (
        select()
        .select_from(JournalEntry)
        .join(JournalLine, JournalLine.entry_id == JournalEntry.id)
        .join(Account, Account.id == JournalLine.account_id)
        .where(
            JournalEntry.team_id == team,
            JournalLine.team_id == team,
            Account.team_id == team,
            JournalEntry.status != JournalStatus.DRAFT,
        )
    )
    opening = (
        await db.scalar(
            ledger.with_only_columns(
                func.sum(JournalLine.credit_zar - JournalLine.debit_zar)
            ).where(vat, JournalEntry.entry_date < start)
        )
        or ZERO
    )
    entries = (
        await db.execute(
            ledger.with_only_columns(
                JournalEntry.id,
                JournalEntry.journal_number,
                JournalEntry.memo,
                JournalEntry.entry_date,
                JournalEntry.document_type,
                JournalEntry.voided_by_id,
                func.sum(JournalLine.debit_zar).filter(vat).label("debit"),
                func.sum(JournalLine.credit_zar).filter(vat).label("credit"),
                func.bool_and(bank).filter(~vat).label("bank_only"),
                func.bool_or(purchase).label("purchase"),
            )
            .where(JournalEntry.entry_date.between(start, end))
            .group_by(JournalEntry.id)
            .having(func.bool_or(vat))
            .order_by(JournalEntry.entry_date, JournalEntry.created_at, JournalEntry.id)
        )
    ).all()

    # A void posts an exact opposite on the same day. Cancel linked pairs
    # before classifying, otherwise the original would still claim input.
    reversed_by = {e.id: e.voided_by_id for e in entries if e.voided_by_id}
    cancelled = set()
    for original in reversed_by.keys() - set(reversed_by.values()):
        while original in reversed_by:
            reversal = reversed_by[original]
            cancelled.update((original, reversal))
            original = reversed_by.get(reversal)

    purchases, other = [], []
    closing = opening
    sales = settlements = ZERO
    for e in entries:
        movement = e.credit - e.debit
        closing += movement
        if e.id in cancelled:
            continue
        if e.document_type in (Document.INVOICE, Document.CREDIT_NOTE):
            sales += movement
            continue
        if e.document_type in (Document.MANUAL, Document.PAYMENT) and e.bank_only:
            settlements -= movement
            continue
        is_input = (
            e.debit > 0
            and not e.credit
            and (
                e.document_type == Document.BILL
                or (e.document_type == Document.MANUAL and e.purchase)
            )
        )
        entry = VatControlEntry(
            id=e.id,
            number=e.journal_number,
            memo=e.memo,
            date=e.entry_date,
            amount=-movement if is_input else movement,
        )
        (purchases if is_input else other).append(entry)
    input_tax = sum((e.amount for e in purchases), ZERO)
    return input_tax, VatControl(
        opening=opening,
        closing=closing,
        difference=closing - (output - input_tax),
        settlements=settlements,
        sales_difference=sales - output,
        purchases=purchases,
        other=other,
        other_total=sum((e.amount for e in other), ZERO),
    )


async def visible_worksheet(db: AsyncSession, draft: Vat201Draft, viewer: uuid.UUID) -> Vat201Draft:
    """Apply today's journal scope even to a snapshot taken by somebody else."""
    control = draft.control
    if control is None or not (control.purchases or control.other):
        return draft
    scope = await journals_visible_to(db, viewer)
    if scope:
        ids = {e.id for e in control.purchases + control.other}
        visible = set(
            await db.scalars(
                select(JournalEntry.id).where(
                    JournalEntry.team_id == tenant_id_ctx.get(), JournalEntry.id.in_(ids), *scope
                )
            )
        )
        control.restricted = visible != ids
        control.purchases = [e for e in control.purchases if e.id in visible]
        control.other = [e for e in control.other if e.id in visible]
    return draft
