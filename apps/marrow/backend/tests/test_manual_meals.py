"""Authenticated Daybook meals saved without an image."""

from __future__ import annotations

import pytest
from httpx import AsyncClient
from sqlalchemy.ext.asyncio import AsyncSession

from app.services.ingredient_resolver import MAX_INGREDIENTS_PER_CALL
from tests.helpers import signup_client

_DAY = "2026-03-19"
_ENTRY = f"/api/v1/entries/{_DAY}"
_MANUAL = f"{_ENTRY}/meals/manual"
_MEAL = {"name": "  Rice bowl  ", "meal_time": f"{_DAY}T14:35:00+02:00"}


async def test_manual_meal_requires_auth(async_client: AsyncClient) -> None:
    assert (await async_client.post(_MANUAL, json=_MEAL)).status_code == 401


async def test_manual_meal_rejects_invalid_input_without_creating_a_day(
    authed_client: AsyncClient,
) -> None:
    for invalid in (
        {"name": "   "},
        {"name": "x" * 201},
        {"name": "tea\x00"},
        {"meal_time": _DAY},
        {"meal_time": "12:30"},
        {"meal_time": 12345},
        {"ingredients": ["   "]},
        {"ingredients": ["x" * 201]},
        {"ingredients": ["x"] * (MAX_INGREDIENTS_PER_CALL + 1)},
        {"user_id": "someone_else"},
        {"filename": "other.jpg"},
    ):
        response = await authed_client.post(_MANUAL, json={**_MEAL, **invalid})
        assert response.status_code == 422, invalid
    assert (await authed_client.get(_ENTRY)).status_code == 404


async def test_manual_meal_without_ingredients_creates_an_unanswered_day(
    authed_client: AsyncClient,
) -> None:
    saved = await authed_client.post(_MANUAL, json=_MEAL)
    assert saved.status_code == 201
    meal = saved.json()
    assert meal["label"] == meal["dish_name"] == "Rice bowl"
    assert meal["meal_time"] == f"{_DAY}T12:35:00"
    assert meal["has_image"] is False
    assert meal["filename"] is None
    assert meal["derived_diet_tags"] == []

    entry = (await authed_client.get(_ENTRY)).json()
    assert entry["id"] == meal["entry_id"]
    assert entry["schema_version"] == 5
    assert entry["flare"] is None and entry["meals_complete"] is None
    assert entry["photos"] == [meal]

    photo = f"/api/v1/photos/{meal['id']}"
    assert (await authed_client.get(f"{photo}/file")).status_code == 404
    assert (await authed_client.get(f"{photo}/thumb")).status_code == 404
    analysis = (await authed_client.get(f"{photo}/analysis")).json()
    assert analysis["status"] == "confirmed"
    assert analysis["dish_name"] == "Rice bowl"
    assert analysis["ingredients"] == []
    added = await authed_client.post(f"{photo}/analysis/ingredients", json={"name": "rice"})
    assert added.status_code == 201
    assert added.json()["user_edited"] is True


@pytest.mark.usefixtures("memory_redis")
async def test_manual_meal_resets_completion_and_uses_the_active_ingredient_catalog(
    authed_client: AsyncClient,
) -> None:
    existing = await authed_client.post(
        "/api/v1/entries",
        json={
            "date": _DAY,
            "sick": False,
            "diet_risk": "",
            "supplements": "",
            "flare": False,
            "meals_complete": True,
        },
    )
    assert existing.status_code == 201
    assert (await authed_client.get(_ENTRY)).json()["photos"] == []
    milk = await authed_client.post(
        "/api/v1/dietary-ingredients", json={"canonical_name": "milk", "contains_dairy": True}
    )
    assert milk.status_code == 201
    saved = await authed_client.post(
        _MANUAL, json={**_MEAL, "ingredients": [" Milk ", "milk", "rice milk", "quinoa"]}
    )
    assert saved.status_code == 201
    meal = saved.json()
    assert meal["derived_diet_tags"] == ["dairy"]
    analysis_url = f"/api/v1/photos/{meal['id']}/analysis"
    analysis = (await authed_client.get(analysis_url)).json()
    assert analysis["status"] == "confirmed"
    ingredients = {row["name"]: row for row in analysis["ingredients"]}
    assert len(analysis["ingredients"]) == 3
    assert all(row["user_edited"] for row in ingredients.values())
    assert ingredients["Milk"]["canonical_name"] == "milk"
    assert ingredients["Milk"]["contains_dairy"] is True
    assert ingredients["rice milk"]["contains_dairy"] is None
    assert ingredients["quinoa"]["canonical_name"] is None

    entry = (await authed_client.get(_ENTRY)).json()
    assert entry["id"] == existing.json()["id"]
    assert entry["flare"] is False and entry["meals_complete"] is None
    assert entry["photos"] == [meal]
    assert entry["photo_derived_flags"] == ["dairy"]

    # A retry cannot reconstruct a manual dish and must leave the saved analysis intact.
    assert (await authed_client.put(f"{analysis_url}/retry")).status_code == 400
    assert (await authed_client.get(analysis_url)).json() == analysis


