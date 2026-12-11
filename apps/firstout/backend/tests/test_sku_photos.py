"""Small, cached product photos: sizes, versions, headers and storage traffic."""

from __future__ import annotations

import hashlib
import io
from collections import Counter
from uuid import UUID, uuid4

import pytest
import sqlalchemy as sa
from botocore.exceptions import ClientError
from PIL import Image

from app.config import settings
from app.crud.sku import SKU_PHOTO_KEY_COLUMNS
from app.models.sku import Sku
from app.services import object_storage
from app.services.skus import photo_version
from f0rge_db.organisation import tenant_id_ctx
from tests.conftest import authenticate_as, create_test_staff

IMMUTABLE = "private, max-age=31536000, immutable"
REVALIDATE = "private, no-cache"


def jpeg(width: int, height: int, colour=(120, 80, 40)) -> bytes:
    buffer = io.BytesIO()
    Image.new("RGB", (width, height), colour).save(buffer, format="JPEG")
    return buffer.getvalue()


def dimensions(data: bytes) -> tuple[int, int]:
    image = Image.open(io.BytesIO(data))
    assert image.format == "JPEG"
    return image.size


class FakeBucket:
    """The S3 calls ObjectStorage makes, kept in memory and counted."""

    def __init__(self) -> None:
        self.objects: dict[str, bytes] = {}
        self.calls: Counter[str] = Counter()
        self.put_error: Exception | None = None

    def _missing(self, operation: str) -> ClientError:
        return ClientError({"Error": {"Code": "NoSuchKey"}}, operation)

    def get_object(self, *, Bucket: str, Key: str) -> dict:
        self.calls["get"] += 1
        if Key not in self.objects:
            raise self._missing("GetObject")
        return {"Body": io.BytesIO(self.objects[Key])}

    def head_object(self, *, Bucket: str, Key: str) -> dict:
        self.calls["head"] += 1
        if Key not in self.objects:
            raise self._missing("HeadObject")
        return {}

    def put_object(self, *, Bucket: str, Key: str, Body: bytes) -> None:
        self.calls["put"] += 1
        if self.put_error is not None:
            raise self.put_error
        self.objects[Key] = Body

    def taken(self) -> dict[str, int]:
        calls, self.calls = dict(self.calls), Counter()
        return calls


@pytest.fixture
def bucket(monkeypatch) -> FakeBucket:
    fake = FakeBucket()
    monkeypatch.setattr(settings, "bucket_name", "synthetic")
    monkeypatch.setattr(settings, "aws_access_key_id", "synthetic")
    monkeypatch.setattr(settings, "aws_secret_access_key", "synthetic")
    monkeypatch.setattr(settings, "aws_endpoint_url_s3", "https://storage.synthetic.invalid")
    monkeypatch.setattr(object_storage, "_s3_client", lambda: fake)
    return fake


async def create_sku(client) -> str:
    ref = uuid4().hex[:12]
    created = await client.post(
        "/api/v1/skus",
        json={
            "our_ref": f"PH-{ref}",
            "our_barcode": f"PH-{ref}",
            "name": f"Photo {ref}",
            "design": ref,
            "fabric": "Oak",
        },
    )
    assert created.status_code == 201, created.text
    assert created.json()["photo_version"] is None
    return created.json()["id"]


async def upload(client, sku_id: str, data: bytes) -> dict:
    response = await client.post(
        f"/api/v1/skus/{sku_id}/photo", files={"photo": ("photo.jpg", data, "image/jpeg")}
    )
    assert response.status_code == 200, response.text
    return response.json()


async def set_keys(client, sku_id: str, **keys) -> str:
    """Point the SKU at stored photos, as the curated import does, and return the version."""
    sku = await client.test_db.get(Sku, UUID(sku_id))
    for column, key in keys.items():
        setattr(sku, column, key)
    await client.test_db.flush()
    return (await client.get(f"/api/v1/skus/{sku_id}")).json()["photo_version"]


