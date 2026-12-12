"""Let an archived bill that was never approved free its supplier reference.

Revision ID: 143_bill_draft_ref_index
Revises: 136_bank_statement_balance

Downgrade restores the stricter index; it fails if a freed reference was reused meanwhile.
"""

from __future__ import annotations

import sqlalchemy as sa
from alembic import op

revision = "143_bill_draft_ref_index"
down_revision = "136_bank_statement_balance"
branch_labels = None
depends_on = None

INDEX = "uq_bills_supplier_ref_ci"
LIVE = "btrim(supplier_ref) <> '' AND NOT is_archive"
NOT_FREED = " AND NOT (archived_at IS NOT NULL AND approval_status <> 'approved')"


def _index(predicate: str) -> None:
    op.drop_index(INDEX, table_name="bills")
    op.create_index(
        INDEX,
        "bills",
        ["team_id", "supplier_id", sa.text("lower(supplier_ref)")],
        unique=True,
        postgresql_where=sa.text(predicate),
    )


def upgrade() -> None:
    _index(LIVE + NOT_FREED)


def downgrade() -> None:
    _index(LIVE)
