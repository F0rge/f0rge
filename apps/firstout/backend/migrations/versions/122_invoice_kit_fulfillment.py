"""Store the component withdrawals and COGS posted for a sold kit.

Revision ID: 122_invoice_kit_fulfillment
Revises: 121_invoice_amount_credited

The previous release can still insert lines. Historical sales have no snapshot.
"""

from __future__ import annotations

import sqlalchemy as sa
from alembic import op
from sqlalchemy.dialects.postgresql import JSONB

revision = "122_invoice_kit_fulfillment"
down_revision = "121_invoice_amount_credited"
branch_labels = None
depends_on = None


def upgrade() -> None:
    op.add_column("invoice_lines", sa.Column("kit_fulfillment", JSONB(), nullable=True))


def downgrade() -> None:
    op.drop_column("invoice_lines", "kit_fulfillment")
