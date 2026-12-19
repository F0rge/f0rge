from __future__ import annotations

import uuid


from app.schemas.base import OrmModel


class TeamBrief(OrmModel):
    id: uuid.UUID
    name: str
