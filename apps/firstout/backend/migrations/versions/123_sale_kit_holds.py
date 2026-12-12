"""Save the exact stock taken for held kit lines.

Revision ID: 123_sale_kit_holds
Revises: 122_invoice_kit_fulfillment
"""

from __future__ import annotations

import sqlalchemy as sa
from alembic import op
from sqlalchemy.dialects.postgresql import JSONB

revision = "123_sale_kit_holds"
down_revision = "122_invoice_kit_fulfillment"
branch_labels = None
depends_on = None


def upgrade() -> None:
    for table in ("layby_lines", "sales_order_lines"):
        op.add_column(table, sa.Column("kit_hold", JSONB(), nullable=True))


def downgrade() -> None:
    for table in ("layby_lines", "sales_order_lines"):
        op.drop_column(table, "kit_hold")
