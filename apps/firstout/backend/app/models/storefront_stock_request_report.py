from __future__ import annotations

from datetime import datetime

from sqlalchemy import DateTime, UniqueConstraint
from sqlalchemy.dialects.postgresql import JSONB
from sqlalchemy.orm import Mapped, mapped_column

from app.database import Base
from app.models.tenant import TenantOwnedMixin
from f0rge_db.mixins import UUIDPkMixin


class StorefrontStockRequestReport(TenantOwnedMixin, UUIDPkMixin, Base):
    """The shop's latest count of shoppers waiting per SKU; each report replaces it."""

    __tablename__ = "storefront_stock_request_reports"

    received_at: Mapped[datetime] = mapped_column(DateTime(timezone=True), nullable=False)
    # [{"sku_id": str, "waiting": int, "oldest_at": str}]
    items: Mapped[list] = mapped_column(JSONB, nullable=False)

    __table_args__ = (UniqueConstraint("team_id", name="uq_storefront_stock_request_reports_team"),)
