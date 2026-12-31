from __future__ import annotations

import datetime
import uuid
from typing import Optional

from sqlalchemy import select, update
from sqlalchemy.ext.asyncio import AsyncSession

from app.crud.base import BaseCRUD
from app.models.entry import Entry
from app.models.photo import Photo
from f0rge_db.tenant import owned_by_user


class PhotoCRUD(BaseCRUD):
    def __init__(self, db: AsyncSession) -> None:
        super().__init__(db)

    async def add_placement(self, photo: Photo) -> None:
        """Stage a new journal meal and reopen the day in the same transaction."""
        await self.add_and_flush(photo)
        await self._clear_meal_confirmation(photo.entry_id)

    async def delete_placement(self, photo: Photo) -> None:
        await self.delete(photo)
        await self._clear_meal_confirmation(photo.entry_id)

    async def _clear_meal_confirmation(self, entry_id: int) -> None:
        # Either answer describes the previous set of meals. Use the current DB
        # value, since a user can answer while an image is being uploaded.
        await self.db.execute(
            update(Entry)
            .where(owned_by_user(Entry.user_id), Entry.id == entry_id)
            .values(meals_complete=None)
        )

    async def meal_placements(
        self, meal_id: int
    ) -> list[tuple[int, Optional[int], Optional[uuid.UUID], datetime.date]]:
        """Only the caller's actual placements can establish a link to a shared meal."""
        stmt = (
            select(Photo.id, Photo.source_photo_id, Photo.tagged_by_user_id, Entry.date)
            .join(Entry, Photo.entry_id == Entry.id)
            .where(
                owned_by_user(Photo.user_id), owned_by_user(Entry.user_id), Photo.meal_id == meal_id
            )
        )
        return [tuple(row) for row in (await self.db.execute(stmt)).all()]

    async def rename_inherited_label(
        self, *, copy_id: int, source_id: int, meal_id: int, old: str, new: Optional[str]
    ) -> None:
        """Leave recipient-customized labels alone, even during a concurrent rename."""
        await self.db.execute(
            update(Photo)
            .where(
                owned_by_user(Photo.user_id),
                Photo.id == copy_id,
                Photo.source_photo_id == source_id,
                Photo.meal_id == meal_id,
                Photo.label == old,
            )
            .values(label=new)
        )

    async def get_by_id(self, photo_id: int) -> Optional[Photo]:
        return await self.get_by_id_owned(photo_id)

    async def get_by_id_owned(self, photo_id: int) -> Optional[Photo]:
        stmt = select(Photo).where(owned_by_user(Photo.user_id), Photo.id == photo_id)
        return (await self.db.execute(stmt)).scalar_one_or_none()

    async def get_user_id(self, photo_id: int) -> Optional[uuid.UUID]:
        stmt = select(Photo.user_id).where(owned_by_user(Photo.user_id), Photo.id == photo_id)
        return (await self.db.execute(stmt)).scalar_one_or_none()

    async def list_owned(
        self,
        tagged_only: bool = False,
        visibility: str = "visible",
        limit: Optional[int] = None,
        offset: int = 0,
    ) -> list[Photo]:
        """Current user's photos, newest first (meal_time desc, nulls last).

        ``visibility``: "visible" (default) filters to ``hidden_at IS NULL``,
        "hidden" to ``IS NOT NULL``, "all" applies no filter. ``limit=None``
        is the internal unpaged path (tag-filter); HTTP callers always pass a page size.
        """
        stmt = select(Photo).where(owned_by_user(Photo.user_id))
        if tagged_only:
            stmt = stmt.where(Photo.tagged_by_user_id.is_not(None))
        if visibility == "visible":
            stmt = stmt.where(Photo.hidden_at.is_(None))
        elif visibility == "hidden":
            stmt = stmt.where(Photo.hidden_at.is_not(None))
        stmt = stmt.order_by(Photo.meal_time.desc().nulls_last(), Photo.id.desc())
        if limit is not None:
            stmt = stmt.limit(limit).offset(offset)
        return list((await self.db.execute(stmt)).scalars().all())

    async def list_filenames_for_entry(self, entry_id: int) -> list[str]:
        stmt = select(Photo.filename).where(
            owned_by_user(Photo.user_id),
            Photo.entry_id == entry_id,
            Photo.filename.is_not(None),
        )
        return [row[0] for row in (await self.db.execute(stmt)).all()]

    async def list_filenames_for_user(self) -> list[str]:
        stmt = select(Photo.filename).where(
            owned_by_user(Photo.user_id),
            Photo.filename.is_not(None),
        )
        return [row[0] for row in (await self.db.execute(stmt)).all()]