@pytest.mark.parametrize("storage", ["disk", "bucket"])
async def test_sizes_never_upscale(owner_client, request, storage) -> None:
    if storage == "bucket":
        request.getfixturevalue("bucket")
    wide, small = await create_sku(owner_client), await create_sku(owner_client)
    await upload(owner_client, wide, jpeg(2400, 1200))
    await upload(owner_client, small, jpeg(100, 50))

    async def size(sku_id: str, query: str = "") -> tuple[int, int]:
        response = await owner_client.get(f"/api/v1/skus/{sku_id}/photo{query}")
        assert response.status_code == 200, response.text
        assert response.headers["content-type"] == "image/jpeg"
        return dimensions(response.content)

    for _ in range(2):  # First made, then read back from storage.
        assert await size(wide) == (2048, 1024)
        assert await size(wide, "?size=card") == (640, 320)
        assert await size(wide, "?size=thumb") == (160, 80)
        assert await size(small, "?size=card") == (100, 50)
        assert await size(small, "?size=thumb") == (100, 50)
    assert (await owner_client.get(f"/api/v1/skus/{wide}/photo?size=huge")).status_code == 422


async def test_small_copy_is_made_once_for_a_legacy_key_and_304_reads_nothing(
    owner_client, bucket
) -> None:
    sku_id = await create_sku(owner_client)
    bucket.objects["skus/legacy.jpg"] = jpeg(1000, 1000)
    version = await set_keys(owner_client, sku_id, photo_storage_key="skus/legacy.jpg")
    url = f"/api/v1/skus/{sku_id}/photo?size=thumb&v={version}"

    first = await owner_client.get(url)
    # A missed copy, the original, then one put of the new copy.
    assert bucket.taken() == {"get": 2, "put": 1}
    (copy_key,) = set(bucket.objects) - {"skus/legacy.jpg"}
    assert copy_key.startswith(f"tenants/{tenant_id_ctx.get()}/derived/")

    second = await owner_client.get(url)
    assert second.content == first.content == bucket.objects[copy_key]
    assert bucket.taken() == {"get": 1}

    etag = first.headers["etag"]
    for sent in (etag, f"W/{etag}", f'"other", {etag}', "*"):
        cached = await owner_client.get(url, headers={"If-None-Match": sent})
        assert (cached.status_code, cached.content) == (304, b"")
        assert cached.headers["etag"] == etag
        assert cached.headers["cache-control"] == IMMUTABLE
        assert "authorization" in cached.headers["vary"].lower()
    assert bucket.taken() == {}

    # Another size of the same photo is another image.
    other = await owner_client.get(
        f"/api/v1/skus/{sku_id}/photo?size=card", headers={"If-None-Match": etag}
    )
    assert other.status_code == 200
    assert other.headers["etag"] != etag


async def test_browser_keeps_an_image_only_under_its_current_version(owner_client) -> None:
    sku_id = await create_sku(owner_client)
    version = (await upload(owner_client, sku_id, jpeg(300, 300)))["photo_version"]
    url = f"/api/v1/skus/{sku_id}/photo"
    for query, expected in (
        (f"?v={version}", IMMUTABLE),
        (f"?size=thumb&v={version}", IMMUTABLE),
        ("", REVALIDATE),
        ("?size=thumb", REVALIDATE),
        ("?v=", REVALIDATE),
        ("?v=stale", REVALIDATE),
    ):
        response = await owner_client.get(url + query)
        assert response.status_code == 200
        assert response.headers["cache-control"] == expected, query
        assert response.headers["etag"]
        assert "authorization" in response.headers["vary"].lower()


