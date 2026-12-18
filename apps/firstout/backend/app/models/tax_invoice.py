from __future__ import annotations

import datetime
import uuid
from decimal import Decimal
from typing import Optional, TypedDict

from sqlalchemy import (
    Boolean,
    Date,
    DateTime,
    Enum,
    ForeignKey,
    ForeignKeyConstraint,
    Index,
    Integer,
    Numeric,
    String,
    Text,
    UniqueConstraint,
    event,
    func,
    select,
    text,
)
from sqlalchemy.dialects.postgresql import JSONB, UUID
from sqlalchemy.ext.hybrid import hybrid_property
from sqlalchemy.orm import Mapped, mapped_column, relationship
from sqlalchemy.sql import ColumnElement

from app.database import Base
from app.models.tenant import TenantOwnedMixin
from app.services.settlement import SettlementStatus, cents, invoice_settlement_status
from f0rge_db.mixins import TimestampMixin, UUIDPkMixin


class TaxInvoice(TenantOwnedMixin, UUIDPkMixin, TimestampMixin, Base):
    __tablename__ = "tax_invoices"

    invoice_number: Mapped[str] = mapped_column(String(32), nullable=False)
    customer_id: Mapped[uuid.UUID] = mapped_column(
        UUID(as_uuid=True),
        ForeignKey("customers.id", ondelete="RESTRICT"),
        nullable=False,
        index=True,
    )
    issue_date: Mapped[datetime.date] = mapped_column(Date, nullable=False)
    due_date: Mapped[Optional[datetime.date]] = mapped_column(Date, nullable=True)
    subtotal_ex_vat: Mapped[Decimal] = mapped_column(Numeric(14, 2), nullable=False)
    vat_amount: Mapped[Decimal] = mapped_column(Numeric(16, 4), nullable=False)
    total_inc_vat: Mapped[Decimal] = mapped_column(Numeric(16, 4), nullable=False)
    # The VAT rate the amounts above were computed at (0.15 is 15%), kept for reprints,
    # credit notes and conversions (Firstout ADR 0003). Every writer sets it; the
    # database default only lets the previous release insert during a deploy (P-020).
    vat_rate: Mapped[Decimal] = mapped_column(Numeric(5, 4), nullable=False)
    amount_paid: Mapped[Decimal] = mapped_column(Numeric(14, 2), nullable=False, default=0)
    # Running total of credit notes against this invoice, kept like amount_paid.
    amount_credited: Mapped[Decimal] = mapped_column(
        Numeric(14, 2), nullable=False, default=0, server_default=text("0")
    )
    payment_status: Mapped[SettlementStatus] = mapped_column(
        Enum(
            SettlementStatus,
            name="invoice_payment_status",
            native_enum=False,
            length=32,
            values_callable=lambda members: [member.value for member in members],
        ),
        nullable=False,
        default=SettlementStatus.UNPAID,
        server_default=SettlementStatus.UNPAID.value,
    )
    prices_include_vat: Mapped[bool] = mapped_column(
        Boolean,
        nullable=False,
        default=True,
        server_default=text("true"),
    )
    is_archive: Mapped[bool] = mapped_column(
        Boolean, nullable=False, default=False, server_default=text("false")
    )
    # Issued unpaid to go on the customer's statement; reads "On statement" until a payment.
    on_account: Mapped[bool] = mapped_column(
        Boolean, nullable=False, default=False, server_default=text("false")
    )
    # Printed on the tax invoice the customer receives.
    note_printed: Mapped[Optional[str]] = mapped_column(Text, nullable=True)
    # Staff only; never printed.
    note_internal: Mapped[Optional[str]] = mapped_column(Text, nullable=True)
    # The colleague credited with the sale (commission).
    sales_staff_id: Mapped[Optional[uuid.UUID]] = mapped_column(UUID(as_uuid=True))
    # "till" or "manual". Cin7 imports are told apart by is_archive, not by this.
    source: Mapped[str] = mapped_column(
        String(16), nullable=False, default="manual", server_default="manual"
    )
    # Staff archiving only hides the invoice from the default list; it stays in the books.
    archived_at: Mapped[Optional[datetime.datetime]] = mapped_column(
        DateTime(timezone=True), nullable=True
    )
    archived_by_id: Mapped[Optional[uuid.UUID]] = mapped_column(
        UUID(as_uuid=True),
        ForeignKey("users.id", ondelete="SET NULL", name="fk_tax_invoices_archived_by_id_users"),
        nullable=True,
    )
    cin7_source_payload: Mapped[Optional[dict[str, object]]] = mapped_column(
        JSONB(none_as_null=True), nullable=True
    )

    customer: Mapped["Customer"] = relationship()
    lines: Mapped[list["InvoiceLine"]] = relationship(
        back_populates="invoice",
        cascade="all, delete-orphan",
        order_by="InvoiceLine.sort_order",
    )
    credit_note: Mapped[Optional["CreditNote"]] = relationship(  # noqa: F821
        "CreditNote",
        back_populates="invoice",
        uselist=False,
    )

    @hybrid_property
    def balance(self) -> Decimal:
        """Left to collect after payments and credit notes, in cents; negative when in credit.

        Rounded because ``total_inc_vat`` keeps four decimals: a 0.0049 residue must not
        read as owing (``balance > 0``) in SQL or Python.
        """
        return cents(
            (self.total_inc_vat or Decimal(0))
            - (self.amount_paid or Decimal(0))
            - (self.amount_credited or Decimal(0))
        )

    @balance.inplace.expression
    @classmethod
    def _balance_expression(cls) -> ColumnElement[Decimal]:
        # round(numeric, 2) rounds half away from zero, like cents().
        return func.round(cls.total_inc_vat - cls.amount_paid - cls.amount_credited, 2)

    __table_args__ = (
        UniqueConstraint("invoice_number", name="uq_tax_invoices_invoice_number"),
        # Target of tenant FKs; existing databases carry it as 080's tenant_ref_* key.
        UniqueConstraint("team_id", "id", name="uq_tax_invoices_team_id_id"),
        ForeignKeyConstraint(
            ["team_id", "sales_staff_id"],
            ["sales_staff.team_id", "sales_staff.id"],
            name="fk_tax_invoices_sales_staff_tenant",
            ondelete="RESTRICT",
        ),
        Index("ix_tax_invoices_sales_staff", "team_id", "sales_staff_id"),
        Index("ix_tax_invoices_team_issue_date", "team_id", "issue_date"),
    )