async def test_manual_meal_can_be_hidden_relogged_and_deleted(authed_client: AsyncClient) -> None:
    saved = await authed_client.post(_MANUAL, json={**_MEAL, "ingredients": ["rice"]})
    assert saved.status_code == 201
    source = saved.json()
    photo = f"/api/v1/photos/{source['id']}"
    recent = (await authed_client.get("/api/v1/meals/recent?q=rice")).json()
    assert recent[0]["source_photo_id"] == source["id"]
    assert recent[0]["ingredients"] == ["rice"]
    assert recent[0]["has_image"] is False

    cloned = await authed_client.post(
        "/api/v1/entries/2026-03-20/meals/clone", json={"source_photo_id": source["id"]}
    )
    assert cloned.status_code == 201
    copy = cloned.json()
    assert copy["meal_id"] != source["meal_id"]
    assert copy["label"] == copy["dish_name"] == "Rice bowl"
    assert copy["has_image"] is False

    hidden = await authed_client.patch(photo, json={"hidden": True})
    assert hidden.status_code == 200 and hidden.json()["hidden_at"] is not None
    assert [p["id"] for p in (await authed_client.get("/api/v1/photos")).json()] == [copy["id"]]
    assert (await authed_client.delete(photo)).status_code == 204
    assert (await authed_client.get(f"{photo}/analysis")).status_code == 404
    analysis = await authed_client.get(f"/api/v1/photos/{copy['id']}/analysis")
    assert analysis.json()["dish_name"] == "Rice bowl"
    assert analysis.json()["ingredients"][0]["name"] == "rice"


@pytest.mark.usefixtures("memory_redis")
async def test_another_user_cannot_read_or_change_a_manual_meal(
    authed_client: AsyncClient, async_db: AsyncSession
) -> None:
    saved = await authed_client.post(_MANUAL, json={**_MEAL, "ingredients": ["rice"]})
    assert saved.status_code == 201
    source_id = saved.json()["id"]
    photo = f"/api/v1/photos/{source_id}"
    answers = {"flare": True, "meals_complete": False}
    assert (await authed_client.put(_ENTRY, json=answers)).status_code == 200
    assert (await authed_client.get(_ENTRY)).status_code == 200
    matrix = f"/api/v1/analytics/feature-matrix?start={_DAY}&end={_DAY}"
    assert (await authed_client.get(matrix)).json()["data"][0]["flare"] is True

    other = await signup_client(async_db, "other@example.com")
    try:
        assert (await other.get(_ENTRY)).status_code == 404
        assert (await other.put(_ENTRY, json=answers)).status_code == 404
        assert (await other.get("/api/v1/entries")).json() == []
        row = (await other.get(matrix)).json()["data"][0]
        assert row["flare"] is None and row["meals_complete"] is None
        assert (await other.get("/api/v1/meals/recent")).json() == []
        assert (await other.get(f"{photo}/analysis")).status_code == 404
        assert (await other.patch(photo, json={"hidden": True})).status_code == 404
        clone = await other.post(f"{_ENTRY}/meals/clone", json={"source_photo_id": source_id})
        assert clone.status_code == 404
        assert (await other.delete(photo)).status_code == 404
    finally:
        await other.aclose()


