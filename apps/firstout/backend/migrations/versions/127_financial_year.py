"""Store the reporting year start on the team's settings."""

from __future__ import annotations

import sqlalchemy as sa
from alembic import op

revision = "127_financial_year"
down_revision = "126_staff_tabs"
branch_labels = None
depends_on = None


def upgrade() -> None:
    op.add_column(
        "team_settings",
        sa.Column("financial_year_start_month", sa.Integer(), nullable=False, server_default="3"),
    )
    op.create_check_constraint(
        "ck_team_settings_year_month",
        "team_settings",
        "financial_year_start_month BETWEEN 1 AND 12",
    )


def downgrade() -> None:
    op.drop_constraint("ck_team_settings_year_month", "team_settings", type_="check")
    op.drop_column("team_settings", "financial_year_start_month")
