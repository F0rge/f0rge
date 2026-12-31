from __future__ import annotations

import asyncio
import datetime
from typing import Optional, Union

from botocore.exceptions import BotoCoreError, ClientError
from sqlalchemy.ext.asyncio import AsyncSession

from app.crud.base import unit_of_work
from app.crud.meals import MealCRUD
from app.crud.photo_analysis import PhotoAnalysisCRUD
from app.crud.photos import PhotoCRUD
from app.crud.platform_meals import PlatformMealCRUD
from app.cache.invalidation import invalidate_user_insights_cache
from f0rge_core.exceptions import NotFoundError, ValidationError
from app.models.dietary_ingredient import DietaryIngredient
from app.models.meal import Meal
from app.models.photo import Photo
from app.models.photo_analysis import PhotoAnalysis
from app.models.photo_ingredient import PhotoIngredient
from app.models.platform_meal import PlatformMeal
from app.schemas.meal import MealManualCreate, PlatformMealResponse, RecentMealResponse
from app.schemas.photo import PhotoResponse
from app.services.diet_flags import compute_signal_from_analyses, flags_from_dietary_ingredients
from app.services.entries import _photo_response, get_or_create_entry
from app.services.ingredient_lookup import IngredientLookupService
from app.services.ingredient_matching import CatalogEntry
from app.services.ingredient_resolver import IngredientResolver, dedupe_names
from app.services.photo_storage import delete_photo, photo_exists, read_photo, save_photo
from app.services.photos import next_photo_filename
from app.services.weather import attach_weather_for_date
from f0rge_db.tenant import current_user_id


def apply_ingredient_match(
    ingredient: PhotoIngredient, match: Optional[Union[DietaryIngredient, CatalogEntry]]
) -> None:
    """Replace the entire catalogue snapshot. An unknown food inherits no flags."""
    ingredient.canonical_name = match.canonical_name if match else None
    ingredient.histamine_score = match.histamine_score if match else None
    ingredient.fodmap_oligos = match.fodmap_oligos if match else None
    ingredient.fodmap_fructose = match.fodmap_fructose if match else None
    ingredient.fodmap_polyols = match.fodmap_polyols if match else None
    ingredient.fodmap_lactose = match.fodmap_lactose if match else None
    ingredient.contains_gluten = match.contains_gluten if match else None
    ingredient.contains_dairy = match.contains_dairy if match else None


async def _readable_source_bytes(filename: Optional[str], user_id: str) -> Optional[bytes]:
    """Image bytes worth copying, or None when the source has no usable photo.

    A null filename, a photo row whose object was never stored, and a read that
    fails (missing or unreadable disk/bucket bytes) all return None. Re-log then
    keeps the meal and skips the image.
    """
    if not filename:
        return None
    try:
        if not photo_exists(filename, user_id=user_id):
            return None
        data = await asyncio.to_thread(read_photo, filename, user_id=user_id)
    except (OSError, BotoCoreError, ClientError):
        return None
    if not data:
        return None
    return data