@pytest.mark.usefixtures("memory_redis")
@pytest.mark.parametrize("answer", [True, False])
async def test_meal_membership_changes_reset_only_the_affected_day(
    authed_client: AsyncClient, async_db: AsyncSession, answer: bool
) -> None:
    other_day = "/api/v1/entries/2026-03-20"
    for day in (_ENTRY, other_day):
        created = await authed_client.post(
            "/api/v1/entries",
            json={
                "date": day.split("/")[-1],
                "schema_version": 4,
                "sick": False,
                "diet_risk": "",
                "supplements": "",
                "flare": True,
                "meals_complete": answer,
            },
        )
        assert created.status_code == 201
        assert (await authed_client.get(day)).json()["meals_complete"] is answer

    saved = await authed_client.post(_MANUAL, json=_MEAL)
    assert saved.status_code == 201
    source_id = saved.json()["id"]
    source = f"/api/v1/photos/{source_id}"
    assert (await authed_client.get(_ENTRY)).json()["meals_complete"] is None
    assert (await authed_client.put(_ENTRY, json={"meals_complete": answer})).status_code == 200

    # Hiding a meal only changes profile visibility. Its journal placement remains.
    edited = await authed_client.patch(source, json={"hidden": True, "label": "Lunch"})
    assert edited.status_code == 200
    added = await authed_client.post(f"{source}/analysis/ingredients", json={"name": "rice"})
    assert added.status_code == 201
    assert (await authed_client.get(_ENTRY)).json()["meals_complete"] is answer
    assert (await authed_client.get(other_day)).json()["meals_complete"] is answer

    invalid = await authed_client.post(f"{other_day}/meals/clone", json={"source_photo_id": -1})
    assert invalid.status_code == 404
    assert (await authed_client.get(other_day)).json()["meals_complete"] is answer
    cloned = await authed_client.post(
        f"{other_day}/meals/clone", json={"source_photo_id": source_id}
    )
    assert cloned.status_code == 201
    assert (await authed_client.get(other_day)).json()["meals_complete"] is None
    assert (await authed_client.get(_ENTRY)).json()["meals_complete"] is answer

    assert (await authed_client.delete(source)).status_code == 204
    # The test suite reuses one ORM session. A new request must see the stored
    # placements, not a loaded relationship retained from an earlier request.
    async_db.expire_all()
    entry = (await authed_client.get(_ENTRY)).json()
    assert entry["photos"] == []
    assert entry["meals_complete"] is None
    assert entry["flare"] is True and entry["schema_version"] == 4


@pytest.mark.usefixtures("memory_redis")
async def test_manual_ingredient_edits_refresh_day_and_discard_obsolete_matches(
    authed_client: AsyncClient, async_db: AsyncSession
) -> None:
    bread = {
        "canonical_name": "bread",
        "histamine_score": 2,
        "fodmap_oligos": "high",
        "fodmap_fructose": "moderate",
        "fodmap_polyols": "low",
        "fodmap_lactose": "low",
        "contains_gluten": True,
        "contains_dairy": False,
    }
    assert (await authed_client.post("/api/v1/dietary-ingredients", json=bread)).status_code == 201
    meal = (await authed_client.post(_MANUAL, json=_MEAL)).json()
    analysis = f"/api/v1/photos/{meal['id']}/analysis"
    matrix = f"/api/v1/analytics/feature-matrix?start={_DAY}&end={_DAY}"

    async def has_gluten(expected: bool) -> None:
        async_db.expire_all()
        flags = (await authed_client.get(_ENTRY)).json()["photo_derived_flags"]
        assert ("gluten" in flags) is expected
        row = (await authed_client.get(matrix)).json()["data"][0]
        assert bool(row["gluten_exposure"]) is expected

    await has_gluten(False)
    approximate = await authed_client.post(f"{analysis}/ingredients", json={"name": "rice bread"})
    assert approximate.status_code == 201
    assert all(approximate.json()[key] is None for key in bread)
    saved = await authed_client.post(f"{analysis}/ingredients", json={"name": "bread"})
    assert saved.status_code == 201
    url = f"/api/v1/ingredients/{saved.json()['id']}"
    await has_gluten(True)
    renamed = await authed_client.put(url, json={"name": "quinoa"})
    assert renamed.status_code == 200
    assert all(renamed.json()[key] is None for key in bread)
    await has_gluten(False)
    matched = await authed_client.put(url, json={"name": "Bread"})
    assert all(matched.json()[key] == value for key, value in bread.items())
    await has_gluten(True)
    for confirmed in (True, False):
        response = await authed_client.put(
            f"{analysis}/dietary-confirm", json={"gluten_free_confirmed": confirmed}
        )
        assert response.status_code == 200
        await has_gluten(not confirmed)
    assert (await authed_client.delete(url)).status_code == 204
    await has_gluten(False)