class KitComponentWithdrawal(TypedDict):
    sku_id: str
    location_id: str
    qty: int
    unit_cost_zar: str
    total_zar: str


class KitFulfillment(TypedDict):
    pick_id: Optional[str]
    cogs_account_code: str
    components: list[KitComponentWithdrawal]


class InvoiceLine(TenantOwnedMixin, UUIDPkMixin, Base):
    __tablename__ = "invoice_lines"

    invoice_id: Mapped[uuid.UUID] = mapped_column(
        UUID(as_uuid=True),
        ForeignKey("tax_invoices.id", ondelete="CASCADE"),
        nullable=False,
        index=True,
    )
    description: Mapped[str] = mapped_column(String(512), nullable=False)
    qty: Mapped[int] = mapped_column(Integer, nullable=False)
    unit_ex_vat: Mapped[Decimal] = mapped_column(Numeric(14, 2), nullable=False)
    # Line discount % (Firstout ADR 0001). NULL on lines stored before 112: unit is net.
    discount_percent: Mapped[Optional[Decimal]] = mapped_column(Numeric(5, 2), nullable=True)
    ex_vat: Mapped[Decimal] = mapped_column(Numeric(14, 2), nullable=False)
    inc_vat: Mapped[Decimal] = mapped_column(Numeric(16, 4), nullable=False)
    vat_amount: Mapped[Decimal] = mapped_column(Numeric(16, 4), nullable=False)
    sort_order: Mapped[int] = mapped_column(Integer, nullable=False, default=0)
    sku_id: Mapped[Optional[uuid.UUID]] = mapped_column(
        UUID(as_uuid=True),
        ForeignKey("skus.id", ondelete="RESTRICT"),
        nullable=True,
    )
    price_warning: Mapped[Optional[str]] = mapped_column(Text, nullable=True)
    # Unit cost of goods the sale booked for this line, so a return restocks at that cost.
    # None when no single cost applies (kits, part-picked lines, books invoices, older sales).
    unit_cost_zar: Mapped[Optional[Decimal]] = mapped_column(Numeric(18, 4), nullable=True)
    # Historical withdrawals for a virtual kit. NULL when no provenance was recorded.
    kit_fulfillment: Mapped[Optional[KitFulfillment]] = mapped_column(
        JSONB(none_as_null=True), nullable=True
    )
    # Snapshot from the till sale. Later catalogue changes do not determine restock eligibility.
    till_no_stock_required: Mapped[bool] = mapped_column(
        Boolean, nullable=False, default=False, server_default=text("false")
    )
    # Snapshot of the SKU's flag at sale time, so later SKU edits leave past commission alone.
    exclude_from_commission: Mapped[bool] = mapped_column(
        Boolean, nullable=False, default=False, server_default=text("false")
    )

    invoice: Mapped[TaxInvoice] = relationship(back_populates="lines")


@event.listens_for(InvoiceLine, "before_insert")
def _snapshot_commission_exclusion(_mapper, connection, target: InvoiceLine) -> None:
    """Every invoice path (till, manual, laybys, orders) snapshots the SKU flag here."""
    # ponytail: one PK lookup per SKU line; batch it if bulk invoice imports ever matter.
    if target.sku_id is None:
        return
    from app.models.sku import Sku

    target.exclude_from_commission = bool(
        connection.scalar(select(Sku.exclude_from_commission).where(Sku.id == target.sku_id))
    )


@event.listens_for(TaxInvoice, "before_insert")
@event.listens_for(TaxInvoice, "before_update")
def _sync_invoice_payment_status(_mapper, _connection, target: TaxInvoice) -> None:
    target.payment_status = invoice_settlement_status(
        target.amount_paid, target.amount_credited, target.total_inc_vat
    )


from app.models.customer import Customer  # noqa: E402
