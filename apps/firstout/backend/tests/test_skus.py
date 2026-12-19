"""S3 catalogue SKUs API tests."""

from __future__ import annotations


from httpx import AsyncClient

from tests.catalogue_lists import ensure_categories


async def test_duplicate_our_barcode_returns_409(owner_client: AsyncClient) -> None:
    first = await owner_client.post(
        "/api/v1/skus",
        json={
            "our_ref": "VEL-004",
            "our_barcode": "BAR-DUP",
            "name": "Table",
            "design": "Round",
            "fabric": "Oak",
        },
    )
    assert first.status_code == 201

    dup = await owner_client.post(
        "/api/v1/skus",
        json={
            "our_ref": "VEL-005",
            "our_barcode": "BAR-DUP",
            "name": "Table 2",
            "design": "Square",
            "fabric": "Walnut",
        },
    )
    assert dup.status_code == 409


async def test_patch_category_set_and_clear(owner_client: AsyncClient) -> None:
    await ensure_categories(owner_client, "Dining", "Living")
    create_resp = await owner_client.post(
        "/api/v1/skus",
        json={
            "our_ref": "VEL-CAT-002",
            "our_barcode": "BAR-CAT-002",
            "name": "Side table",
            "design": "Round",
            "fabric": "Oak",
            "category": "Dining",
        },
    )
    assert create_resp.status_code == 201
    sku_id = create_resp.json()["id"]

    patch_resp = await owner_client.patch(
        f"/api/v1/skus/{sku_id}",
        json={"category": "Living"},
    )
    assert patch_resp.status_code == 200
    assert patch_resp.json()["category"] == "Living"

    clear_resp = await owner_client.patch(
        f"/api/v1/skus/{sku_id}",
        json={"category": None},
    )
    assert clear_resp.status_code == 200
    assert clear_resp.json()["category"] is None


async def test_delete_unused_sku_returns_204_then_get_404(owner_client: AsyncClient) -> None:
    create_resp = await owner_client.post(
        "/api/v1/skus",
        json={
            "our_ref": "VEL-DEL-001",
            "our_barcode": "BAR-DEL-001",
            "name": "Deletable",
            "design": "Delete design",
            "fabric": "Delete fabric",
        },
    )
    assert create_resp.status_code == 201
    sku_id = create_resp.json()["id"]

    delete_resp = await owner_client.delete(f"/api/v1/skus/{sku_id}")
    assert delete_resp.status_code == 204

    get_resp = await owner_client.get(f"/api/v1/skus/{sku_id}")
    assert get_resp.status_code == 404


async def test_blank_barcode_is_generated_without_changing_existing(
    owner_client: AsyncClient,
) -> None:
    await ensure_categories(owner_client, "Dining Room")
    existing = await owner_client.post(
        "/api/v1/skus",
        json={
            "our_ref": "KEEP-REF",
            "our_barcode": "csv:NEW-CHAIR",
            "name": "Existing chair",
            "design": "Keep design",
            "fabric": "Keep fabric",
        },
    )
    assert existing.status_code == 201
    existing_body = existing.json()

    created = await owner_client.post(
        "/api/v1/skus",
        json={
            "our_ref": "NEW-CHAIR",
            "name": "Moseli Dining Chair 58*54*79 cm",
            "design": "Dining Chair",
            "fabric": "Teddy - C01",
            "supplier_ref": "DC-23-11G",
            "category": "Dining Room",
            "carton_count": 1,
        },
    )
    assert created.status_code == 201
    created_body = created.json()
    assert created_body["our_barcode"] == "csv:NEW-CHAIR-2"
    assert created_body["supplier_ref"] == "DC-23-11G"

    again = await owner_client.get(f"/api/v1/skus/{existing_body['id']}")
    assert again.status_code == 200
    assert again.json()["our_barcode"] == "csv:NEW-CHAIR"
    assert again.json()["our_ref"] == "KEEP-REF"


async def test_unreadable_photo_returns_400(owner_client: AsyncClient) -> None:
    created = await owner_client.post(
        "/api/v1/skus",
        json={
            "our_ref": "PHOTO-BAD",
            "our_barcode": "BAR-PHOTO-BAD",
            "name": "Bad photo",
            "design": "Bad design",
            "fabric": "Bad fabric",
        },
    )
    assert created.status_code == 201
    photo_resp = await owner_client.post(
        f"/api/v1/skus/{created.json()['id']}/photo",
        files={"photo": ("notes.txt", b"not an image", "text/plain")},
    )
    assert photo_resp.status_code == 400
    assert "image" in photo_resp.json()["detail"].lower()
