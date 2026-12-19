"""S3 catalogue SKUs API tests."""

from __future__ import annotations

from tests.conftest import authenticate_as, create_test_staff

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


async def test_till_cannot_create_sku(
    async_client: AsyncClient,
    owner_client: AsyncClient,
) -> None:
    await create_test_staff(
        owner_client,
        **{
            "email": "till-skus@example.com",
            "password": "till-password",
            "role": "till",
        },
    )

    async_client.cookies.clear()
    async_client.headers.pop("Authorization", None)
    login_resp = await authenticate_as(async_client, "till-skus@example.com")
    assert login_resp.status_code == 200

    list_resp = await async_client.get("/api/v1/skus")
    assert list_resp.status_code == 200

    post_resp = await async_client.post(
        "/api/v1/skus",
        json={
            "our_ref": "VEL-TILL",
            "our_barcode": "BAR-TILL",
            "name": "Till item",
            "design": "Till design",
            "fabric": "Till fabric",
        },
    )
    assert post_resp.status_code == 403


async def test_books_can_list_but_not_create_sku(
    async_client: AsyncClient,
    owner_client: AsyncClient,
) -> None:
    await create_test_staff(
        owner_client,
        **{
            "email": "books-skus@example.com",
            "password": "books-password",
            "role": "books",
        },
    )

    async_client.cookies.clear()
    async_client.headers.pop("Authorization", None)
    login_resp = await authenticate_as(async_client, "books-skus@example.com")
    assert login_resp.status_code == 200

    list_resp = await async_client.get("/api/v1/skus")
    assert list_resp.status_code == 200

    post_resp = await async_client.post(
        "/api/v1/skus",
        json={
            "our_ref": "VEL-BOOKS",
            "our_barcode": "BAR-BOOKS",
            "name": "Books item",
            "design": "Books design",
            "fabric": "Books fabric",
        },
    )
    assert post_resp.status_code == 403


async def test_unauthenticated_catalogue_routes_return_401(async_client: AsyncClient) -> None:
    assert (await async_client.get("/api/v1/skus")).status_code == 401
    post_resp = await async_client.post(
        "/api/v1/skus",
        json={
            "our_ref": "VEL-UNAUTH",
            "our_barcode": "BAR-UNAUTH",
            "name": "No auth",
            "design": "X",
            "fabric": "Y",
        },
    )
    assert post_resp.status_code == 401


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


async def _kramerville_id(client: AsyncClient) -> str:
    resp = await client.get("/api/v1/locations")
    assert resp.status_code == 200
    for loc in resp.json():
        if loc["name"] == "Kramerville":
            return loc["id"]
    raise AssertionError("Kramerville not found")


async def test_patch_identity_fields_succeeds(owner_client: AsyncClient) -> None:
    create_resp = await owner_client.post(
        "/api/v1/skus",
        json={
            "our_ref": "VEL-ID-001",
            "our_barcode": "BAR-ID-001",
            "name": "Original name",
            "design": "Original design",
            "fabric": "Original fabric",
        },
    )
    assert create_resp.status_code == 201
    sku_id = create_resp.json()["id"]

    patch_resp = await owner_client.patch(
        f"/api/v1/skus/{sku_id}",
        json={
            "name": "Updated name",
            "our_ref": "VEL-ID-001-NEW",
            "our_barcode": "BAR-ID-001-NEW",
        },
    )
    assert patch_resp.status_code == 200
    body = patch_resp.json()
    assert body["name"] == "Updated name"
    assert body["our_ref"] == "VEL-ID-001-NEW"
    assert body["our_barcode"] == "BAR-ID-001-NEW"


async def test_patch_duplicate_our_ref_returns_409(owner_client: AsyncClient) -> None:
    first = await owner_client.post(
        "/api/v1/skus",
        json={
            "our_ref": "VEL-DUP-REF-A",
            "our_barcode": "BAR-DUP-REF-A",
            "name": "First",
            "design": "Dup design A",
            "fabric": "Dup fabric A",
        },
    )
    assert first.status_code == 201

    second = await owner_client.post(
        "/api/v1/skus",
        json={
            "our_ref": "VEL-DUP-REF-B",
            "our_barcode": "BAR-DUP-REF-B",
            "name": "Second",
            "design": "Dup design B",
            "fabric": "Dup fabric B",
        },
    )
    assert second.status_code == 201
    sku_id = second.json()["id"]

    dup = await owner_client.patch(
        f"/api/v1/skus/{sku_id}",
        json={"our_ref": "VEL-DUP-REF-A"},
    )
    assert dup.status_code == 409


