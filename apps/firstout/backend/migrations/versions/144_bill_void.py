"""Record when an approved bill was voided and by whom.

Revision ID: 144_bill_void
Revises: 143_bill_draft_ref_index
"""

from __future__ import annotations

import sqlalchemy as sa
from alembic import op
from sqlalchemy.dialects.postgresql import UUID

revision = "144_bill_void"
down_revision = "143_bill_draft_ref_index"
branch_labels = None
depends_on = None


def upgrade() -> None:
    op.add_column("bills", sa.Column("voided_at", sa.DateTime(timezone=True), nullable=True))
    op.add_column(
        "bills",
        sa.Column(
            "voided_by_id",
            UUID(as_uuid=True),
            sa.ForeignKey("users.id", ondelete="SET NULL", name="fk_bills_voided_by_id_users"),
            nullable=True,
        ),
    )


def downgrade() -> None:
    op.drop_column("bills", "voided_by_id")
    op.drop_column("bills", "voided_at")
