"""Allow staff to exclude bank lines and record bank import history."""

from __future__ import annotations

import sqlalchemy as sa
from alembic import op

revision = "135_bank_line_exclusions"
down_revision = "134_books_period_events"
branch_labels = None
depends_on = None

_DOCUMENT_TYPES = "document_type IN ('invoice', 'bill', 'payment', 'journal'"
_EXCLUSION_CHECK = "ck_bank_import_line_exclusion"


def upgrade() -> None:
    op.add_column(
        "bank_import_lines", sa.Column("excluded_at", sa.DateTime(timezone=True), nullable=True)
    )
    op.create_check_constraint(
        _EXCLUSION_CHECK,
        "bank_import_lines",
        "excluded_at IS NULL OR (matched_payment_id IS NULL AND matched_journal_id IS NULL)",
    )
    op.drop_constraint("ck_books_events_document_type", "books_events", type_="check")
    op.create_check_constraint(
        "ck_books_events_document_type", "books_events", _DOCUMENT_TYPES + ", 'bank_import')"
    )


def downgrade() -> None:
    op.drop_constraint("ck_books_events_document_type", "books_events", type_="check")
    op.create_check_constraint(
        "ck_books_events_document_type", "books_events", _DOCUMENT_TYPES + ")"
    )
    op.drop_constraint(_EXCLUSION_CHECK, "bank_import_lines", type_="check")
    op.drop_column("bank_import_lines", "excluded_at")
