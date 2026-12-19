from __future__ import annotations

from pydantic import BaseModel, ConfigDict


class OrmModel(BaseModel):
    """Reads its fields from a database row."""

    model_config = ConfigDict(from_attributes=True)


class StrictModel(BaseModel):
    """Refuses fields it does not declare."""

    model_config = ConfigDict(extra="forbid")
