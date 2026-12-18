from __future__ import annotations

import datetime
import enum
import uuid
from decimal import Decimal
from typing import Optional

from sqlalchemy import (
    CheckConstraint,
    Date,
    DateTime,
    Enum,
    ForeignKey,
    ForeignKeyConstraint,
    Index,
    Numeric,
    String,
    Text,
    UniqueConstraint,
)
from sqlalchemy.dialects.postgresql import UUID
from sqlalchemy.orm import Mapped, mapped_column, relationship

from app.database import Base
from app.models.tenant import TenantOwnedMixin
from f0rge_db.mixins import TimestampMixin, UUIDPkMixin


class PaymentDirection(str, enum.Enum):
    IN = "in"
    OUT = "out"


class Payment(TenantOwnedMixin, UUIDPkMixin, TimestampMixin, Base):
    __tablename__ = "payments"

    payment_number: Mapped[str] = mapped_column(String(32), nullable=False)
    direction: Mapped[PaymentDirection] = mapped_column(
        Enum(
            PaymentDirection,
            name="payment_direction",
            native_enum=False,
            length=8,
            values_callable=lambda members: [member.value for member in members],
        ),
        nullable=False,
    )
    invoice_id: Mapped[Optional[uuid.UUID]] = mapped_column(
        UUID(as_uuid=True),
        ForeignKey("tax_invoices.id", ondelete="RESTRICT"),
        nullable=True,
        index=True,
    )
    bill_id: Mapped[Optional[uuid.UUID]] = mapped_column(
        UUID(as_uuid=True),
        ForeignKey("bills.id", ondelete="RESTRICT"),
        nullable=True,
        index=True,
    )
    customer_id: Mapped[Optional[uuid.UUID]] = mapped_column(UUID(as_uuid=True), index=True)
    supplier_id: Mapped[Optional[uuid.UUID]] = mapped_column(UUID(as_uuid=True), index=True)
    bank_account_code: Mapped[Optional[str]] = mapped_column(String(16), nullable=True)
    amount: Mapped[Decimal] = mapped_column(Numeric(14, 2), nullable=False)
    currency: Mapped[str] = mapped_column(String(8), nullable=False)
    fx_to_zar: Mapped[Decimal] = mapped_column(Numeric(14, 6), nullable=False, default=1)
    amount_zar: Mapped[Decimal] = mapped_column(Numeric(14, 2), nullable=False)
    fx_gain_loss_zar: Mapped[Decimal] = mapped_column(Numeric(14, 2), nullable=False, default=0)
    paid_on: Mapped[datetime.date] = mapped_column(Date, nullable=False)
    tender: Mapped[Optional[str]] = mapped_column(String(8), nullable=True)
    is_reconciled: Mapped[bool] = mapped_column(nullable=False, default=False)
    reconciled_at: Mapped[Optional[datetime.datetime]] = mapped_column(nullable=True)
    reference: Mapped[Optional[str]] = mapped_column(Text, nullable=True)
    voided_at: Mapped[Optional[datetime.datetime]] = mapped_column(
        DateTime(timezone=True), nullable=True
    )
    voided_by_id: Mapped[Optional[uuid.UUID]] = mapped_column(
        UUID(as_uuid=True),
        ForeignKey("users.id", ondelete="SET NULL"),
        nullable=True,
    )
    void_reason: Mapped[Optional[str]] = mapped_column(Text, nullable=True)

    invoice: Mapped[Optional["TaxInvoice"]] = relationship()
    bill: Mapped[Optional["Bill"]] = relationship()

    customer: Mapped[Optional["Customer"]] = relationship(
        foreign_keys=[customer_id],
        primaryjoin="and_(Payment.customer_id == Customer.id, Payment.team_id == Customer.team_id)",
        viewonly=True,
    )
    supplier: Mapped[Optional["Supplier"]] = relationship(
        foreign_keys=[supplier_id],
        primaryjoin="and_(Payment.supplier_id == Supplier.id, Payment.team_id == Supplier.team_id)",
        viewonly=True,
    )
    allocations: Mapped[list[PaymentAllocation]] = relationship(
        foreign_keys="PaymentAllocation.payment_id",
        primaryjoin="and_(Payment.id == PaymentAllocation.payment_id, "
        "Payment.team_id == PaymentAllocation.team_id)",
        order_by="PaymentAllocation.id",
        cascade="all, delete-orphan",
    )

    @property
    def amount_on_account(self) -> Decimal:
        if self.customer_id is None or self.voided_at is not None:
            return Decimal(0)
        return self.amount - sum(
            (row.amount for row in self.allocations if row.reversed_at is None), Decimal(0)
        )

    __table_args__ = (
        UniqueConstraint("team_id", "id", name="uq_payments_team_id_id"),
        ForeignKeyConstraint(
            ["team_id", "customer_id"],
            ["customers.team_id", "customers.id"],
            name="fk_payments_customer_tenant",
        ),
        ForeignKeyConstraint(
            ["team_id", "supplier_id"],
            ["suppliers.team_id", "suppliers.id"],
            name="fk_payments_supplier_tenant",
        ),
        Index("ix_payments_team_paid_on", "team_id", "paid_on"),
        UniqueConstraint("payment_number", name="uq_payments_payment_number"),
        CheckConstraint(
            "(direction = 'in' AND bill_id IS NULL AND supplier_id IS NULL "
            "AND (invoice_id IS NULL) <> (customer_id IS NULL)) OR "
            "(direction = 'out' AND invoice_id IS NULL AND customer_id IS NULL "
            "AND (bill_id IS NULL) <> (supplier_id IS NULL))",
            name="ck_payments_direction_target",
        ),
    )


