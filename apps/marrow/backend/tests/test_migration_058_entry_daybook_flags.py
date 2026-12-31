"""Daybook answers on new entries and on existing rows under FORCE RLS."""

from __future__ import annotations

import datetime
import uuid
from collections.abc import Callable
from importlib import import_module

import sqlalchemy as sa
from alembic.operations import Operations
from alembic.runtime.migration import MigrationContext
from sqlalchemy.ext.asyncio import AsyncEngine, AsyncSession

from app.models.entry import Entry
from app.models.user import default_user_id


async def test_entry_daybook_answers_round_trip(async_db: AsyncSession) -> None:
    entry = Entry(
        date=datetime.date(2026, 12, 31),
        joint_pain=0,
        neuro=0,
        diet_risk="low",
        supplements="",
        sick=False,
    )
    async_db.add(entry)
    await async_db.flush()
    await async_db.refresh(entry)
    assert (entry.schema_version, entry.flare, entry.meals_complete) == (5, None, None)

    for answers in ((False, True), (True, False), (None, None)):
        entry.flare, entry.meals_complete = answers
        await async_db.flush()
        await async_db.refresh(entry)
        assert (entry.flare, entry.meals_complete) == answers


def _migrate(conn: sa.Connection, operation: Callable[[], None]) -> None:
    with Operations.context(MigrationContext.configure(conn)):
        operation()


async def test_migration_058_preserves_entries_and_tenant_isolation(
    superuser_engine: AsyncEngine,
) -> None:
    migration = import_module("migrations.versions.058_entry_daybook_flags")
    tenant = sa.text("SELECT set_config('app.user_id', :user_id, true)")
    # The fixture starts at the current model. All DDL rolls back on connection close.
    async with superuser_engine.connect() as conn:
        await conn.execute(sa.text("CREATE ROLE owner_058 NOSUPERUSER NOBYPASSRLS"))
        await conn.execute(sa.text("ALTER TABLE entries OWNER TO owner_058"))
        await conn.execute(sa.text("SET LOCAL ROLE owner_058"))
        await conn.run_sync(_migrate, migration.downgrade)
        await conn.execute(tenant, {"user_id": str(default_user_id())})
        entry_id = await conn.scalar(
            sa.text(
                """
                INSERT INTO entries (user_id, date, schema_version, joint_pain, neuro,
                                     diet_risk, supplements, sick, hot_shower, created_at, updated_at)
                VALUES (:user_id, '2026-12-30', 4, 0, 0, 'low', '', false, false, now(), now())
                RETURNING id
                """
            ),
            {"user_id": default_user_id()},
        )

        await conn.run_sync(_migrate, migration.upgrade)
        row = sa.select(Entry.schema_version, Entry.flare, Entry.meals_complete).where(
            Entry.id == entry_id
        )
        assert (await conn.execute(row)).one() == (4, None, None)

        await conn.execute(tenant, {"user_id": str(uuid.uuid4())})
        assert (await conn.execute(row)).first() is None
        update = (
            sa.update(Entry).where(Entry.id == entry_id).values(flare=True, meals_complete=False)
        )
        assert (await conn.execute(update)).rowcount == 0

        await conn.execute(tenant, {"user_id": str(default_user_id())})
        assert (await conn.execute(update)).rowcount == 1
        assert (await conn.execute(row)).one() == (4, True, False)
        await conn.run_sync(_migrate, migration.downgrade)
        columns = await conn.run_sync(lambda c: sa.inspect(c).get_columns("entries"))
        assert {"flare", "meals_complete"}.isdisjoint(c["name"] for c in columns)
        assert await conn.scalar(sa.select(Entry.schema_version).where(Entry.id == entry_id)) == 4
