from __future__ import annotations

from collections.abc import Awaitable, Callable
from typing import Any

from app.schemas.page import Page, PageParams


async def list_page(
    query: Callable[..., Awaitable[tuple[Any, int]]],
    params: PageParams,
    to_item: Callable[[Any], Any],
    **filters: Any,
) -> Page:
    """One page of ``query``'s rows, each mapped with ``to_item``."""
    rows, total = await query(limit=params.limit, offset=params.offset, q=params.q, **filters)
    return Page(items=[to_item(row) for row in rows], total=total)
