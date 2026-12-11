"""Stored JPEGs for screens: small copies, browser caching, no database connection held.

A storage key identifies its bytes. SKU photo uploads and logos refuse to overwrite a key, the
curated import names keys after their content, and derived copies use a separate namespace.
So versions, ETags and the names of small copies come from the key alone, without reading
storage. A new way to write a photo must use a new key.
"""

from __future__ import annotations

import hashlib
import logging
import threading
from pathlib import Path
from tempfile import NamedTemporaryFile
from typing import Literal, Optional

from anyio import CapacityLimiter, to_thread
from fastapi import HTTPException
from fastapi.responses import Response
from sqlalchemy.ext.asyncio import AsyncSession

from app.services.object_storage import overwrite_bytes, read_bytes, tenant_storage_ref
from f0rge_core.exceptions import NotFoundError
from f0rge_storage.images import resize_image

logger = logging.getLogger(__name__)

ImageSize = Literal["thumb", "card"]
_LONGEST_EDGE: dict[ImageSize, int] = {"thumb": 160, "card": 640}

# Separate worker threads: a slow bucket must not use up asyncio's default pool, which every
# sign-in check needs. Together they match the connections ``object_storage`` keeps open.
_READS = CapacityLimiter(12)
# A page of new photos holds at most 4 originals in memory and resizes one at a time.
_NEW_COPIES = CapacityLimiter(4)
_RESIZE = threading.Lock()


def keys_digest(*storage_keys: str) -> str:
    return hashlib.sha256("\n".join(storage_keys).encode()).hexdigest()


async def serve_stored_image(
    db: AsyncSession,
    storage_key: Optional[str],
    not_found_message: str,
    *,
    size: Optional[ImageSize] = None,
    immutable: bool = False,
    if_none_match: Optional[str] = None,
) -> Response:
    """The stored JPEG, or a small copy of it, for a caller that only read from ``db``.

    Pass ``immutable`` only when the URL changes with the image. The browser's private
    HTTP cache is shared across sign-ins on the same origin, so vary by the bearer credential.
    """
    if not storage_key:
        raise NotFoundError(not_found_message)
    etag = f'"{keys_digest(storage_key)[:32]}{"-" + size if size else ""}"'
    headers = {
        "Cache-Control": "private, max-age=31536000, immutable"
        if immutable
        else "private, no-cache",
        "ETag": etag,
        "Vary": "Authorization",
    }
    tags = {tag.strip().removeprefix("W/") for tag in (if_none_match or "").split(",")}
    if etag in tags or "*" in tags:
        return Response(status_code=304, headers=headers)
    # Nothing was written: this only ends the read transaction, which gives the connection back
    # to the pool while storage answers. The session keeps its tenant for its own cleanup.
    await db.commit()
    try:
        data = await _load(storage_key, size)
    except FileNotFoundError as exc:
        raise NotFoundError(not_found_message) from exc
    return Response(content=data, media_type="image/jpeg", headers=headers)


async def _load(storage_key: str, size: Optional[ImageSize]) -> bytes:
    if size is None:
        return await to_thread.run_sync(read_bytes, storage_key, limiter=_READS)
    edge = _LONGEST_EDGE[size]
    copy_path = f"derived/{keys_digest(storage_key)}-{edge}.jpg"
    try:
        data = await to_thread.run_sync(read_bytes, tenant_storage_ref(copy_path), limiter=_READS)
        # Regenerate incomplete copies left by a previous write.
        if data.endswith(b"\xff\xd9"):
            return data
    except FileNotFoundError:
        pass
    return await to_thread.run_sync(_make_copy, storage_key, copy_path, edge, limiter=_NEW_COPIES)


def _make_copy(storage_key: str, copy_path: str, longest_edge: int) -> bytes:
    original = read_bytes(storage_key)
    try:
        with _RESIZE:
            small = resize_image(original, longest_edge)
    except Exception as exc:
        logger.warning("Could not resize stored photo", exc_info=True)
        raise HTTPException(
            status_code=500,
            detail="Stored photo could not be resized",
            headers={"Cache-Control": "no-store"},
        ) from exc
    try:
        _save_copy(copy_path, small)
    except Exception:
        logger.warning("Could not store the small copy of %s", storage_key, exc_info=True)
    return small


def _save_copy(relative_path: str, data: bytes) -> None:
    target = Path(tenant_storage_ref(relative_path))
    if not target.is_absolute():
        # S3 publishes a whole object atomically. Concurrent resizes use the same source.
        overwrite_bytes(str(target), data)
        return
    # Readers see either the previous file or a complete JPEG, including after a worker crash.
    target.parent.mkdir(parents=True, exist_ok=True)
    with NamedTemporaryFile(dir=target.parent, delete=False) as handle:
        temp = Path(handle.name)
        try:
            handle.write(data)
            handle.close()
            temp.replace(target)
        finally:
            temp.unlink(missing_ok=True)