async def test_every_photo_change_gives_a_new_version_and_new_small_copies(
    owner_client, bucket
) -> None:
    sku_id = await create_sku(owner_client)
    uploaded = await upload(owner_client, sku_id, jpeg(400, 200))
    versions = [uploaded["photo_version"]]
    old_thumb = f"/api/v1/skus/{sku_id}/photo?size=thumb&v={versions[0]}"
    assert dimensions((await owner_client.get(old_thumb)).content) == (160, 80)

    for name, height in (("a", 400), ("b", 400), ("c", 400), ("s", 800), ("d", 100), ("e", 200)):
        bucket.objects[f"skus/{name}.jpg"] = jpeg(400, height)
    versions += [
        await set_keys(owner_client, sku_id, setting_photo_storage_key="skus/s.jpg"),
        await set_keys(
            owner_client, sku_id, gallery_photo_keys=["skus/a.jpg", "skus/b.jpg", "skus/c.jpg"]
        ),
        await set_keys(
            owner_client, sku_id, gallery_photo_keys=["skus/b.jpg", "skus/a.jpg", "skus/c.jpg"]
        ),
        await set_keys(owner_client, sku_id, detail_photo_storage_key="skus/d.jpg"),
        await set_keys(owner_client, sku_id, second_detail_photo_storage_key="skus/e.jpg"),
    ]
    assert None not in versions
    assert len(set(versions)) == len(versions)

    replaced = await owner_client.get(old_thumb)
    assert dimensions(replaced.content) == (160, 160)
    assert replaced.headers["cache-control"] == REVALIDATE

    # Slots 1 to 6: gallery, setting, detail, second detail.
    heights = []
    for slot in range(1, 7):
        photo = await owner_client.get(f"/api/v1/skus/{sku_id}/photo?slot={slot}&size=thumb")
        heights.append(dimensions(photo.content)[1])
    assert heights == [160, 160, 160, 160, 40, 80]


async def test_missing_photos_are_404_and_any_staff_member_may_look(owner_client, bucket) -> None:
    sku_id = await create_sku(owner_client)
    url = f"/api/v1/skus/{sku_id}/photo"
    for query in ("", "?size=thumb"):
        for path in (url, f"/api/v1/skus/{uuid4()}/photo"):
            missing = await owner_client.get(path + query)
            assert missing.status_code == 404
            assert missing.json() == {"detail": "SKU photo not found"}
            assert "cache-control" not in missing.headers

    await set_keys(owner_client, sku_id, photo_storage_key="skus/gone.jpg")
    assert (await owner_client.get(f"{url}?size=thumb")).status_code == 404
    assert (await owner_client.get(url)).status_code == 404
    bucket.objects["skus/gone.jpg"] = jpeg(400, 400)
    assert (await owner_client.get(f"{url}?size=thumb&slot=2")).status_code == 404
    assert (await owner_client.get(f"{url}?size=thumb&slot=7")).status_code == 422

    etag = (await owner_client.get(f"{url}?size=thumb")).headers["etag"]
    await create_test_staff(owner_client, email="photo-till@example.com", role="till")
    assert (await authenticate_as(owner_client, "photo-till@example.com")).status_code == 200
    assert (await owner_client.get(f"{url}?size=thumb")).status_code == 200
    owner_client.headers.pop("Authorization")
    assert (await owner_client.get(f"{url}?size=thumb")).status_code == 401
    unsigned = await owner_client.get(f"{url}?size=thumb", headers={"If-None-Match": etag})
    assert unsigned.status_code == 401


async def test_copy_write_failure_returns_the_thumbnail_and_decode_failure_is_not_cached(
    owner_client, bucket
) -> None:
    sku_id = await create_sku(owner_client)
    bucket.objects["skus/x.jpg"] = jpeg(400, 400)
    await set_keys(owner_client, sku_id, photo_storage_key="skus/x.jpg")
    url = f"/api/v1/skus/{sku_id}/photo?size=thumb"

    bucket.put_error = RuntimeError("bucket is read-only")
    assert dimensions((await owner_client.get(url)).content) == (160, 160)
    assert set(bucket.objects) == {"skus/x.jpg"}

    bucket.put_error = None
    bucket.objects["skus/x.jpg"] = b"not an image"
    broken = await owner_client.get(url)
    assert broken.status_code == 500
    assert broken.headers["cache-control"] == "no-store"
    assert set(bucket.objects) == {"skus/x.jpg"}


