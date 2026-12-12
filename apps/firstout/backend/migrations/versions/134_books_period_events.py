"""Record Books period transitions and preserve locks present at upgrade."""

from __future__ import annotations

import sqlalchemy as sa
from alembic import op
from sqlalchemy.dialects.postgresql import UUID

revision = "134_books_period_events"
down_revision = "127_financial_year"
branch_labels = None
depends_on = None

_TENANT_VALUE = "NULLIF(current_setting('app.tenant_id', true), '')::uuid"


def upgrade() -> None:
    op.create_unique_constraint("uq_books_periods_team_id_id", "books_periods", ["team_id", "id"])
    op.create_table(
        "books_period_events",
        sa.Column("id", UUID(as_uuid=True), primary_key=True),
        sa.Column(
            "team_id",
            UUID(as_uuid=True),
            sa.ForeignKey("teams.id", ondelete="RESTRICT"),
            nullable=False,
            server_default=sa.text(_TENANT_VALUE),
        ),
        sa.Column("period_id", UUID(as_uuid=True), nullable=False),
        sa.Column("action", sa.String(32), nullable=False),
        sa.Column(
            "actor_user_id",
            UUID(as_uuid=True),
            sa.ForeignKey("users.id", ondelete="RESTRICT"),
            nullable=True,
        ),
        sa.Column("reason", sa.String(512), nullable=True),
        sa.Column("created_at", sa.DateTime(), nullable=True),
        sa.ForeignKeyConstraint(
            ["team_id", "period_id"],
            ["books_periods.team_id", "books_periods.id"],
            name="fk_books_period_events_period_tenant",
            ondelete="CASCADE",
        ),
        sa.CheckConstraint(
            "action IN ('lock', 'reopen')",
            name="ck_books_period_events_action",
        ),
    )
    for column in ("team_id", "period_id", "actor_user_id"):
        op.create_index(f"ix_books_period_events_{column}", "books_period_events", [column])
    predicate = f"team_id = {_TENANT_VALUE}"
    op.execute(
        "CREATE POLICY organisation_isolation ON books_period_events FOR ALL "
        f"USING ({predicate}) WITH CHECK ({predicate})"
    )
    # Keep the prepared single-home stage and the enforced stage aligned with the parent.
    op.execute("""DO $$ BEGIN
        IF EXISTS (SELECT 1 FROM pg_class WHERE oid = 'books_periods'::regclass
                   AND relrowsecurity AND relforcerowsecurity) THEN
            ALTER TABLE books_period_events ENABLE ROW LEVEL SECURITY;
            ALTER TABLE books_period_events FORCE ROW LEVEL SECURITY;
        END IF;
    END $$""")

    op.execute("""DO $$
    DECLARE team uuid;
    BEGIN
        FOR team IN SELECT id FROM teams LOOP
            PERFORM set_config('app.tenant_id', team::text, true);
            INSERT INTO books_period_events
                (id, team_id, period_id, action, actor_user_id, created_at)
            SELECT gen_random_uuid(), team_id, id, 'lock', locked_by_user_id, locked_at
            FROM books_periods WHERE team_id = team AND status = 'locked';
        END LOOP;
        PERFORM set_config('app.tenant_id', '', true);
    END $$""")


def downgrade() -> None:
    op.drop_table("books_period_events")
    op.drop_constraint("uq_books_periods_team_id_id", "books_periods", type_="unique")
