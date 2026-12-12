"""Store the closing balance and date entered for a bank statement."""

from __future__ import annotations

import sqlalchemy as sa
from alembic import op

revision = "136_bank_statement_balance"
down_revision = "135_bank_line_exclusions"
branch_labels = None
depends_on = None

_CHECK = "ck_bank_import_closing_balance"


def upgrade() -> None:
    op.add_column(
        "bank_imports", sa.Column("closing_balance_zar", sa.Numeric(14, 2), nullable=True)
    )
    op.add_column("bank_imports", sa.Column("closing_date", sa.Date(), nullable=True))
    op.create_check_constraint(
        _CHECK, "bank_imports", "(closing_balance_zar IS NULL) = (closing_date IS NULL)"
    )


def downgrade() -> None:
    op.drop_constraint(_CHECK, "bank_imports", type_="check")
    op.drop_column("bank_imports", "closing_date")
    op.drop_column("bank_imports", "closing_balance_zar")
