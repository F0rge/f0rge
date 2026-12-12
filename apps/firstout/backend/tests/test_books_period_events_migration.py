"""Verify the Books period backfill under forced tenant isolation."""

from __future__ import annotations

import datetime
import uuid

import pytest
import sqlalchemy as sa
from sqlalchemy.engine import make_url
from sqlalchemy.ext.asyncio import create_async_engine

from tests.test_fractional_inventory_migration import migrate

pytestmark = pytest.mark.no_db


async def test_backfill_preserves_only_existing_locks_under_forced_rls(
    second_postgres_url: str,
) -> None:
    url = second_postgres_url
    migrate(url, "127_financial_year")
    admin = create_async_engine(url)
    role = f"period_owner_{uuid.uuid4().hex[:12]}"
    password = uuid.uuid4().hex
    teams = [uuid.uuid4(), uuid.uuid4()]
    locked_periods = [uuid.uuid4(), uuid.uuid4()]
    actor = uuid.uuid4()
    locked_at = datetime.datetime(2026, 6, 1, 8, 30)
    owner_url = make_url(url).set(username=role, password=password)
    owner = create_async_engine(owner_url)
    try:
        async with admin.begin() as conn:
            for team in teams:
                await conn.execute(
                    sa.text("""INSERT INTO teams (id, name, slug, status, created_at, updated_at)
                        VALUES (:id, 'Test team', :slug, 'active', now(), now())"""),
                    {"id": team, "slug": f"period-{team.hex}"},
                )
            await conn.execute(
                sa.text("""INSERT INTO users
                    (id, team_id, email, password_hash, role, is_disabled, created_at, updated_at)
                    VALUES (:id, :team, 'period-owner@example.test', 'fixture', 'owner', false, now(), now())"""),
                {"id": actor, "team": teams[0]},
            )
            for team, period, user, timestamp in zip(
                teams, locked_periods, (actor, None), (locked_at, None), strict=True
            ):
                await conn.execute(
                    sa.text("""INSERT INTO books_periods
                        (id, team_id, period_from, period_to, status, locked_by_user_id, locked_at, reopen_reason,
                         created_at, updated_at)
                        VALUES
                            (:locked, :team, '2026-05-01', '2026-05-31', 'locked', :actor, :when,
                             'Previous adjustment', now(), now()),
                            (:open, :team, '2026-06-01', '2026-06-30', 'open', NULL, NULL,
                             'Another adjustment', now(), now())"""),
                    {
                        "locked": period,
                        "open": uuid.uuid4(),
                        "team": team,
                        "actor": user,
                        "when": timestamp,
                    },
                )
        async with admin.begin() as conn:
            await conn.execute(
                sa.text(f"CREATE ROLE {role} LOGIN NOSUPERUSER NOBYPASSRLS PASSWORD '{password}'")
            )
            await conn.execute(sa.text(f"GRANT CREATE, USAGE ON SCHEMA public TO {role}"))
            await conn.execute(sa.text(f"GRANT ALL ON ALL TABLES IN SCHEMA public TO {role}"))
            for table in ("books_periods", "alembic_version"):
                await conn.execute(sa.text(f"ALTER TABLE {table} OWNER TO {role}"))
            await conn.execute(sa.text("ALTER TABLE books_periods ENABLE ROW LEVEL SECURITY"))
            await conn.execute(sa.text("ALTER TABLE books_periods FORCE ROW LEVEL SECURITY"))

        migrate(owner_url.render_as_string(hide_password=False), "134_books_period_events")

        async with owner.begin() as conn:
            assert await conn.scalar(sa.text("SELECT count(*) FROM books_period_events")) == 0
            for team, period, user, timestamp in zip(
                teams, locked_periods, (actor, None), (locked_at, None), strict=True
            ):
                await conn.execute(
                    sa.text("SELECT set_config('app.tenant_id', :team, true)"),
                    {"team": str(team)},
                )
                rows = await conn.execute(
                    sa.text("""SELECT team_id, period_id, action, actor_user_id, created_at, reason
                        FROM books_period_events""")
                )
                assert rows.all() == [(team, period, "lock", user, timestamp, None)]
            with pytest.raises(sa.exc.IntegrityError, match="fk_books_period_events_period_tenant"):
                async with conn.begin_nested():
                    await conn.execute(
                        sa.text("""INSERT INTO books_period_events (id, period_id, action)
                            VALUES (gen_random_uuid(), :other_period, 'lock')"""),
                        {"other_period": locked_periods[0]},
                    )
    finally:
        await owner.dispose()
        await admin.dispose()
