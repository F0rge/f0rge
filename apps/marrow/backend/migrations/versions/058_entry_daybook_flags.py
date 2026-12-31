"""Add optional flare and meal completion answers to daily entries.

Revision ID: 058
Revises: 057

Existing rows and inserts that omit the questions start unanswered (NULL).
Older clients can keep using this schema. A downgrade discards both answers.
"""

from __future__ import annotations

from typing import Sequence, Union

import sqlalchemy as sa
from alembic import op

revision: str = "058"
down_revision: Union[str, None] = "057"
branch_labels: Union[Sequence[str], None] = None
depends_on: Union[Sequence[str], None] = None


def upgrade() -> None:
    op.add_column("entries", sa.Column("flare", sa.Boolean(), nullable=True))
    op.add_column("entries", sa.Column("meals_complete", sa.Boolean(), nullable=True))


def downgrade() -> None:
    op.drop_column("entries", "meals_complete")
    op.drop_column("entries", "flare")