class PaymentAllocation(TenantOwnedMixin, UUIDPkMixin, Base):
    __tablename__ = "payment_allocations"

    payment_id: Mapped[uuid.UUID] = mapped_column(UUID(as_uuid=True), index=True)
    invoice_id: Mapped[Optional[uuid.UUID]] = mapped_column(UUID(as_uuid=True), index=True)
    bill_id: Mapped[Optional[uuid.UUID]] = mapped_column(UUID(as_uuid=True), index=True)
    amount: Mapped[Decimal] = mapped_column(Numeric(14, 2))
    amount_zar: Mapped[Decimal] = mapped_column(Numeric(14, 2))
    cleared_zar: Mapped[Decimal] = mapped_column(Numeric(14, 2))
    applied_on: Mapped[Optional[datetime.date]] = mapped_column(Date)
    reversed_at: Mapped[Optional[datetime.datetime]] = mapped_column(DateTime(timezone=True))

    invoice: Mapped[Optional["TaxInvoice"]] = relationship(
        foreign_keys=[invoice_id],
        primaryjoin="and_(PaymentAllocation.invoice_id == TaxInvoice.id, "
        "PaymentAllocation.team_id == TaxInvoice.team_id)",
        viewonly=True,
    )
    bill: Mapped[Optional["Bill"]] = relationship(
        foreign_keys=[bill_id],
        primaryjoin="and_(PaymentAllocation.bill_id == Bill.id, "
        "PaymentAllocation.team_id == Bill.team_id)",
        viewonly=True,
    )

    __table_args__ = (
        ForeignKeyConstraint(
            ["team_id", "payment_id"],
            ["payments.team_id", "payments.id"],
            name="fk_payment_allocations_payment_tenant",
        ),
        ForeignKeyConstraint(
            ["team_id", "invoice_id"],
            ["tax_invoices.team_id", "tax_invoices.id"],
            name="fk_payment_allocations_invoice_tenant",
        ),
        ForeignKeyConstraint(
            ["team_id", "bill_id"],
            ["bills.team_id", "bills.id"],
            name="fk_payment_allocations_bill_tenant",
        ),
        CheckConstraint(
            "(invoice_id IS NULL) <> (bill_id IS NULL)",
            name="ck_payment_allocations_document",
        ),
        CheckConstraint(
            "amount > 0 AND amount_zar >= 0 AND cleared_zar > 0",
            name="ck_payment_allocations_amount",
        ),
    )


from app.models.bill import Bill  # noqa: E402
from app.models.customer import Customer  # noqa: E402
from app.models.supplier import Supplier  # noqa: E402
from app.models.tax_invoice import TaxInvoice  # noqa: E402