async def test_patch_duplicate_design_fabric_returns_409(owner_client: AsyncClient) -> None:
    first = await owner_client.post(
        "/api/v1/skus",
        json={
            "our_ref": "VEL-DUP-DF-A",
            "our_barcode": "BAR-DUP-DF-A",
            "name": "First",
            "design": "Wave",
            "fabric": "Velvet blue",
        },
    )
    assert first.status_code == 201

    second = await owner_client.post(
        "/api/v1/skus",
        json={
            "our_ref": "VEL-DUP-DF-B",
            "our_barcode": "BAR-DUP-DF-B",
            "name": "Second",
            "design": "Other design",
            "fabric": "Other fabric",
        },
    )
    assert second.status_code == 201
    sku_id = second.json()["id"]

    dup = await owner_client.patch(
        f"/api/v1/skus/{sku_id}",
        json={"design": "wave", "fabric": "VELVET BLUE"},
    )
    assert dup.status_code == 409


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


async def test_delete_sku_with_opening_stock_returns_409(owner_client: AsyncClient) -> None:
    location_id = await _kramerville_id(owner_client)
    create_resp = await owner_client.post(
        "/api/v1/skus",
        json={
            "our_ref": "VEL-DEL-STOCK",
            "our_barcode": "BAR-DEL-STOCK",
            "name": "Stocked item",
            "design": "Stock design",
            "fabric": "Stock fabric",
            "opening_location_id": location_id,
            "opening_qty": 3,
            "opening_unit_cost_zar": "50.00",
        },
    )
    assert create_resp.status_code == 201
    sku_id = create_resp.json()["id"]

    delete_resp = await owner_client.delete(f"/api/v1/skus/{sku_id}")
    assert delete_resp.status_code == 409


async def test_unauthenticated_delete_returns_401(async_client: AsyncClient) -> None:
    sku_id = "00000000-0000-0000-0000-000000000001"
    delete_resp = await async_client.delete(f"/api/v1/skus/{sku_id}")
    assert delete_resp.status_code == 401


async def test_till_cannot_patch_identity_or_delete(
    async_client: AsyncClient,
    owner_client: AsyncClient,
) -> None:
    create_resp = await owner_client.post(
        "/api/v1/skus",
        json={
            "our_ref": "VEL-TILL-PATCH",
            "our_barcode": "BAR-TILL-PATCH",
            "name": "Till patch target",
            "design": "Till patch design",
            "fabric": "Till patch fabric",
        },
    )
    assert create_resp.status_code == 201
    sku_id = create_resp.json()["id"]

    await create_test_staff(
        owner_client,
        **{
            "email": "till-patch-skus@example.com",
            "password": "till-password",
            "role": "till",
        },
    )

    async_client.cookies.clear()
    async_client.headers.pop("Authorization", None)
    login_resp = await authenticate_as(async_client, "till-patch-skus@example.com")
    assert login_resp.status_code == 200

    patch_resp = await async_client.patch(
        f"/api/v1/skus/{sku_id}",
        json={"name": "Till rename"},
    )
    assert patch_resp.status_code == 403

    delete_resp = await async_client.delete(f"/api/v1/skus/{sku_id}")
    assert delete_resp.status_code == 403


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


async def test_storefront_hidden_is_read_and_toggled_with_catalogue_mutate(
    owner_client: AsyncClient, async_client: AsyncClient
) -> None:
    created = await owner_client.post(
        "/api/v1/skus",
        json={
            "our_ref": "VEL-HIDE",
            "our_barcode": "BAR-HIDE",
            "name": "Hidden sofa",
            "design": "Hide design",
            "fabric": "Hide fabric",
        },
    )
    assert created.status_code == 201
    assert created.json()["storefront_hidden"] is False
    sku_id = created.json()["id"]

    hidden = await owner_client.patch(f"/api/v1/skus/{sku_id}", json={"storefront_hidden": True})
    assert hidden.status_code == 200
    assert hidden.json()["storefront_hidden"] is True
    assert (await owner_client.get(f"/api/v1/skus/{sku_id}")).json()["storefront_hidden"] is True
    null = await owner_client.patch(f"/api/v1/skus/{sku_id}", json={"storefront_hidden": None})
    assert null.status_code == 400

    await create_test_staff(
        owner_client, email="till-hide@example.com", password="till-password", role="till"
    )
    async_client.cookies.clear()
    async_client.headers.pop("Authorization", None)
    assert (await authenticate_as(async_client, "till-hide@example.com")).status_code == 200
    forbidden = await async_client.patch(
        f"/api/v1/skus/{sku_id}", json={"storefront_hidden": False}
    )
    assert forbidden.status_code == 403
