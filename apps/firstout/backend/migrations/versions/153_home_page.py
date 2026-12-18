"""Store each person's Home page and the shop's latest shoppers-waiting report.

The two indexes serve the widgets that read one period of invoices or payments.
"""

from __future__ import annotations

import sqlalchemy as sa
from alembic import op
from sqlalchemy.dialects.postgresql import JSONB, UUID

revision = "153_home_page"
down_revision = "152_repeating_invoice_end"
branch_labels = None
depends_on = None

_TENANT_VALUE = "NULLIF(current_setting('app.tenant_id', true), '')::uuid"
_TABLES = ("home_layouts", "storefront_stock_request_reports")


def _team_column() -> sa.Column:
    return sa.Column(
        "team_id",
        UUID(as_uuid=True),
        sa.ForeignKey("teams.id", ondelete="RESTRICT"),
        nullable=False,
        server_default=sa.text(_TENANT_VALUE),
    )


def upgrade() -> None:
    op.create_table(
        "home_layouts",
        sa.Column("id", UUID(as_uuid=True), primary_key=True),
        _team_column(),
        sa.Column(
            "user_id",
            UUID(as_uuid=True),
            sa.ForeignKey("users.id", ondelete="CASCADE"),
            nullable=False,
        ),
        sa.Column("widgets", JSONB()),
        sa.Column("running_low", JSONB(), nullable=False),
        sa.Column("created_at", sa.DateTime(), nullable=False),
        sa.Column("updated_at", sa.DateTime(), nullable=False),
        sa.UniqueConstraint("team_id", "user_id", name="uq_home_layouts_team_user"),
        # users.team_id is only the home team, so membership is the team-scoped key.
        sa.ForeignKeyConstraint(
            ["user_id", "team_id"],
            ["memberships.user_id", "memberships.team_id"],
            ondelete="CASCADE",
            name="fk_home_layouts_membership",
        ),
    )
    op.create_table(
        "storefront_stock_request_reports",
        sa.Column("id", UUID(as_uuid=True), primary_key=True),
        _team_column(),
        sa.Column("received_at", sa.DateTime(timezone=True), nullable=False),
        sa.Column("items", JSONB(), nullable=False),
        sa.UniqueConstraint("team_id", name="uq_storefront_stock_request_reports_team"),
    )
    op.create_index("ix_tax_invoices_team_issue_date", "tax_invoices", ["team_id", "issue_date"])
    op.create_index("ix_payments_team_paid_on", "payments", ["team_id", "paid_on"])
    predicate = f"team_id = {_TENANT_VALUE}"
    for table in _TABLES:
        op.create_index(f"ix_{table}_team_id", table, ["team_id"])
        op.execute(
            f"CREATE POLICY organisation_isolation ON {table} "
            f"FOR ALL USING ({predicate}) WITH CHECK ({predicate})"
        )
    # Follow the existing isolation stage. The explicit tenant cutover enables
    # every prepared policy together on a single-home installation.
    op.execute("""
        DO $$ BEGIN
            IF EXISTS (
                SELECT 1 FROM pg_class WHERE oid = 'public.roles'::regclass
                AND relrowsecurity AND relforcerowsecurity
            ) THEN
                ALTER TABLE home_layouts ENABLE ROW LEVEL SECURITY;
                ALTER TABLE home_layouts FORCE ROW LEVEL SECURITY;
                ALTER TABLE storefront_stock_request_reports ENABLE ROW LEVEL SECURITY;
                ALTER TABLE storefront_stock_request_reports FORCE ROW LEVEL SECURITY;
            END IF;
        END $$;
    """)


def downgrade() -> None:
    op.drop_index("ix_payments_team_paid_on", table_name="payments")
    op.drop_index("ix_tax_invoices_team_issue_date", table_name="tax_invoices")
    for table in _TABLES:
        op.drop_table(table)
