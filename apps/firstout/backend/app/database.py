"""Firstout database composition: organisation scope never changes Marrow user scope."""

from __future__ import annotations

from typing import AsyncIterator

from f0rge_db.engine import create_engine_and_sessionmaker
from f0rge_db.organisation import (
    apply_tenant_context,
    clear_organisation_session,
    organisation_session,
    register_organisation_hook,
    tenant_id_ctx,
)
from sqlalchemy import event, text
from sqlalchemy.engine import Connection
from sqlalchemy.ext.asyncio import AsyncEngine, AsyncSession, async_sessionmaker
from sqlalchemy.orm import DeclarativeBase, Session, SessionTransaction
from starlette.requests import Request

from app.config import settings


class TenantSession(Session):
    """Only Firstout sessions receive app.tenant_id transaction hooks."""


register_organisation_hook(TenantSession)


@event.listens_for(TenantSession, "after_begin")
def _enable_kit_snapshot_writes(
    _session: TenantSession, _transaction: SessionTransaction, connection: Connection
) -> None:
    # Old images never set this transaction-local capability. The rollback migration
    # fences their writes when the record already uses the component representation.
    connection.execute(text("SELECT set_config('firstout.kit_snapshot_writer', '1', true)"))


engine, _unused_session_maker = create_engine_and_sessionmaker(
    settings.database_url,
    direct_database_url=settings.direct_database_url,
)


def _session_maker(bind: AsyncEngine) -> async_sessionmaker[AsyncSession]:
    return async_sessionmaker(
        bind, expire_on_commit=False, class_=AsyncSession, sync_session_class=TenantSession
    )


async_session_maker = _session_maker(engine)


class Base(DeclarativeBase):
    pass


def tenant_session(team_id=None):
    return organisation_session(async_session_maker, team_id)


async def request_read_snapshot(request: Request) -> None:
    """Declare a consistent read before FastAPI resolves the shared authentication DB."""
    request.state.repeatable_read = True


async def get_db(request: Request) -> AsyncIterator[AsyncSession]:
    maker = async_session_maker
    if getattr(request.state, "repeatable_read", False):
        # The option engine shares the pool. Set isolation before the first membership
        # lookup or tenant set_config(), both of which already start the transaction.
        maker = _session_maker(engine.execution_options(isolation_level="REPEATABLE READ"))
    async with organisation_session(maker) as session:
        yield session


__all__ = [
    "Base",
    "TenantSession",
    "engine",
    "async_session_maker",
    "get_db",
    "request_read_snapshot",
    "tenant_session",
    "apply_tenant_context",
    "clear_organisation_session",
    "tenant_id_ctx",
]
