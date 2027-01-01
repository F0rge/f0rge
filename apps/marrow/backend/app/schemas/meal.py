from __future__ import annotations

import datetime
from typing import Annotated, Optional

from pydantic import (
    AfterValidator,
    BaseModel,
    ConfigDict,
    Field,
    StringConstraints,
    field_validator,
)

from app.services.ingredient_resolver import MAX_INGREDIENTS_PER_CALL


class RecentMealResponse(BaseModel):
    """A distinct previously-logged meal, offered for one-tap re-logging.

    Deduped by ``dish_name``; ``source_photo_id`` is the most-recent instance's
    photo, i.e. the concrete meal that ``clone`` will copy.
    """

    dish_name: str
    source_photo_id: int
    times_logged: int
    last_logged: datetime.date
    diet_flags: list[str] = []
    has_image: bool = True
    icon_key: Optional[str] = None
    ingredients: list[str] = []

    model_config = ConfigDict(from_attributes=True)


class PlatformMealIngredientPreview(BaseModel):
    canonical_name: str


class PlatformMealResponse(BaseModel):
    id: int
    slug: str
    name: str
    cuisine: str
    icon_key: str
    ingredients: list[str]
    diet_flags: list[str] = []

    model_config = ConfigDict(from_attributes=True)


def _naive_utc(value: datetime.datetime) -> datetime.datetime:
    # The meal timestamp columns are TIMESTAMP WITHOUT TIME ZONE.
    utc_offset = value.utcoffset()
    if utc_offset is None:
        return value
    try:
        return (value - utc_offset).replace(tzinfo=None)
    except OverflowError as exc:
        raise ValueError("meal_time is outside the supported UTC range") from exc


MealTime = Annotated[datetime.datetime, AfterValidator(_naive_utc)]
MealName = Annotated[
    str,
    StringConstraints(strip_whitespace=True, min_length=1, max_length=200, pattern=r"^[^\x00]+$"),
]


class MealFromLibraryCreate(BaseModel):
    platform_meal_id: int
    meal_time: Optional[MealTime] = None


class MealManualCreate(BaseModel):
    model_config = ConfigDict(extra="forbid")

    name: MealName
    meal_time: MealTime
    ingredients: list[MealName] = Field(default_factory=list, max_length=MAX_INGREDIENTS_PER_CALL)

    @field_validator("meal_time", mode="before")
    @classmethod
    def require_date_time(cls, value: object) -> object:
        # Pydantic also accepts numeric Unix timestamps and date-only strings.
        if isinstance(value, datetime.datetime):
            return value
        if not isinstance(value, str) or ":" not in value:
            raise ValueError("meal_time must be an ISO date and time")
        return value


class MealCloneCreate(BaseModel):
    source_photo_id: int
    meal_time: Optional[MealTime] = None
