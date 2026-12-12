"""Give each bill line an account and optional input VAT.

Revision ID: 145_bill_line_account_vat
Revises: 144_bill_void

Existing lines become 1300 Inventory with no VAT, which is how they were posted.
"""

from __future__ import annotations

import sqlalchemy as sa
from alembic import op

revision = "145_bill_line_account_vat"
down_revision = "144_bill_void"
branch_labels = None
depends_on = None


def upgrade() -> None:
    op.add_column(
        "bill_lines",
        sa.Column("account_code", sa.String(16), nullable=False, server_default=sa.text("'1300'")),
    )
    op.add_column("bill_lines", sa.Column("vat_rate", sa.Numeric(6, 4), nullable=True))
    op.add_column(
        "bill_lines",
        sa.Column("amount_vat", sa.Numeric(14, 2), nullable=False, server_default=sa.text("0")),
    )


def downgrade() -> None:
    op.drop_column("bill_lines", "amount_vat")
    op.drop_column("bill_lines", "vat_rate")
    op.drop_column("bill_lines", "account_code")
