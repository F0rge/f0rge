from __future__ import annotations

import asyncio
import datetime
from contextlib import asynccontextmanager
from typing import TYPE_CHECKING, AsyncIterator, Optional

from fastapi import BackgroundTasks, UploadFile
from fastapi.responses import Response
from sqlalchemy import text
from sqlalchemy.ext.asyncio import AsyncSession

from app.cache.invalidation import invalidate_user_insights_cache
from app.config import settings
from app.crud.base import unit_of_work
from app.crud.diet_tag_catalog import DietTagCatalogCRUD
from app.crud.entries import EntryCRUD
from app.crud.meals import MealCRUD
from app.crud.meal_tags import MealTagCRUD
from app.crud.photos import PhotoCRUD
from app.crud.settings import UserSettingsCRUD
from f0rge_core.exceptions import NotFoundError, ValidationError
from app.models.entry import Entry
from app.models.meal import Meal
from app.models.photo import Photo
from app.models.photo_diet_tag import PhotoDietTag
from app.schemas.photo import PhotoResponse, PhotoUpdate
from app.services.entries import _photo_response
from app.services import object_storage
from app.http_responses import jpeg_response
from app.services.photo_storage import (
    THUMB_MAX_DIM,
    THUMB_QUALITY,
    delete_photo,
    read_photo,
    resize_image,
    save_photo,
    thumb_filename,
)
from f0rge_db.tenant import current_user_id

# JPEG body (not a 307 to a 300s Tigris URL). iOS Safari caches redirect
# Location past Cache-Control, then keeps hitting a dead presign — #469's
# no-store header did not stop that. Caching the bytes themselves is safe.
PHOTO_CACHE_CONTROL = "private, max-age=240"
# Single GET /photos response ceiling. Clients that need the full feed
# (profile grid) page with offset; see usePhotos.
PHOTO_LIST_PAGE_SIZE = 100

# Advisory-lock namespace for serializing filename allocation + object write per entry.
# hashtext keeps the key in int4 range; session-level lock spans file I/O outside
# unit_of_work so two Railway workers cannot TOCTOU the same next number.
_PHOTO_UPLOAD_LOCK_PREFIX = "marrow:photo-upload:"


@asynccontextmanager
async def entry_photo_upload_lock(db: AsyncSession, entry_id: int) -> AsyncIterator[None]:
    """Serialize photo filename pick + save for one entry across app workers."""
    key = f"{_PHOTO_UPLOAD_LOCK_PREFIX}{entry_id}"
    await db.execute(text("SELECT pg_advisory_lock(hashtext(:key))"), {"key": key})
    try:
        yield
    finally:
        await db.execute(text("SELECT pg_advisory_unlock(hashtext(:key))"), {"key": key})


if TYPE_CHECKING:
    from app.services.food_analysis_orchestrator import FoodAnalysisOrchestrator
    from app.services.meal_tags import MealTagService


def _photo_sequence_number(name: str, prefix: str, ext: str) -> int | None:
    """Parse ``N`` from ``{prefix}N{ext}`` or the lazy-generated thumb ``{prefix}N_thumb{ext}``."""
    if not name.startswith(prefix):
        return None
    thumb_suffix = f"_thumb{ext}"
    if name.endswith(thumb_suffix):
        stem = name[len(prefix) : -len(thumb_suffix)]
    elif name.endswith(ext):
        stem = name[len(prefix) : -len(ext)]
    else:
        return None
    try:
        return int(stem)
    except ValueError:
        return None


