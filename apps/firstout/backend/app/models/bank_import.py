from __future__ import annotations

import datetime
import uuid
from decimal import Decimal
from typing import Optional

from sqlalchemy import CheckConstraint, Date, DateTime, ForeignKey, Integer, Numeric, String
from sqlalchemy.dialects.postgresql import UUID
from sqlalchemy.orm import Mapped, mapped_column, relationship

from app.database import Base
from app.models.tenant import TenantOwnedMixin
from f0rge_db.mixins import TimestampMixin, UUIDPkMixin


class BankImport(TenantOwnedMixin, UUIDPkMixin, TimestampMixin, Base):
    __tablename__ = "bank_imports"
    __table_args__ = (
        CheckConstraint(
            "(closing_balance_zar IS NULL) = (closing_date IS NULL)",
            name="ck_bank_import_closing_balance",
        ),
    )

    filename: Mapped[str] = mapped_column(String(255), nullable=False)
    line_count: Mapped[int] = mapped_column(Integer, nullable=False, default=0)
    closing_balance_zar: Mapped[Decimal | None] = mapped_column(Numeric(14, 2))
    closing_date: Mapped[datetime.date | None] = mapped_column(Date)
    account_id: Mapped[uuid.UUID] = mapped_column(
        UUID(as_uuid=True),
        ForeignKey("accounts.id", ondelete="RESTRICT"),
        nullable=False,
        index=True,
    )

    account: Mapped["Account"] = relationship(lazy="selectin")
    lines: Mapped[list["BankImportLine"]] = relationship(
        back_populates="bank_import",
        cascade="all, delete-orphan",
        order_by="BankImportLine.transaction_date",
    )


class BankImportLine(TenantOwnedMixin, UUIDPkMixin, TimestampMixin, Base):
    __tablename__ = "bank_import_lines"
    __table_args__ = (
        CheckConstraint(
            "excluded_at IS NULL OR (matched_payment_id IS NULL AND matched_journal_id IS NULL)",
            name="ck_bank_import_line_exclusion",
        ),
    )

    import_id: Mapped[uuid.UUID] = mapped_column(
        UUID(as_uuid=True),
        ForeignKey("bank_imports.id", ondelete="CASCADE"),
        nullable=False,
        index=True,
    )
    transaction_date: Mapped[datetime.date] = mapped_column(Date, nullable=False)
    description: Mapped[str] = mapped_column(String(512), nullable=False)
    reference: Mapped[Optional[str]] = mapped_column(String(128), nullable=True)
    amount_zar: Mapped[Decimal] = mapped_column(Numeric(14, 2), nullable=False)
    excluded_at: Mapped[Optional[datetime.datetime]] = mapped_column(DateTime(timezone=True))
    matched_payment_id: Mapped[Optional[uuid.UUID]] = mapped_column(
        UUID(as_uuid=True),
        ForeignKey("payments.id", ondelete="SET NULL"),
        nullable=True,
        index=True,
    )
    matched_journal_id: Mapped[Optional[uuid.UUID]] = mapped_column(
        UUID(as_uuid=True),
        ForeignKey("journal_entries.id", ondelete="SET NULL"),
        nullable=True,
        index=True,
    )

    bank_import: Mapped["BankImport"] = relationship(back_populates="lines")
    matched_payment: Mapped[Optional["Payment"]] = relationship()
    matched_journal: Mapped[Optional["JournalEntry"]] = relationship()
    allocations: Mapped[list["BankImportLineAllocation"]] = relationship(
        back_populates="line",
        cascade="all, delete-orphan",
    )


class BankImportLineAllocation(TenantOwnedMixin, UUIDPkMixin, TimestampMixin, Base):
    """One bank line can pay several invoices or bills. The first payment is also
    stored on the line so existing matched checks keep working.
    """

    __tablename__ = "bank_import_line_allocations"

    line_id: Mapped[uuid.UUID] = mapped_column(
        UUID(as_uuid=True),
        ForeignKey("bank_import_lines.id", ondelete="CASCADE"),
        nullable=False,
        index=True,
    )
    payment_id: Mapped[uuid.UUID] = mapped_column(
        UUID(as_uuid=True),
        ForeignKey("payments.id", ondelete="RESTRICT"),
        nullable=False,
        index=True,
    )
    amount_zar: Mapped[Decimal] = mapped_column(Numeric(14, 2), nullable=False)
    document_number: Mapped[str] = mapped_column(String(128), nullable=False, default="")

    line: Mapped[BankImportLine] = relationship(back_populates="allocations")
    payment: Mapped["Payment"] = relationship()


from app.models.account import Account  # noqa: E402
from app.models.journal import JournalEntry  # noqa: E402
from app.models.payment import Payment  # noqa: E402
