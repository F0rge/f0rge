from __future__ import annotations

from typing import Literal, Optional

from pydantic import BaseModel, ConfigDict, Field


def get_archive_filter(archived: Literal["false", "true", "all"] = "false") -> Optional[bool]:
    return None if archived == "all" else archived == "true"


class PartyArchiveUpdate(BaseModel):
    is_archived: bool

    model_config = ConfigDict(extra="forbid")


class PartyArchiveCounts(BaseModel):
    active: int = Field(ge=0)
    archived: int = Field(ge=0)
