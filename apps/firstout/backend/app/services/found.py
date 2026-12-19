from __future__ import annotations

from typing import TypeVar

from f0rge_core.exceptions import NotFoundError

_T = TypeVar("_T")


def found(record: _T | None, message: str) -> _T:
    """The looked-up record, or ``NotFoundError(message)`` when there is none."""
    if record is None:
        raise NotFoundError(message)
    return record
