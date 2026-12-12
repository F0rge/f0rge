"""Store one active staff tab per account.

Revision ID: 126_staff_tabs
Revises: 125_invitation_approval
"""

from __future__ import annotations

import sqlalchemy as sa
from alembic import op

revision = "126_staff_tabs"
down_revision = "125_invitation_approval"
branch_labels = None
depends_on = None


def upgrade() -> None:
    op.add_column("users", sa.Column("staff_tab_session_id", sa.String(255)))
    op.add_column("users", sa.Column("staff_tab_digest", sa.String(64)))


def downgrade() -> None:
    op.drop_column("users", "staff_tab_digest")
    op.drop_column("users", "staff_tab_session_id")