async def test_bucket_repairs_an_incomplete_thumbnail(owner_client, bucket) -> None:
    sku_id = await create_sku(owner_client)
    original_key = "skus/synthetic.jpg"
    bucket.objects[original_key] = jpeg(400, 400)
    await set_keys(owner_client, sku_id, photo_storage_key=original_key)
    url = f"/api/v1/skus/{sku_id}/photo?size=thumb"
    whole = (await owner_client.get(url)).content
    (copy_key,) = set(bucket.objects) - {original_key}
    bucket.objects[copy_key] = whole[:50]
    bucket.taken()

    assert (await owner_client.get(url)).content == whole
    assert bucket.taken() == {"get": 2, "put": 1}
    assert (await owner_client.get(url)).content == whole
    assert bucket.taken() == {"get": 1}


async def test_half_written_local_copy_is_not_served(owner_client, tmp_path) -> None:
    sku_id = await create_sku(owner_client)
    await upload(owner_client, sku_id, jpeg(400, 400))
    url = f"/api/v1/skus/{sku_id}/photo?size=thumb"
    whole = (await owner_client.get(url)).content
    (copy,) = (tmp_path / "storage").rglob("derived/*.jpg")
    copy.write_bytes(whole[:50])
    assert (await owner_client.get(url)).content == whole
    assert copy.read_bytes() == whole


async def test_every_sku_response_carries_the_same_version(owner_client) -> None:
    sku_id = await create_sku(owner_client)
    uploaded = await upload(owner_client, sku_id, jpeg(300, 300))
    version = uploaded["photo_version"]
    assert version
    # The old frontend still reads these.
    assert uploaded["photo_storage_key"]
    assert uploaded["gallery_photo_count"] == 0

    ref = uploaded["our_ref"]
    listed = (await owner_client.get("/api/v1/skus", params={"q": ref})).json()
    overview = (await owner_client.get(f"/api/v1/skus/{sku_id}/overview")).json()
    (hit,) = (await owner_client.get("/api/v1/search", params={"q": ref})).json()["skus"]
    rows = await owner_client.post("/api/v1/record-workspaces/skus/query", json={"q": ref})
    assert rows.status_code == 200, rows.text
    assert hit["has_photo"] is True
    assert [
        listed[0]["photo_version"],
        overview["sku"]["photo_version"],
        hit["photo_version"],
        rows.json()["items"][0]["photo_version"],
    ] == [version] * 4

    row = (
        await owner_client.test_db.execute(
            sa.select(Sku.id, *SKU_PHOTO_KEY_COLUMNS).where(Sku.id == UUID(sku_id))
        )
    ).one()
    assert photo_version(row) == version


async def test_logo_is_revalidated_without_reading_storage(owner_client, bucket) -> None:
    url = "/api/v1/settings/logo"

    async def put_logo(colour) -> None:
        response = await owner_client.post(
            url, files={"logo": ("logo.jpg", jpeg(80, 40, colour), "image/jpeg")}
        )
        assert response.status_code == 200, response.text

    await put_logo((200, 0, 0))
    first = await owner_client.get(url)
    assert first.headers["cache-control"] == REVALIDATE
    etag = {"If-None-Match": first.headers["etag"]}
    bucket.taken()
    assert (await owner_client.get(url, headers=etag)).status_code == 304
    assert bucket.taken() == {}

    await put_logo((0, 0, 200))
    replaced = await owner_client.get(url, headers=etag)
    assert replaced.status_code == 200
    assert hashlib.sha256(replaced.content).digest() != hashlib.sha256(first.content).digest()
