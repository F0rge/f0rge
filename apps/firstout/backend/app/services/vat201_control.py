"""Credit-positive VAT liability. Keep the team's figures independent of who locks it."""

from __future__ import annotations

import datetime
import uuid
from decimal import Decimal

from sqlalchemy import and_, case, cast, func, literal, select
from sqlalchemy.dialects.postgresql import JSONPATH
from sqlalchemy.ext.asyncio import AsyncSession
from sqlalchemy.orm import aliased

from app.models.account import Account, AccountType
from app.models.books_event import BooksDocumentType, BooksEvent, BooksEventAction
from app.models.journal import JournalDocumentType as Document
from app.models.journal import JournalEntry, JournalLine, JournalStatus
from app.models.vat201_period import Vat201Period
from app.schemas.bank_import import LateVatPurchase, Vat201Draft, VatControl, VatControlEntry
from app.services.chart_of_accounts import (
    CODE_INVENTORY_CLEARING,
    CODE_STOREFRONT_CLEARING,
    CODE_SUPPLIER_CLEARING,
    CODE_VAT,
)
from app.services.journals import journals_visible_to
from app.services.vat201_late import filed_ids, locked_sources
from f0rge_db.organisation import tenant_id_ctx

ZERO = Decimal("0.00")


def _ledger():
    team = tenant_id_ctx.get()
    return (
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


def _entries():
    """Only whole entries qualify, never memo text or the user-supplied source.

    A bill debit, or a manual/import debit alongside an expense or non-bank
    asset debit, is input. A linked void inherits the original classification.
    Sales and bank-only settlements reconcile separately. Leave mixed VAT
    directions and everything else for review.
    """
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
    debit = func.sum(JournalLine.debit_zar).filter(vat)
    credit = func.sum(JournalLine.credit_zar).filter(vat)
    is_input = and_(
        debit > 0,
        credit == 0,
        (JournalEntry.document_type == Document.BILL)
        | ((JournalEntry.document_type == Document.MANUAL) & func.bool_or(purchase)),
    )
    return (
        _ledger()
        .with_only_columns(
            JournalEntry.id,
            JournalEntry.journal_number.label("number"),
            JournalEntry.memo,
            JournalEntry.entry_date.label("date"),
            JournalEntry.created_at,
            JournalEntry.document_type,
            JournalEntry.document_id,
            JournalEntry.voided_by_id,
            (debit - credit).label("amount"),
            func.bool_and(bank).filter(~vat).label("bank_only"),
            is_input.label("is_input"),
        )
        .group_by(JournalEntry.id)
        .having(func.bool_or(vat))
    )


def _filed_purchases():
    # VT1 stored the purchases it claimed. New locks also remember the IDs
    # of the paired entries that netted to zero, and everything carried in.
    control = Vat201Period.snapshot_json["control"]
    return filed_ids(
        func.coalesce(
            control["purchase_ids"],
            func.jsonb_path_query_array(control["purchases"], cast("$[*].id", JSONPATH)),
        )
    )


def _posting_time(entry, reversal=False):
    # A draft can be created before the lock and posted afterwards. Void events
    # belong to the original document, not the reversing journal.
    bill = entry.document_type == Document.BILL
    # Bills created approved have just a creation event. Approval of a
    # saved bill and posting a draft journal have an explicit posting event.
    action = (
        BooksEvent.action == BooksEventAction.VOIDED
        if reversal
        else (BooksEvent.action == BooksEventAction.POSTED)
        | (bill & (BooksEvent.action == BooksEventAction.CREATED))
    )
    return (
        select(func.max(BooksEvent.created_at))
        .where(
            BooksEvent.team_id == tenant_id_ctx.get(),
            BooksEvent.document_id == entry.document_id,
            BooksEvent.document_type
            == case((bill, BooksDocumentType.BILL.value), else_=BooksDocumentType.JOURNAL.value),
            action,
        )
        .scalar_subquery()
    )


async def pending_purchases(
    db: AsyncSession, target_id: uuid.UUID | None = None
) -> list[LateVatPurchase]:
    """Test each side of a void separately: an earlier lock may own just one."""
    sources = locked_sources(target_id)
    claimed = _filed_purchases().cte()
    reversal = aliased(JournalEntry)
    parent = aliased(JournalEntry)
    team = tenant_id_ctx.get()
    # Exclude mirrors from classification, even if a reversed adjustment
    # happens to look like a purchase. Only its original can qualify.
    entries = (
        _entries()
        .join(sources, JournalEntry.entry_date.between(sources.c.source_from, sources.c.source_to))
        .add_columns(*sources.c)
        .group_by(*sources.c)
        .where(
            JournalEntry.document_type.in_((Document.BILL, Document.MANUAL)),
            ~select(parent.id)
            .where(parent.team_id == team, parent.voided_by_id == JournalEntry.id)
            .exists(),
            JournalEntry.id.not_in(select(claimed))
            | JournalEntry.voided_by_id.not_in(select(claimed)),
        )
        .subquery()
    )
    e = entries.c
    posted = func.coalesce(_posting_time(e), e.created_at)
    voided = func.coalesce(_posting_time(e, reversal=True), reversal.created_at)
    query = (
        select(
            entries,
            e.id.in_(select(claimed)).label("claimed"),
            reversal.id.in_(select(claimed)).label("void_claimed"),
            reversal.journal_number.label("void_number"),
            reversal.memo.label("void_memo"),
            case((~e.has_purchases, posted > e.locked_at), else_=True).label("late"),
            case((~e.has_all_postings, voided > e.locked_at), else_=True).label("late_void"),
        )
        .outerjoin(reversal, and_(reversal.team_id == team, reversal.id == e.voided_by_id))
        .where(e.is_input)
        .order_by(e.date, e.created_at, e.id)
    )
    result = []
    for row in (await db.execute(query)).mappings():
        item = LateVatPurchase.model_validate(row)
        # A VT1 lock omitted pairs already cancelled at lock time. If it did
        # claim the debit, the missing reversal is late regardless of its clock.
        paired_before_lock = row["has_purchases"] and row["voided_by_id"] and not row["late_void"]
        if not row["claimed"] and row["late"] and not paired_before_lock:
            result.append(item)
        if (
            row["voided_by_id"]
            and not row["void_claimed"]
            and (row["late_void"] or (row["has_purchases"] and row["claimed"]))
        ):
            result.append(
                item.model_copy(
                    update={
                        "id": row["voided_by_id"],
                        "number": row["void_number"],
                        "memo": row["void_memo"],
                        "amount": -item.amount,
                    }
                )
            )
    return result


async def reconcile_vat(
    db: AsyncSession,
    start: datetime.date,
    end: datetime.date,
    output: Decimal,
    target: uuid.UUID | None,
) -> tuple[Decimal, VatControl]:
    opening = (
        await db.scalar(
            _ledger()
            .with_only_columns(func.sum(JournalLine.credit_zar - JournalLine.debit_zar))
            .where(Account.code == CODE_VAT, JournalEntry.entry_date < start)
        )
        or ZERO
    )
    claimed = JournalEntry.id.in_(_filed_purchases()) if target else literal(False)
    entries = (
        await db.execute(
            _entries()
            .add_columns(claimed.label("claimed"))
            .where(JournalEntry.entry_date.between(start, end))
            .order_by(JournalEntry.entry_date, JournalEntry.created_at, JournalEntry.id)
        )
    ).all()

    # Cancel only pairs belonging to this return together. If another lock
    # claimed one half, the other still changes input on the reopened return.
    by_id = {e.id: e for e in entries}
    # Older data can contain a reversed reversal. Pair neighbours once,
    # leaving a possible unpaired final entry to be classified on its own.
    reversed_by = {e.id: e.voided_by_id for e in entries if e.voided_by_id}
    pairs = {}
    for first in reversed_by.keys() - set(reversed_by.values()):
        while first in reversed_by:
            second = reversed_by[first]
            pairs[first] = pairs[second] = by_id[first]
            first = reversed_by.get(second)
    purchases, other, purchase_ids = [], [], []
    closing = opening
    sales = settlements = carried_out = ZERO
    for e in entries:
        closing -= e.amount
        original = pairs.get(e.id, e)
        if original.is_input:
            if e.claimed:
                carried_out += e.amount
                continue
            purchase_ids.append(e.id)
            if (
                original.voided_by_id
                and not original.claimed
                and not by_id[original.voided_by_id].claimed
            ):
                continue
            purchases.append(VatControlEntry.model_validate(e._mapping))
        elif original.voided_by_id:
            continue
        elif e.document_type in (Document.INVOICE, Document.CREDIT_NOTE):
            sales -= e.amount
        elif e.document_type in (Document.MANUAL, Document.PAYMENT) and e.bank_only:
            settlements += e.amount
        else:
            other.append(
                VatControlEntry(
                    id=e.id, number=e.number, memo=e.memo, date=e.date, amount=-e.amount
                )
            )

    late = await pending_purchases(db, target) if target else []
    late_input = sum((e.amount for e in late), ZERO)
    input_tax = sum((e.amount for e in purchases), late_input)
    return input_tax, VatControl(
        opening=opening,
        closing=closing,
        difference=closing - (output - input_tax),
        settlements=settlements,
        sales_difference=sales - output,
        timing=late_input - carried_out,
        purchases=purchases,
        late_purchases=late,
        purchase_ids=purchase_ids + [e.id for e in late],
        other=other,
        other_total=sum((e.amount for e in other), ZERO),
    )


async def _hidden_entries(
    db: AsyncSession, viewer: uuid.UUID, entries: list[VatControlEntry]
) -> set[uuid.UUID]:
    if not entries:
        return set()
    scope = await journals_visible_to(db, viewer)
    if not scope:
        return set()
    ids = {e.id for e in entries}
    visible = await db.scalars(
        select(JournalEntry.id).where(
            JournalEntry.team_id == tenant_id_ctx.get(), JournalEntry.id.in_(ids), *scope
        )
    )
    return ids.difference(visible)


async def visible_pending_purchases(db: AsyncSession, viewer: uuid.UUID) -> list[LateVatPurchase]:
    entries = await pending_purchases(db)
    hidden = await _hidden_entries(db, viewer, entries)
    return [e for e in entries if e.id not in hidden]


async def visible_worksheet(db: AsyncSession, draft: Vat201Draft, viewer: uuid.UUID) -> Vat201Draft:
    """Apply today's journal scope even to a snapshot taken by somebody else."""
    control = draft.control
    if control:
        hidden = await _hidden_entries(
            db, viewer, [*control.purchases, *control.late_purchases, *control.other]
        )
        if hidden:
            control.restricted = True
            control.purchases = [e for e in control.purchases if e.id not in hidden]
            control.late_purchases = [e for e in control.late_purchases if e.id not in hidden]
            control.other = [e for e in control.other if e.id not in hidden]
    return draft
