from __future__ import annotations

import datetime
import uuid
from typing import TYPE_CHECKING, Optional

from fastapi import BackgroundTasks
from sqlalchemy.ext.asyncio import AsyncSession

from app.config import settings
from app.crud.photo_analysis import PhotoAnalysisCRUD
from app.crud.photo_ingredient import PhotoIngredientCRUD
from app.crud.photos import PhotoCRUD
from f0rge_core.exceptions import NotFoundError, ValidationError
from app.models.photo_analysis import PhotoAnalysis
from app.models.photo_ingredient import PhotoIngredient
from app.schemas.food_analysis import (
    DietaryConfirmUpdate,
    IngredientCreate,
    IngredientUpdate,
    PhotoAnalysisResponse,
)
from app.services.ingredient_resolver import IngredientResolver
from app.services.meals import apply_ingredient_match
from app.services.tag_delivery import TagDeliveryService
from app.services.vision_prompt import VisionResult
from f0rge_db.tenant import current_user_id

if TYPE_CHECKING:
    from app.services.food_analysis_orchestrator import FoodAnalysisOrchestrator

DISH_CONFIDENCE_REVIEW_THRESHOLD = 0.7
INGREDIENT_CONFIDENCE_REVIEW_THRESHOLD = 0.5


def analysis_needs_review(vision_result: VisionResult) -> bool:
    """Return True when the user should review ingredients before confirming."""
    if vision_result.dish_name == "parse_error":
        return True
    if vision_result.confidence < DISH_CONFIDENCE_REVIEW_THRESHOLD:
        return True
    return any(
        ing.confidence < INGREDIENT_CONFIDENCE_REVIEW_THRESHOLD for ing in vision_result.ingredients
    )


def _analysis_response(analysis: PhotoAnalysis, photo_id: int) -> PhotoAnalysisResponse:
    # Deleting the source placement sets the canonical FK to NULL. Project
    # the surviving caller's placement without rebinding the shared DB row.
    fields = {key: getattr(analysis, key) for key in PhotoAnalysisResponse.model_fields}
    if analysis.photo_id is None:
        fields["photo_id"] = photo_id
    return PhotoAnalysisResponse.model_validate(fields)


