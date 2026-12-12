"""Bind staff invitations to their approved grants and guard release rollback.

Revision ID: 125_invitation_approval
Revises: 124_kit_rollback_guard
"""

from __future__ import annotations

import sqlalchemy as sa
from alembic import op
from sqlalchemy.dialects import postgresql

revision = "125_invitation_approval"
down_revision = "124_kit_rollback_guard"
branch_labels = None
depends_on = None


def _withdraw_pending() -> None:
    bind = op.get_bind()
    # The migration owner's own reads are tenant-scoped under forced RLS.
    for team in bind.execute(sa.text("SELECT id FROM teams")).scalars().all():
        bind.execute(
            sa.text("SELECT set_config('app.tenant_id', :team, true)"), {"team": str(team)}
        )
        bind.execute(
            sa.text(
                "UPDATE tenant_invitations SET status = 'revoked' "
                "WHERE team_id = :team AND status = 'pending'"
            ),
            {"team": team},
        )
    bind.execute(sa.text("SELECT set_config('app.tenant_id', '', true)"))


def upgrade() -> None:
    op.add_column("tenant_invitations", sa.Column("approved_keys", postgresql.ARRAY(sa.String(64))))
    op.add_column(
        "tenant_invitations", sa.Column("reissued_from_id", postgresql.UUID(as_uuid=True))
    )
    _withdraw_pending()
    op.execute("""
        CREATE FUNCTION firstout_guard_invitation_approval() RETURNS trigger
        LANGUAGE plpgsql
        SET search_path = pg_catalog, public
        AS $$
        BEGIN
            -- Older images can write the old row shape, but cannot issue an approval.
            IF NEW.status = 'pending' AND NEW.approved_keys IS NULL THEN
                NEW.status := 'revoked';
            END IF;
            IF NEW.status = 'accepted' THEN
                IF TG_OP = 'UPDATE' AND OLD.status = 'accepted' THEN
                    RETURN NEW;
                END IF;
                IF NEW.approved_keys IS NULL
                    OR current_setting('firstout.invitation_approval_writer', true) IS DISTINCT FROM '1'
                THEN
                    RAISE EXCEPTION USING
                        ERRCODE = '23514',
                        MESSAGE = 'Staff invitation acceptance requires a current Firstout approval',
                        CONSTRAINT = 'firstout_invitation_approval_guard';
                END IF;
            END IF;
            RETURN NEW;
        END;
        $$;
    """)
    op.execute("""
        CREATE TRIGGER firstout_invitation_approval_guard
        BEFORE INSERT OR UPDATE OF status ON tenant_invitations
        FOR EACH ROW EXECUTE FUNCTION firstout_guard_invitation_approval();
    """)


def downgrade() -> None:
    # Approval evidence cannot survive a schema downgrade. Keep withdrawn rows withdrawn.
    _withdraw_pending()
    op.execute("DROP TRIGGER firstout_invitation_approval_guard ON tenant_invitations")
    op.execute("DROP FUNCTION firstout_guard_invitation_approval()")
    op.drop_column("tenant_invitations", "reissued_from_id")
    op.drop_column("tenant_invitations", "approved_keys")
