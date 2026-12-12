"""Store the end date and track which schedules have issued invoices."""

from __future__ import annotations

import sqlalchemy as sa
from alembic import op

revision = "152_repeating_invoice_end"
down_revision = "151_payment_allocations"
branch_labels = None
depends_on = None


def upgrade() -> None:
    op.add_column("repeating_invoices", sa.Column("end_date", sa.Date()))
    # Existing runs left no relation between an issued invoice and its schedule.
    # Only schedules created by the upgraded app start with a known false value.
    op.add_column("repeating_invoices", sa.Column("has_issued", sa.Boolean()))


def downgrade() -> None:
    op.drop_column("repeating_invoices", "has_issued")
    op.drop_column("repeating_invoices", "end_date")