async def next_photo_filename(db: AsyncSession, entry: Entry, ext: str = ".jpg") -> str:
    """Pick the next collision-free ``{date}_photo-N{ext}`` filename for ``entry``.

    Uses max(existing)+1, not count()+1, so a deleted photo never causes a
    number to be reused. Unions DB rows and the local photo dir so an orphan
    file (written to disk but never committed) never collides with the next pick.
    """
    prefix = f"{entry.date.isoformat()}_photo-"
    used_numbers: set[int] = set()

    # Source 1: DB rows for this entry.
    for existing_filename in await PhotoCRUD(db).list_filenames_for_entry(entry.id):
        seq = _photo_sequence_number(existing_filename, prefix, ext)
        if seq is not None:
            used_numbers.add(seq)

    # Source 2: files on disk or in object storage (catches orphans).
    for name in object_storage.list_photo_filenames(prefix, user_id=str(entry.user_id)):
        seq = _photo_sequence_number(name, prefix, ext)
        if seq is not None:
            used_numbers.add(seq)

    photo_number = max(used_numbers, default=0) + 1
    return f"{prefix}{photo_number}{ext}"


class PhotoService:
    def __init__(
        self,
        db: AsyncSession,
        orchestrator: "FoodAnalysisOrchestrator",
        meal_tags: "MealTagService",
    ) -> None:
        self.db = db
        self.crud = PhotoCRUD(db)
        self.meal_crud = MealCRUD(db)
        self.entry_crud = EntryCRUD(db)
        self.settings_crud = UserSettingsCRUD(db)
        self.orchestrator = orchestrator
        self.meal_tags = meal_tags

    async def list_photos(
        self, scope: str, visibility: str, limit: int, offset: int
    ) -> list[PhotoResponse]:
        """Profile-grid feed: the user's photos, optionally only tagged copies.

        Each response is at most ``PHOTO_LIST_PAGE_SIZE`` rows. Pass ``offset``
        to walk the rest. The profile tag-filter rule (settings) applies only
        to ``visibility="visible"``; hidden/all listings are never tag-filtered.
        """
        settings_row = await self.settings_crud.get() if visibility == "visible" else None
        mode = settings_row.profile_tag_filter_mode if settings_row else "off"
        filtering = mode != "off"
        photos = await self.crud.list_owned(
            tagged_only=scope == "tagged",
            visibility=visibility,
            limit=None if filtering else limit,
            offset=0 if filtering else offset,
        )
        companions = await MealTagCRUD(self.db).companion_handles_by_photo_ids(
            [p.id for p in photos]
        )
        responses = [_photo_response(p, companions.get(p.id, [])) for p in photos]
        if filtering:
            # ponytail: in-Python tag filter + slice; move to SQL EXISTS if the
            # photo count ever makes this slow
            wanted = set(settings_row.profile_filter_tags_list)
            # show_only with no tags would filter everything; treat as off (hide
            # with an empty list is already a no-op).
            end = offset + limit
            if mode == "show_only" and not wanted:
                return responses[offset:end]

            def _matches(r: PhotoResponse) -> bool:
                return bool((set(r.diet_tags) | set(r.derived_diet_tags)) & wanted)

            if mode == "hide":
                responses = [r for r in responses if not _matches(r)]
            else:  # show_only
                responses = [r for r in responses if _matches(r)]
            responses = responses[offset:end]
        return responses

    async def update_photo(self, photo_id: int, data: PhotoUpdate) -> PhotoResponse:
        photo = await self.crud.get_by_id_owned(photo_id)
        if photo is None:
            raise NotFoundError(f"Photo {photo_id} not found")

        fields = data.model_fields_set
        new_tags: Optional[list[str]] = None
        if data.diet_tags is not None:
            new_tags = sorted(set(data.diet_tags))
            known = {
                item.key for item in await DietTagCatalogCRUD(self.db).list(include_archived=True)
            }
            unknown = [key for key in new_tags if key not in known]
            if unknown:
                raise ValidationError(f"Unknown diet tag keys: {', '.join(unknown)}")

        renamed_copies = []
        if "label" in fields:
            # ""/whitespace clears the label so the UI falls back to the AI dish_name.
            stripped = data.label.strip() if data.label is not None else None
            photo.label = stripped or None
            renamed_copies = await self.meal_tags.delivery.stage_manual_rename(self.db, photo)
        if "meal_time" in fields:
            photo.meal_time = data.meal_time
        if data.hidden is not None:
            photo.hidden_at = datetime.datetime.utcnow() if data.hidden else None
        if new_tags is not None:
            # Replace the explicit tag set. user_id must be set explicitly —
            # the model default silently mis-owns rows for non-default users
            # under RLS (PR #359).
            # ponytail: replace-all delete+insert per PATCH; diff old vs new
            # keys if tag counts ever make this chatty
            photo.diet_tags = [
                PhotoDietTag(user_id=current_user_id(), photo_id=photo.id, key=key)
                for key in new_tags
            ]

        photo = await self.crud.commit_refresh(photo)
        if renamed_copies:
            await self.meal_tags.delivery.invalidate_delivered_entries(renamed_copies)
        await invalidate_user_insights_cache(photo.user_id, photo.entry.date)
        # No companions lookup: mutation clients invalidate and refetch, so the
        # PATCH response keeps the pre-#403 tagged_with_handles=[] shape.
        return _photo_response(photo)

    async def upload(
        self,
        entry_date: datetime.date,
        file: UploadFile,
        label: Optional[str],
        meal_time: Optional[datetime.datetime],
        background_tasks: BackgroundTasks,
        tagged_handles: Optional[str] = None,
        tagged_group_ids: Optional[str] = None,
    ) -> PhotoResponse:
        entry = await self.entry_crud.get_by_date(entry_date)
        if entry is None:
            raise NotFoundError(f"No entry for {entry_date}")

        recipients = await self.meal_tags.resolve_tagged_recipients(
            tagged_handles, tagged_group_ids
        )

        # Resize outside the lock — CPU work does not need the filename yet.
        raw_bytes = await file.read()
        processed_bytes = await asyncio.to_thread(resize_image, raw_bytes)
        thumb_bytes = await asyncio.to_thread(
            resize_image, processed_bytes, max_dim=THUMB_MAX_DIM, quality=THUMB_QUALITY
        )
        user_id_str = str(current_user_id())

        now = datetime.datetime.utcnow()

        # Strip timezone from meal_time before asyncpg binds to TIMESTAMP WITHOUT TIME ZONE.
        # Same fix as EntryCreate — convert tz-aware datetimes to UTC and drop tzinfo.
        normalized_meal_time = meal_time
        if normalized_meal_time is not None and normalized_meal_time.tzinfo is not None:
            utc_offset = normalized_meal_time.utcoffset()
            normalized_meal_time = (normalized_meal_time - utc_offset).replace(tzinfo=None)

        effective_meal_time = normalized_meal_time if normalized_meal_time is not None else now
        user_id = current_user_id()

        # Queue analysis when enabled. Airflow path uses platform OpenRouter on
        # the worker; BackgroundTasks path still needs Marrow credentials (env/BYOK).
        analysis_will_run = False
        if settings.food_analysis_enabled:
            if settings.food_analysis_via_airflow and settings.airflow_url:
                analysis_will_run = True
            else:
                from app.services.llm.factory import resolve_llm_credentials

                try:
                    api_key, _ = await resolve_llm_credentials(self.db)
                except Exception:
                    api_key = None
                if api_key:
                    analysis_will_run = True

        # Hold an advisory lock across allocate + object write + DB insert so two
        # concurrent uploads for the same entry cannot pick the same next number
        # (S3 save_bytes is HEAD-then-PUT and is not atomic without this).
        async with entry_photo_upload_lock(self.db, entry.id):
            filename = await next_photo_filename(self.db, entry)
            await asyncio.to_thread(save_photo, processed_bytes, filename, user_id=user_id_str)
            thumb_name = thumb_filename(filename)
            await asyncio.to_thread(save_photo, thumb_bytes, thumb_name, user_id=user_id_str)

            # Invariant: a file on disk implies a DB row exists.
            # If the commit fails we clean up the file so the next upload
            # doesn't collide with a phantom on disk.
            meal = Meal(
                owner_user_id=user_id,
                filename=filename,
                label=label,
                original_filename=file.filename,
                meal_time=effective_meal_time,
                created_at=now,
            )
            photo = Photo(
                user_id=user_id,
                entry_id=entry.id,
                filename=filename,
                label=label,
                original_filename=file.filename,
                meal_time=effective_meal_time,
                created_at=now,
            )

            try:
                async with unit_of_work(self.db):
                    await self.meal_crud.add_and_flush(meal)
                    photo.meal_id = meal.id
                    await self.crud.add_placement(photo)
                    delivered = []
                    if recipients:
                        await self.meal_tags.insert_tags_for_photo(photo, entry_date, recipients)
                        delivered = (
                            await self.meal_tags.delivery.process_photo_only_source_in_transaction(
                                self.db, photo.id, user_id
                            )
                        )
            except Exception:
                await asyncio.to_thread(delete_photo, filename, user_id=str(user_id))
                await asyncio.to_thread(
                    delete_photo, thumb_filename(filename), user_id=str(user_id)
                )
                raise

        if delivered:
            await self.meal_tags.delivery.invalidate_delivered_entries(delivered)

        if analysis_will_run:
            from app.services.food_analysis_enqueue import enqueue_food_analysis

            await enqueue_food_analysis(
                photo.id,
                photo.user_id,
                background_tasks,
                orchestrator_run=self.orchestrator.run,
            )

        await invalidate_user_insights_cache(user_id, entry.date)
        companions = await MealTagCRUD(self.db).companion_handles_by_photo_ids([photo.id])
        return _photo_response(photo, companions.get(photo.id, []))

    async def serve_photo_file(self, photo_id: int) -> Response:
        photo = await self.crud.get_by_id_owned(photo_id)
        if photo is None or not photo.filename:
            raise NotFoundError("Photo file not found")
        try:
            data = await asyncio.to_thread(read_photo, photo.filename, user_id=str(photo.user_id))
        except FileNotFoundError as exc:
            raise NotFoundError("Photo file not found") from exc
        return jpeg_response(data, PHOTO_CACHE_CONTROL)

    async def serve_photo_thumb(self, photo_id: int) -> Response:
        photo = await self.crud.get_by_id_owned(photo_id)
        if photo is None or not photo.filename:
            raise NotFoundError("Photo file not found")
        user_id_str = str(photo.user_id)
        thumb_name = thumb_filename(photo.filename)
        try:
            data = await asyncio.to_thread(read_photo, thumb_name, user_id=user_id_str)
        except FileNotFoundError:
            try:
                full_bytes = await asyncio.to_thread(
                    read_photo, photo.filename, user_id=user_id_str
                )
            except FileNotFoundError as exc:
                raise NotFoundError("Photo file not found") from exc
            data = await asyncio.to_thread(
                resize_image, full_bytes, max_dim=THUMB_MAX_DIM, quality=THUMB_QUALITY
            )
            try:
                await asyncio.to_thread(save_photo, data, thumb_name, user_id=user_id_str)
            except FileExistsError:
                pass
        return jpeg_response(data, PHOTO_CACHE_CONTROL)

    async def delete(self, photo_id: int) -> None:
        photo = await self.crud.get_by_id_owned(photo_id)
        if photo is None:
            raise NotFoundError("Photo not found")
        filename = photo.filename
        user_id = photo.user_id
        entry_date = photo.entry.date
        user_id_str = str(user_id)

        # Deleting the source clears the surviving copies' source_photo_id and
        # removes the tag rows, so collect affected recipients before the delete.
        copies = [
            tag
            for tag in await MealTagCRUD(self.db).list_for_source_photo(photo.id)
            if tag.status == "delivered" and tag.delivered_photo_id is not None
        ]
        # Commit DB delete before touching the filesystem. If the commit fails,
        # no files are removed and the DB row remains — consistent state.
        async with unit_of_work(self.db):
            await self.crud.delete_placement(photo)
        if copies:
            await self.meal_tags.delivery.invalidate_delivered_entries(copies)
        await invalidate_user_insights_cache(user_id, entry_date)

        # File cleanup happens after the successful commit.
        # Icon-only library meals have no object-storage file.
        if filename is not None:
            await asyncio.to_thread(delete_photo, filename, user_id=user_id_str)
            await asyncio.to_thread(delete_photo, thumb_filename(filename), user_id=user_id_str)
