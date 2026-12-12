"""One set of signed sales for the VAT worksheet, lock, drill-down and notices."""

from __future__ import annotations

import datetime
import uuid
from decimal import Decimal

from sqlalchemy import Uuid, case, cast, func, literal, select, union_all
from sqlalchemy.ext.asyncio import AsyncSession
from sqlalchemy.orm import aliased

from app.models.credit_note import CreditNote
from app.models.customer import Customer
from app.models.tax_invoice import TaxInvoice
from app.models.vat201_period import Vat201Period as Period
from app.models.vat201_period import Vat201PeriodStatus as Status
from app.schemas.bank_import import LateVatDocument, VatDocument
from f0rge_db.organisation import tenant_id_ctx


def _documents():
    team = tenant_id_ctx.get()
    invoices = (
        select(
            TaxInvoice.id,
            TaxInvoice.invoice_number.label("number"),
            literal(False).label("credit"),
            Customer.name.label("party"),
            TaxInvoice.issue_date.label("date"),
            TaxInvoice.subtotal_ex_vat.label("amount_ex"),
            TaxInvoice.vat_amount.label("vat"),
            TaxInvoice.vat_rate,
            TaxInvoice.created_at,
        )
        .join(Customer, Customer.id == TaxInvoice.customer_id)
        .where(TaxInvoice.team_id == team, Customer.team_id == team, ~TaxInvoice.is_archive)
    )
    credits = (
        select(
            CreditNote.id,
            CreditNote.credit_note_number,
            literal(True),
            Customer.name,
            CreditNote.issue_date,
            -CreditNote.subtotal_ex_vat,
            -CreditNote.vat_amount,
            CreditNote.vat_rate,
            CreditNote.created_at,
        )
        .select_from(CreditNote)
        .join(TaxInvoice, TaxInvoice.id == CreditNote.invoice_id)
        .join(Customer, Customer.id == TaxInvoice.customer_id)
        .where(CreditNote.team_id == team, TaxInvoice.team_id == team, Customer.team_id == team)
    )
    documents = union_all(invoices, credits).subquery()
    zero_rated = documents.c.vat_rate == 0
    former_rate = documents.c.vat_rate == Decimal("0.14")
    return select(
        documents,
        case((zero_rated, "2"), (~documents.c.credit & ~former_rate, "1")).label("supply_field"),
        case(
            (zero_rated, None),
            (documents.c.credit, "18"),
            (former_rate, "12"),
            else_="4",
        ).label("tax_field"),
    ).subquery()


def _filed_ids():
    # Only current locks claim documents. Reopening releases that snapshot's
    # claims. A later locked return still owns anything it carried from here.
    ids = (
        select(func.jsonb_array_elements_text(Period.snapshot_json["document_ids"]).label("id"))
        .where(Period.team_id == tenant_id_ctx.get(), Period.status == Status.LOCKED)
        .subquery()
    )
    return select(cast(ids.c.id, Uuid))


async def pending_sales(
    db: AsyncSession, target_id: uuid.UUID | None = None
) -> list[LateVatDocument]:
    """New locks have exact membership. For a legacy lock we only know its UTC cutoff."""
    team = tenant_id_ctx.get()
    docs = _documents()
    later = aliased(Period)
    target = (
        select(later.id)
        .where(
            later.team_id == team,
            later.status != Status.LOCKED,
            later.period_from > Period.period_to,
        )
        .order_by(later.period_from)
        .limit(1)
        .correlate(Period)
        .scalar_subquery()
    )
    query = (
        select(
            docs,
            Period.id.label("source_id"),
            Period.period_from.label("source_from"),
            Period.period_to.label("source_to"),
            target.label("target_id"),
        )
        .join(Period, docs.c.date.between(Period.period_from, Period.period_to))
        .where(
            Period.team_id == team,
            Period.status == Status.LOCKED,
            Period.snapshot_json["document_ids"].is_not(None)
            | (docs.c.created_at > Period.locked_at),
            docs.c.id.not_in(_filed_ids()),
        )
        .order_by(docs.c.date, docs.c.number, docs.c.id)
    )
    if target_id is not None:
        query = query.where(target == target_id)
    return [LateVatDocument.model_validate(row) for row in (await db.execute(query)).mappings()]


async def worksheet_sales(
    db: AsyncSession, start: datetime.date, end: datetime.date
) -> tuple[list[VatDocument], list[LateVatDocument], Decimal]:
    """A date preview stays live. Only an exact open return can receive late items."""
    target = await db.scalar(
        select(Period.id).where(
            Period.team_id == tenant_id_ctx.get(),
            Period.period_from == start,
            Period.period_to == end,
            Period.status != Status.LOCKED,
        )
    )
    docs = _documents()
    claimed = docs.c.id.in_(_filed_ids()) if target else literal(False)
    rows = await db.execute(
        select(docs, claimed.label("claimed"))
        .where(docs.c.date.between(start, end))
        .order_by(docs.c.date, docs.c.number, docs.c.id)
    )
    current = []
    carried_out = Decimal("0.00")
    for row in rows.mappings():
        if row["claimed"]:
            carried_out += row["vat"]
        else:
            current.append(VatDocument.model_validate(row))
    late = await pending_sales(db, target) if target else []
    # VAT carried in is already in opening 2200. VAT carried out is in
    # this period's ledger, but belongs to a later locked return.
    timing = carried_out - sum(d.vat for d in late)
    return current, late, timing.quantize(Decimal("0.01"))
