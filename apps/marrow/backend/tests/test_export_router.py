"""HTTP-level tests for the export router."""

from __future__ import annotations

import csv
import io

import pytest
from httpx import AsyncClient


async def test_export_csv_unauthenticated_401(async_client: AsyncClient) -> None:
    resp = await async_client.get("/api/v1/export/feature-matrix.csv")
    assert resp.status_code == 401


async def test_analytics_matrix_unauthenticated_401(async_client: AsyncClient) -> None:
    resp = await async_client.get("/api/v1/analytics/feature-matrix")
    assert resp.status_code == 401


async def test_analytics_matrix_authenticated_returns_page(authed_client: AsyncClient) -> None:
    resp = await authed_client.get("/api/v1/analytics/feature-matrix")
    assert resp.status_code == 200
    body = resp.json()
    assert "data" in body
    assert "total" in body


@pytest.mark.usefixtures("memory_redis")
async def test_day_confirmations_export_false_separately_from_unanswered(
    authed_client: AsyncClient,
) -> None:
    base = {"diet_risk": "", "supplements": "", "sick": False}
    for day, answers in [
        ("2026-04-01", {"flare": False, "meals_complete": True}),
        ("2026-04-02", {"flare": True, "meals_complete": False}),
        ("2026-04-03", {}),
    ]:
        created = await authed_client.post("/api/v1/entries", json={**base, "date": day, **answers})
        assert created.status_code == 201

    bounds = {"start": "2026-04-01", "end": "2026-04-04"}
    page = await authed_client.get("/api/v1/analytics/feature-matrix", params=bounds)
    assert page.status_code == 200
    assert page.headers["X-Feature-Schema-Version"] == "5"
    assert {"flare", "meals_complete"} <= set(page.json()["columns"])
    first, second, unanswered, missing = page.json()["data"]
    assert first["flare"] is False and first["meals_complete"] is True
    assert second["flare"] is True and second["meals_complete"] is False
    for row in (unanswered, missing):
        assert row["flare"] is None
        assert row["meals_complete"] is None

    download = await authed_client.get("/api/v1/export/feature-matrix.csv", params=bounds)
    assert download.status_code == 200
    assert download.headers["X-Feature-Schema-Version"] == "5"
    rows = csv.DictReader(io.StringIO(download.text))
    assert [(row["flare"], row["meals_complete"]) for row in rows] == [
        ("False", "True"),
        ("True", "False"),
        ("", ""),
        ("", ""),
    ]
