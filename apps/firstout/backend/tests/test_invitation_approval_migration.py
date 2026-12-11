"""Invitation upgrade and image rollback against PostgreSQL."""

from __future__ import annotations

import uuid
from pathlib import Path

import pytest
import sqlalchemy as sa
from alembic import command
from alembic.config import Config
from sqlalchemy.exc import IntegrityError
from sqlalchemy.ext.asyncio import create_async_engine

from tests.test_fractional_inventory_migration import migrate

pytestmark = pytest.mark.no_db
PREVIOUS = "124_kit_rollback_guard"
REVISION = "125_invitation_approval"

INSERT_INVITATION = sa.text("""
    INSERT INTO tenant_invitations
        (id, team_id, email, role, status, invited_by_user_id, created_at, updated_at)
    VALUES (:id, :team, :email, 'owner', :status, :owner, now(), now())
""")


def upgrade(connection: sa.Connection) -> None:
    config = Config(str(Path(__file__).resolve().parents[1] / "alembic.ini"))
    config.attributes["connection"] = connection
    command.upgrade(config, REVISION)


async def test_invitation_upgrade_and_image_rollback(second_postgres_url: str) -> None:
    migrate(second_postgres_url, PREVIOUS)
    admin = create_async_engine(second_postgres_url)
    migration_owner = "approval_owner_" + uuid.uuid4().hex[:12]
    runtime = "approval_runtime_" + uuid.uuid4().hex[:12]
    teams = [uuid.uuid4(), uuid.uuid4()]
    owners = [uuid.uuid4(), uuid.uuid4()]
    accepted_recipient = uuid.uuid4()
    try:
        async with admin.begin() as conn:
            for index, (team, owner) in enumerate(zip(teams, owners, strict=True)):
                await conn.execute(
                    sa.text("""
                    INSERT INTO teams (id, name, slug, status, created_at, updated_at)
                    VALUES (:team, 'Approval fixture', :slug, 'active', now(), now())
                """),
                    {"team": team, "slug": f"approval-{index}"},
                )
                await conn.execute(
                    sa.text("""
                    INSERT INTO users (id, team_id, email, password_hash, role, created_at, updated_at)
                    VALUES (:owner, :team, :email, '!synthetic', 'owner', now(), now())
                """),
                    {"owner": owner, "team": team, "email": f"approval-owner-{index}@example.com"},
                )
                await conn.execute(
                    INSERT_INVITATION,
                    {
                        "id": uuid.uuid4(),
                        "team": team,
                        "email": f"legacy-pending-{index}@example.com",
                        "owner": owner,
                        "status": "pending",
                    },
                )
            await conn.execute(
                INSERT_INVITATION,
                {
                    "id": uuid.uuid4(),
                    "team": teams[0],
                    "email": "legacy-accepted@example.com",
                    "owner": owners[0],
                    "status": "accepted",
                },
            )
            await conn.execute(
                sa.text("""
                INSERT INTO users (id, team_id, email, password_hash, role, created_at, updated_at)
                VALUES (:id, :team, 'legacy-accepted@example.com', '!synthetic', 'buyer', now(), now())
            """),
                {"id": accepted_recipient, "team": teams[0]},
            )
            await conn.execute(
                sa.text("""
                INSERT INTO memberships (id, team_id, user_id, role, permission_source,
                    is_disabled, is_legacy_home, created_at, updated_at)
                VALUES (:id, :team, :user, 'buyer', 'clerk', false, false, now(), now())
            """),
                {"id": uuid.uuid4(), "team": teams[0], "user": accepted_recipient},
            )
            for role in (migration_owner, runtime):
                await conn.execute(sa.text(f"CREATE ROLE {role} NOSUPERUSER NOBYPASSRLS"))
                await conn.execute(sa.text(f"GRANT USAGE ON SCHEMA public TO {role}"))
            await conn.execute(sa.text(f"GRANT CREATE ON SCHEMA public TO {migration_owner}"))
            await conn.execute(sa.text(f"GRANT SELECT ON teams TO {migration_owner}"))
            await conn.execute(
                sa.text(
                    f"GRANT SELECT, INSERT, UPDATE ON tenant_invitations, memberships TO {runtime}"
                )
            )
            for table in ("tenant_invitations", "alembic_version"):
                await conn.execute(sa.text(f"ALTER TABLE {table} OWNER TO {migration_owner}"))
            await conn.execute(sa.text("ALTER TABLE tenant_invitations ENABLE ROW LEVEL SECURITY"))
            await conn.execute(sa.text("ALTER TABLE tenant_invitations FORCE ROW LEVEL SECURITY"))
        async with admin.begin() as conn:
            await conn.execute(sa.text(f"SET LOCAL ROLE {migration_owner}"))
            await conn.run_sync(upgrade)
            assert not await conn.scalar(sa.text("SELECT current_setting('app.tenant_id', true)"))

        team, owner = teams[0], owners[0]
        async with admin.begin() as conn:
            assert (
                await conn.execute(
                    sa.text("""
                SELECT status, count(*) FROM tenant_invitations GROUP BY status ORDER BY status
            """)
                )
            ).all() == [("accepted", 1), ("revoked", 2)]
            assert (
                await conn.scalar(
                    sa.text("SELECT role FROM memberships WHERE user_id = :user"),
                    {"user": accepted_recipient},
                )
                == "buyer"
            )
            backed, legacy = uuid.uuid4(), uuid.uuid4()
            await conn.execute(
                sa.text("""
                INSERT INTO tenant_invitations
                    (id, team_id, email, role, status, invited_by_user_id, approved_keys, created_at, updated_at)
                VALUES (:id, :team, 'approved@example.com', 'buyer', 'pending', :owner, ARRAY[]::varchar[], now(), now())
            """),
                {"id": backed, "team": team, "owner": owner},
            )
            # A rolled-back image can still write its old invitation shape.
            await conn.execute(sa.text(f"SET LOCAL ROLE {runtime}"))
            await conn.execute(
                sa.text("SELECT set_config('app.tenant_id', :team, true)"), {"team": str(team)}
            )
            await conn.execute(
                INSERT_INVITATION,
                {
                    "id": legacy,
                    "team": team,
                    "email": "older-image@example.com",
                    "owner": owner,
                    "status": "pending",
                },
            )
            assert (
                await conn.scalar(
                    sa.text("SELECT status FROM tenant_invitations WHERE id = :id"), {"id": legacy}
                )
                == "revoked"
            )
        for invitation_id in (legacy, backed):
            with pytest.raises(IntegrityError, match="requires a current Firstout approval"):
                async with admin.begin() as conn:
                    await conn.execute(sa.text(f"SET LOCAL ROLE {runtime}"))
                    await conn.execute(
                        sa.text("SELECT set_config('app.tenant_id', :team, true)"),
                        {"team": str(team)},
                    )
                    await conn.execute(
                        sa.text("""
                        INSERT INTO memberships (id, team_id, user_id, role, permission_source,
                            is_disabled, is_legacy_home, created_at, updated_at)
                        VALUES (:id, :team, :user, 'buyer', 'clerk', false, false, now(), now())
                    """),
                        {"id": uuid.uuid4(), "team": team, "user": owners[1]},
                    )
                    await conn.execute(
                        sa.text("UPDATE tenant_invitations SET status = 'accepted' WHERE id = :id"),
                        {"id": invitation_id},
                    )
        async with admin.begin() as conn:
            assert (
                await conn.scalar(
                    sa.text("SELECT count(*) FROM memberships WHERE user_id = :user"),
                    {"user": owners[1]},
                )
                == 0
            )
            await conn.execute(sa.text(f"SET LOCAL ROLE {runtime}"))
            await conn.execute(
                sa.text("SELECT set_config('app.tenant_id', :team, true)"), {"team": str(team)}
            )
            await conn.execute(sa.text("SET LOCAL firstout.invitation_approval_writer = '1'"))
            await conn.execute(
                sa.text("UPDATE tenant_invitations SET status = 'accepted' WHERE id = :id"),
                {"id": backed},
            )
        migrate(second_postgres_url, PREVIOUS, command="downgrade")
        async with admin.connect() as conn:
            assert (
                await conn.execute(
                    sa.text("""
                SELECT status, count(*) FROM tenant_invitations GROUP BY status ORDER BY status
            """)
                )
            ).all() == [("accepted", 2), ("revoked", 3)]
    finally:
        async with admin.begin() as conn:
            for role in (runtime, migration_owner):
                if await conn.scalar(
                    sa.text("SELECT 1 FROM pg_roles WHERE rolname=:role"), {"role": role}
                ):
                    await conn.execute(sa.text(f"DROP OWNED BY {role}"))
                    await conn.execute(sa.text(f"DROP ROLE {role}"))
        await admin.dispose()
