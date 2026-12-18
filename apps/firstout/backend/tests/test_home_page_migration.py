"""Home layouts and shoppers-waiting reports are additive, tenant-isolated tables."""

from __future__ import annotations

import uuid

import pytest
import sqlalchemy as sa
from sqlalchemy.engine import make_url
from sqlalchemy.exc import DBAPIError, IntegrityError
from sqlalchemy.ext.asyncio import async_sessionmaker, create_async_engine

from app.database import TenantSession
from f0rge_db.organisation import organisation_session
from tests.test_fractional_inventory_migration import migrate

pytestmark = pytest.mark.no_db

BEFORE = "152_repeating_invoice_end"
HEAD = "153_home_page"
TABLES = ("home_layouts", "storefront_stock_request_reports")

LAYOUT = sa.text("""INSERT INTO home_layouts (id, team_id, user_id, running_low, created_at, updated_at)
    VALUES (gen_random_uuid(), :team, :user, '{"at_most": 2, "sold_days": 60}', now(), now())""")
REPORT = sa.text("""INSERT INTO storefront_stock_request_reports (id, team_id, received_at, items)
    VALUES (gen_random_uuid(), :team, now(), '[]')""")


async def test_home_page_tables_isolate_each_business(second_postgres_url):
    url = second_postgres_url
    migrate(url, BEFORE)
    owner = create_async_engine(url)
    runtime = None
    role = "home_runtime_" + uuid.uuid4().hex[:10]
    password = "synthetic-" + uuid.uuid4().hex
    a, b, user_a, user_b = (uuid.uuid4() for _ in range(4))
    try:
        async with owner.begin() as conn:
            await conn.execute(sa.text("ALTER TABLE roles ENABLE ROW LEVEL SECURITY"))
            await conn.execute(sa.text("ALTER TABLE roles FORCE ROW LEVEL SECURITY"))
        migrate(url, HEAD)
        async with owner.begin() as conn:
            assert (
                await conn.execute(
                    sa.text("""SELECT c.relname, c.relrowsecurity, c.relforcerowsecurity, p.polname
                        FROM pg_class c JOIN pg_policy p ON p.polrelid = c.oid
                        WHERE c.relname IN ('home_layouts', 'storefront_stock_request_reports')
                        ORDER BY c.relname""")
                )
            ).all() == [(table, True, True, "organisation_isolation") for table in TABLES]
            await conn.execute(
                sa.text(f"CREATE ROLE {role} LOGIN NOSUPERUSER NOBYPASSRLS PASSWORD '{password}'")
            )
            await conn.execute(sa.text(f"GRANT USAGE ON SCHEMA public TO {role}"))
            await conn.execute(
                sa.text(f"GRANT SELECT, INSERT, UPDATE, DELETE ON {', '.join(TABLES)} TO {role}")
            )
            for team, user in ((a, user_a), (b, user_b)):
                await conn.execute(
                    sa.text("""INSERT INTO teams(id,name,slug,status,created_at,updated_at)
                        VALUES (:id,'Synthetic team',:slug,'active',now(),now())"""),
                    {"id": team, "slug": f"home-{team.hex}"},
                )
                await conn.execute(
                    sa.text("""INSERT INTO users
                        (id, team_id, email, password_hash, role, is_disabled, created_at, updated_at)
                        VALUES (:id, :team, :email, 'fixture', 'owner', false, now(), now())"""),
                    {"id": user, "team": team, "email": f"home-{user.hex}@example.test"},
                )
                await conn.execute(
                    sa.text("""INSERT INTO memberships (id, team_id, user_id, role,
                        permission_source, is_disabled, is_legacy_home, created_at, updated_at)
                        VALUES (gen_random_uuid(), :team, :user, 'owner', 'legacy', false, true,
                                now(), now())"""),
                    {"team": team, "user": user},
                )

        runtime = create_async_engine(make_url(url).set(username=role, password=password))
        maker = async_sessionmaker(
            runtime, expire_on_commit=False, sync_session_class=TenantSession
        )
        async with organisation_session(maker, a) as session:
            await session.execute(LAYOUT, {"team": a, "user": user_a})
            await session.execute(REPORT, {"team": a})
            await session.commit()
            # One page per person and one report per business.
            for statement, params in ((LAYOUT, {"team": a, "user": user_a}), (REPORT, {"team": a})):
                with pytest.raises(IntegrityError):
                    async with session.begin_nested():
                        await session.execute(statement, params)
            # A person who is not a member of this business cannot have a page here.
            with pytest.raises(IntegrityError, match="fk_home_layouts_membership"):
                async with session.begin_nested():
                    await session.execute(LAYOUT, {"team": a, "user": user_b})

        async with organisation_session(maker, b) as other:
            for table in TABLES:
                assert await other.scalar(sa.text(f"SELECT count(*) FROM {table}")) == 0
                updated = await other.execute(sa.text(f"UPDATE {table} SET team_id = team_id"))
                assert updated.rowcount == 0
                deleted = await other.execute(sa.text(f"DELETE FROM {table}"))
                assert deleted.rowcount == 0
            for statement, params in ((LAYOUT, {"team": a, "user": user_a}), (REPORT, {"team": a})):
                with pytest.raises(DBAPIError, match="row-level security"):
                    async with other.begin_nested():
                        await other.execute(statement, params)
            # The column default fills in the business from the session.
            await other.execute(
                sa.text("""INSERT INTO storefront_stock_request_reports (id, received_at, items)
                    VALUES (gen_random_uuid(), now(), '[]')""")
            )
            await other.commit()

        async with owner.begin() as conn:
            rows = await conn.execute(
                sa.text("SELECT team_id FROM storefront_stock_request_reports ORDER BY team_id")
            )
            assert sorted(row.team_id for row in rows) == sorted([a, b])
            assert await conn.scalar(sa.text("SELECT count(*) FROM home_layouts")) == 1
            # Removing someone from the business removes their page there.
            await conn.execute(sa.text("DELETE FROM memberships WHERE user_id = :u"), {"u": user_a})
            assert await conn.scalar(sa.text("SELECT count(*) FROM home_layouts")) == 0

        await runtime.dispose()
        runtime = None
        migrate(url, BEFORE, command="downgrade")
        async with owner.begin() as conn:
            for table in TABLES:
                assert await conn.scalar(sa.text("SELECT to_regclass(:t)"), {"t": table}) is None
        migrate(url, HEAD)
    finally:
        if runtime is not None:
            await runtime.dispose()
        await owner.dispose()
