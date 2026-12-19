"""S2 locations API tests."""

from __future__ import annotations


from httpx import AsyncClient


async def test_create_invalid_type_returns_422(owner_client: AsyncClient) -> None:
    resp = await owner_client.post(
        "/api/v1/locations",
        json={"name": "Invalid type", "type": "depot"},
    )
    assert resp.status_code == 422


async def test_rename_location(owner_client: AsyncClient) -> None:
    create_resp = await owner_client.post(
        "/api/v1/locations",
        json={"name": "Rename me", "type": "warehouse"},
    )
    assert create_resp.status_code == 201
    location_id = create_resp.json()["id"]

    patch_resp = await owner_client.patch(
        f"/api/v1/locations/{location_id}",
        json={"name": "Renamed warehouse"},
    )
    assert patch_resp.status_code == 200
    assert patch_resp.json()["name"] == "Renamed warehouse"


async def test_duplicate_active_name_returns_409(owner_client: AsyncClient) -> None:
    first_resp = await owner_client.post(
        "/api/v1/locations",
        json={"name": "Unique Place", "type": "showroom"},
    )
    assert first_resp.status_code == 201

    dup_resp = await owner_client.post(
        "/api/v1/locations",
        json={"name": "unique place", "type": "warehouse"},
    )
    assert dup_resp.status_code == 409


async def test_reuse_name_after_archive_succeeds(owner_client: AsyncClient) -> None:
    create_resp = await owner_client.post(
        "/api/v1/locations",
        json={"name": "Reusable Name", "type": "warehouse"},
    )
    assert create_resp.status_code == 201
    location_id = create_resp.json()["id"]

    archive_resp = await owner_client.patch(
        f"/api/v1/locations/{location_id}",
        json={"is_archived": True},
    )
    assert archive_resp.status_code == 200

    recreate_resp = await owner_client.post(
        "/api/v1/locations",
        json={"name": "Reusable Name", "type": "showroom"},
    )
    assert recreate_resp.status_code == 201
    assert recreate_resp.json()["name"] == "Reusable Name"
    assert recreate_resp.json()["type"] == "showroom"
    assert recreate_resp.json()["is_archived"] is False
