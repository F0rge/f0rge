"""Column types shared by the models."""

from __future__ import annotations

import enum

from sqlalchemy import Enum


def value_enum(cls: type[enum.Enum], name: str, length: int = 32) -> Enum:
    """A VARCHAR column holding the enum members' values, not their names."""
    return Enum(
        cls,
        name=name,
        native_enum=False,
        length=length,
        values_callable=lambda members: [member.value for member in members],
    )