class FoodAnalysisService:
    def __init__(self, db: AsyncSession, orchestrator: "FoodAnalysisOrchestrator") -> None:
        self.db = db
        self.analysis_crud = PhotoAnalysisCRUD(db)
        self.ingredient_crud = PhotoIngredientCRUD(db)
        self.orchestrator = orchestrator

    async def get_analysis(self, photo_id: int) -> Optional[PhotoAnalysis]:
        """Get canonical meal analysis for a photo placement."""
        return await self.analysis_crud.get_for_photo_with_ingredients(photo_id)

    async def _save_analysis(self, analysis: PhotoAnalysis) -> PhotoAnalysis:
        analysis = await self.analysis_crud.commit_refresh(analysis)
        await TagDeliveryService.invalidate_meal_entries(self.db, analysis.meal_id)
        return analysis

    async def confirm_analysis(self, analysis_id: int) -> PhotoAnalysis:
        """Set analysis status to confirmed."""
        analysis = await self.analysis_crud.get_by_id_with_ingredients(analysis_id)
        if not analysis:
            raise NotFoundError("Analysis not found")
        analysis.status = "confirmed"
        return await self._save_analysis(analysis)

    async def confirm_analysis_by_photo_id(
        self, photo_id: int, user_id: uuid.UUID
    ) -> PhotoAnalysisResponse:
        """Confirm the shared meal analysis; tagger or recipient."""
        analysis = await self._require_analysis(photo_id)
        analysis.status = "confirmed"
        await self.analysis_crud.flush()
        photo = await PhotoCRUD(self.db).get_by_id_owned(photo_id)
        if photo is not None and photo.source_photo_id is None:
            await TagDeliveryService().deliver_for_source_in_transaction(self.db, photo_id, user_id)
        return _analysis_response(await self._save_analysis(analysis), photo_id)

    async def set_dietary_confirmations(
        self, photo_id: int, updates: DietaryConfirmUpdate
    ) -> PhotoAnalysisResponse:
        """Set per-meal gluten-free / lactose-free overrides.

        Only the fields explicitly provided (non-None) are written, so a request
        toggling one flag never clobbers the other. Mirrors ``confirm_analysis``.
        """
        analysis = await self._require_analysis(photo_id)
        for key, value in updates.model_dump(exclude_none=True).items():
            setattr(analysis, key, value)
        return _analysis_response(await self._save_analysis(analysis), photo_id)

    async def _resolve_ingredient(self, ingredient: PhotoIngredient, name: Optional[str]) -> None:
        name = (name or "").strip()
        if not name or "\x00" in name:
            raise ValidationError("Ingredient name is required")
        resolver = await IngredientResolver.for_current_user(self.db)
        ingredient.name = name
        apply_ingredient_match(ingredient, resolver.resolve(name).entry)

    async def update_ingredient(
        self, ingredient_id: int, updates: IngredientUpdate
    ) -> PhotoIngredient:
        """Update an ingredient and set user_edited flag."""
        ingredient = await self.ingredient_crud.get_by_id_for_editing(ingredient_id)
        if ingredient is None or ingredient.analysis is None:
            raise NotFoundError("Ingredient not found")

        meal_id = ingredient.analysis.meal_id
        update_data = updates.model_dump(exclude_unset=True)
        if "name" in update_data:
            await self._resolve_ingredient(ingredient, update_data.pop("name"))
        for key, value in update_data.items():
            setattr(ingredient, key, value)
        ingredient.user_edited = True
        ingredient = await self.ingredient_crud.commit_refresh(ingredient)
        await TagDeliveryService.invalidate_meal_entries(self.db, meal_id)
        return ingredient

    async def add_ingredient(self, analysis_id: int, data: IngredientCreate) -> PhotoIngredient:
        """Add a manually-entered ingredient to an analysis."""
        analysis = await self.analysis_crud.get_by_id_for_editing(analysis_id)
        if not analysis:
            raise NotFoundError("Analysis not found")

        ingredient = PhotoIngredient(
            user_id=current_user_id(),
            analysis_id=analysis_id,
            visible=data.visible,
            confidence=data.confidence,
            user_edited=True,
        )
        await self._resolve_ingredient(ingredient, data.name)
        if ingredient.canonical_name is None:
            ingredient.canonical_name = data.canonical_name
        self.ingredient_crud.add(ingredient)
        ingredient = await self.ingredient_crud.commit_refresh(ingredient)
        await TagDeliveryService.invalidate_meal_entries(self.db, analysis.meal_id)
        return ingredient

    async def delete_analysis(self, analysis_id: int) -> None:
        """Delete an analysis and its ingredients (cascade)."""
        analysis = await self.analysis_crud.get_by_id_for_editing(analysis_id)
        if analysis:
            await self.analysis_crud.delete_and_commit(analysis)
            await TagDeliveryService.invalidate_meal_entries(self.db, analysis.meal_id)

    async def create_pending_analysis(self, photo_id: int) -> PhotoAnalysis:
        """Create a new pending analysis record for a photo."""
        photo = await PhotoCRUD(self.db).get_by_id(photo_id)
        if photo is None:
            raise NotFoundError(f"Photo {photo_id} not found")
        analysis = PhotoAnalysis(
            user_id=photo.user_id,
            meal_id=photo.meal_id,
            photo_id=photo_id,
            status="pending",
            model_id=settings.openrouter_model,
        )
        self.analysis_crud.add(analysis)
        return await self._save_analysis(analysis)

    async def delete_ingredient(self, ingredient_id: int) -> None:
        """Delete an ingredient by id."""
        ingredient = await self.ingredient_crud.get_by_id_for_editing(ingredient_id)
        if ingredient is None or ingredient.analysis is None:
            raise NotFoundError("Ingredient not found")
        meal_id = ingredient.analysis.meal_id
        await self.ingredient_crud.delete_and_commit(ingredient)
        await TagDeliveryService.invalidate_meal_entries(self.db, meal_id)

    async def get_analysis_or_404(self, photo_id: int) -> PhotoAnalysisResponse:
        return _analysis_response(await self._require_analysis(photo_id), photo_id)

    async def _require_analysis(self, photo_id: int) -> PhotoAnalysis:
        """Get analysis for a photo; raise NotFoundError if absent."""
        analysis = await self.get_analysis(photo_id)
        if analysis is None:
            raise NotFoundError("No analysis found for this photo")
        return analysis

    async def retry_analysis(
        self, photo_id: int, background_tasks: BackgroundTasks
    ) -> PhotoAnalysisResponse:
        """Reset the meal analysis in place and enqueue classification again.

        The row keeps its id. In-flight classify runs still address this id;
        deleting it made their complete/fail callbacks 404 and fail the DAG.
        """
        photo = await PhotoCRUD(self.db).get_by_id_owned(photo_id)
        if photo is None:
            raise NotFoundError(f"Photo {photo_id} not found")
        if not photo.filename:
            raise ValidationError("Image analysis requires a meal photo")

        existing = await self.get_analysis(photo_id)
        if existing is not None:
            existing.ingredients.clear()
            existing.status = "pending"
            existing.error_message = None
            existing.dish_name = None
            existing.cuisine = None
            existing.dish_confidence = None
            existing.raw_response = None
            existing.model_id = settings.openrouter_model
            existing.updated_at = datetime.datetime.utcnow()
            analysis = await self._save_analysis(existing)
        else:
            analysis = await self.create_pending_analysis(photo_id)
        from app.services.food_analysis_enqueue import enqueue_food_analysis

        await enqueue_food_analysis(
            photo_id,
            photo.user_id,
            background_tasks,
            orchestrator_run=self.orchestrator.run,
        )
        return _analysis_response(analysis, photo_id)

    async def add_ingredient_to_photo(
        self, photo_id: int, data: IngredientCreate
    ) -> PhotoIngredient:
        """Add ingredient to the analysis for the given photo; raises NotFoundError if no analysis."""
        analysis = await self.get_analysis(photo_id)
        if analysis is None:
            raise NotFoundError("No analysis found for this photo")
        return await self.add_ingredient(analysis.id, data)