class MealService:
    """Log manual, library and previous meals without running image analysis.

    ``clone`` copies a confirmed meal onto a target day as a **new** canonical
    meal (decoupled from the source), with analysis pre-``confirmed``.
    """

    def __init__(self, db: AsyncSession) -> None:
        self.db = db
        self.photo_crud = PhotoCRUD(db)
        self.meal_crud = MealCRUD(db)
        self.analysis_crud = PhotoAnalysisCRUD(db)
        self.platform_crud = PlatformMealCRUD(db)
        self.lookup = IngredientLookupService(db)

    async def list_recent(
        self,
        limit: int = 100,
        q: Optional[str] = None,
    ) -> list[RecentMealResponse]:
        """Distinct recently-logged meals, most-recent first, deduped by dish name.

        Optional ``q`` matches dish name or any ingredient name/canonical name
        (case-insensitive substring). Cap is intentional for payload size — not
        a tiny strip hard-limit; callers that need paging can raise ``limit``.
        """
        rows = await self.analysis_crud.list_confirmed_with_entry_dates()
        needle = (q or "").strip().lower() or None

        dates_per_dish: dict[str, set[datetime.date]] = {}
        for analysis, entry_date, _photo_id, _filename, _icon_key in rows:
            dates_per_dish.setdefault(analysis.dish_name, set()).add(entry_date)

        seen: set[str] = set()
        out: list[RecentMealResponse] = []
        for analysis, entry_date, photo_id, filename, icon_key in rows:
            dish = analysis.dish_name
            if dish in seen:
                continue
            ingredients = self._ingredient_labels(analysis.ingredients)
            if needle is not None and not self._matches_recent_query(
                dish, ingredients, analysis.ingredients, needle
            ):
                continue
            seen.add(dish)
            signal = compute_signal_from_analyses([analysis])
            out.append(
                RecentMealResponse(
                    dish_name=dish,
                    source_photo_id=photo_id,
                    times_logged=len(dates_per_dish[dish]),
                    last_logged=entry_date,
                    diet_flags=sorted(signal.flags),
                    has_image=filename is not None,
                    icon_key=icon_key,
                    ingredients=ingredients,
                )
            )
            if len(out) >= limit:
                break
        return out

    @staticmethod
    def _ingredient_labels(ingredients: list[PhotoIngredient]) -> list[str]:
        labels: list[str] = []
        seen: set[str] = set()
        for ing in ingredients:
            if not ing.visible:
                continue
            label = (ing.name or ing.canonical_name or "").strip()
            if not label:
                continue
            key = label.lower()
            if key in seen:
                continue
            seen.add(key)
            labels.append(label)
        return labels

    @staticmethod
    def _matches_recent_query(
        dish: str,
        labels: list[str],
        ingredients: list[PhotoIngredient],
        needle: str,
    ) -> bool:
        if needle in dish.lower():
            return True
        if any(needle in label.lower() for label in labels):
            return True
        for ing in ingredients:
            if not ing.visible:
                continue
            for candidate in (ing.name, ing.canonical_name):
                if candidate and needle in candidate.lower():
                    return True
        return False

    async def list_library(
        self,
        *,
        q: Optional[str] = None,
        limit: Optional[int] = None,
    ) -> list[PlatformMealResponse]:
        meals = await self.platform_crud.list_active(q=q, limit=limit)
        # Exact canonical match in one query — fuzzy per-ingredient lookup made
        # the catalogue unusable once the platform library grew to hundreds.
        all_names = [ing.canonical_name for meal in meals for ing in meal.ingredients]
        exact = await self.lookup.lookup_exact_many(all_names)
        out: list[PlatformMealResponse] = []
        for meal in meals:
            dietary_items: list[DietaryIngredient] = []
            for ingredient in meal.ingredients:
                match = exact.get(ingredient.canonical_name.lower().strip())
                if match is not None:
                    dietary_items.append(match)
            out.append(
                PlatformMealResponse(
                    id=meal.id,
                    slug=meal.slug,
                    name=meal.name,
                    cuisine=meal.cuisine,
                    icon_key=meal.icon_key,
                    ingredients=[ing.canonical_name for ing in meal.ingredients],
                    diet_flags=flags_from_dietary_ingredients(dietary_items),
                )
            )
        return out

    async def log_from_library(
        self,
        target_date: datetime.date,
        platform_meal_id: int,
        meal_time: Optional[datetime.datetime] = None,
    ) -> PhotoResponse:
        platform = await self.platform_crud.get_by_id(platform_meal_id)
        if platform is None:
            raise NotFoundError(f"Platform meal {platform_meal_id} not found")

        return await self._log_without_image(
            target_date,
            name=platform.name,
            meal_time=meal_time,
            ingredients=[
                self._ingredient(
                    item.canonical_name,
                    await self.lookup.lookup(item.canonical_name),
                    user_edited=False,
                )
                for item in platform.ingredients
            ],
            platform=platform,
        )

    async def log_manual(self, target_date: datetime.date, body: MealManualCreate) -> PhotoResponse:
        ingredients = []
        if body.ingredients:
            # Fuzzy suggestions must never attach another food's dietary flags.
            names, _ = dedupe_names(body.ingredients)
            resolver = await IngredientResolver.for_current_user(self.db)
            ingredients = [
                self._ingredient(item.input_name, item.entry, user_edited=True)
                for item in resolver.resolve_many(names)
            ]
        return await self._log_without_image(
            target_date,
            name=body.name,
            meal_time=body.meal_time,
            ingredients=ingredients,
            platform=None,
        )

    @staticmethod
    def _ingredient(
        name: str, match: Optional[Union[DietaryIngredient, CatalogEntry]], *, user_edited: bool
    ) -> PhotoIngredient:
        ingredient = PhotoIngredient(
            user_id=current_user_id(),
            name=name,
            visible=True,
            confidence=1.0,
            user_edited=user_edited,
        )
        apply_ingredient_match(ingredient, match)
        return ingredient

    async def _log_without_image(
        self,
        target_date: datetime.date,
        *,
        name: str,
        meal_time: Optional[datetime.datetime],
        ingredients: list[PhotoIngredient],
        platform: Optional[PlatformMeal],
    ) -> PhotoResponse:
        """Save the placement, confirmed analysis and ingredients in one transaction."""
        user_id = current_user_id()
        now = datetime.datetime.utcnow()
        effective_meal_time = meal_time if meal_time is not None else now
        label = name if platform is None else None

        async with unit_of_work(self.db):
            entry = await get_or_create_entry(self.db, target_date)
            meal = Meal(
                owner_user_id=user_id,
                filename=None,
                icon_key=platform.icon_key if platform else None,
                platform_meal_id=platform.id if platform else None,
                label=label,
                meal_time=effective_meal_time,
                created_at=now,
            )
            await self.meal_crud.add_and_flush(meal)

            photo = Photo(
                user_id=user_id,
                entry_id=entry.id,
                meal_id=meal.id,
                filename=None,
                label=label,
                meal_time=effective_meal_time,
                created_at=now,
            )
            await self.photo_crud.add_placement(photo)

            analysis = PhotoAnalysis(
                user_id=user_id,
                meal_id=meal.id,
                photo_id=photo.id,
                status="confirmed",
                dish_name=name,
                cuisine=platform.cuisine if platform else None,
                dish_confidence=1.0,
                ingredients=ingredients,
            )
            self.analysis_crud.add(analysis)

        await attach_weather_for_date(self.db, target_date)
        await invalidate_user_insights_cache(user_id, target_date)
        # New placements haven't been selected, so these relationships are unloaded.
        photo.meal = meal
        photo.analysis = analysis
        return _photo_response(photo)

    async def clone(
        self,
        target_date: datetime.date,
        source_photo_id: int,
        meal_time: Optional[datetime.datetime] = None,
    ) -> PhotoResponse:
        """Copy a confirmed source meal onto ``target_date`` as new, decoupled rows.

        Missing or unreadable source bytes do not fail the re-log. The clone
        keeps the name, ingredients, and flags, and omits the image. An icon on
        the source meal is kept when no image is copied.
        """
        src_photo = await self.photo_crud.get_by_id_owned(source_photo_id)
        if src_photo is None:
            raise NotFoundError(f"No photo for analysis on photo {source_photo_id}")

        src = await self.analysis_crud.get_for_photo_with_ingredients(source_photo_id)
        if src is None:
            raise NotFoundError(f"No analysis for photo {source_photo_id}")
        if src.status != "confirmed":
            raise ValidationError("Source meal is not confirmed")
        user_id = current_user_id()
        user_id_str = str(user_id)

        src_meal = src_photo.meal
        icon_key = src_meal.icon_key if src_meal is not None else None
        platform_meal_id = src_meal.platform_meal_id if src_meal is not None else None
        src_bytes = await _readable_source_bytes(src_photo.filename, user_id_str)
        if src_bytes is not None:
            # A copied image is the clone's representation; don't also stamp a library icon.
            icon_key = None
            platform_meal_id = None

        entry = await get_or_create_entry(self.db, target_date)
        now = datetime.datetime.utcnow()
        effective_meal_time = meal_time if meal_time is not None else now
        new_filename = await next_photo_filename(self.db, entry) if src_bytes is not None else None
        # A filename with no readable bytes is not an image. Drop the dangling
        # original name so the clone does not claim a file it does not have.
        original_filename = (
            src_photo.original_filename
            if src_bytes is not None or src_photo.filename is None
            else None
        )

        meal = Meal(
            owner_user_id=user_id,
            filename=new_filename,
            icon_key=icon_key,
            platform_meal_id=platform_meal_id,
            label=src_photo.label,
            original_filename=original_filename,
            meal_time=effective_meal_time,
            created_at=now,
        )
        await self.meal_crud.add_and_flush(meal)

        new_photo = Photo(
            user_id=user_id,
            entry_id=entry.id,
            meal_id=meal.id,
            filename=new_filename,
            label=src_photo.label,
            original_filename=original_filename,
            meal_time=effective_meal_time,
            created_at=now,
        )
        await self.photo_crud.add_placement(new_photo)

        new_analysis = PhotoAnalysis(
            user_id=user_id,
            meal_id=meal.id,
            photo_id=new_photo.id,
            status="confirmed",
            dish_name=src.dish_name,
            cuisine=src.cuisine,
            dish_confidence=src.dish_confidence,
            model_id=src.model_id,
            raw_response=src.raw_response,
            gluten_free_confirmed=src.gluten_free_confirmed,
            lactose_free_confirmed=src.lactose_free_confirmed,
            ingredients=[
                PhotoIngredient(
                    user_id=user_id,
                    name=si.name,
                    canonical_name=si.canonical_name,
                    visible=si.visible,
                    confidence=si.confidence,
                    user_edited=si.user_edited,
                    histamine_score=si.histamine_score,
                    fodmap_oligos=si.fodmap_oligos,
                    fodmap_fructose=si.fodmap_fructose,
                    fodmap_polyols=si.fodmap_polyols,
                    fodmap_lactose=si.fodmap_lactose,
                    contains_gluten=si.contains_gluten,
                    contains_dairy=si.contains_dairy,
                )
                for si in src.ingredients
            ],
        )
        await self.analysis_crud.add_and_flush(new_analysis)

        if src_bytes is not None and new_filename is not None:
            await asyncio.to_thread(save_photo, src_bytes, new_filename, user_id=user_id_str)

        try:
            # save(), not commit_refresh(): refresh expires .analysis/.diet_tags,
            # and _photo_response's unloaded-guard then triggers lazy IO
            # (MissingGreenlet). A fresh clone has no diet tags either way.
            await self.photo_crud.save()
        except Exception:
            if new_filename is not None:
                await asyncio.to_thread(delete_photo, new_filename, user_id=user_id_str)
            raise
        # Mirror PhotoService.upload — otherwise GET /entries/{date} can keep
        # serving a Redis-cached entry missing the clone for up to TTL (300s).
        await attach_weather_for_date(self.db, target_date)
        await invalidate_user_insights_cache(user_id, target_date)
        new_photo.meal = meal
        new_photo.analysis = new_analysis
        return _photo_response(new_photo)
