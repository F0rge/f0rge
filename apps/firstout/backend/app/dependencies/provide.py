from __future__ import annotations

from typing import Callable, TypeVar

from fastapi import Depends
from sqlalchemy.ext.asyncio import AsyncSession

from app.database import get_db

T = TypeVar("T")


def provide(service: Callable[[AsyncSession], T]) -> Callable[..., T]:
    """A new dependency that builds ``service`` on the request's session."""

    def dependency(db: AsyncSession = Depends(get_db)) -> T:
        return service(db)

    return dependency
