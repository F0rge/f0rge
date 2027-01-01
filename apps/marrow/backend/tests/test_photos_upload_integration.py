"""Integration tests for ``PhotoService.upload`` exercising the real seams.

These tests intentionally do **not** monkeypatch ``save_photo`` or
``delete_photo``. The whole point of this file is to exercise the full
filesystem + DB path end-to-end against a real temporary photo dir, because a
prior mock-heavy suite ("test_photos_meal_time.py") was unable to catch
the 2026-05-16 ``FileExistsError`` regression on a stale orphan file.

Coverage map:
- A: happy path, sequential uploads write distinct files + DB rows.
- B: orphan file on disk (no DB row) does NOT collide with the next upload.
- C: commit failure cleans up the just-written file (no orphan left behind).
- D: background-analysis failure writes a short ``error_message`` (no traceback).
- E: credential resolution failure after commit does not fail the upload.
"""

from __future__ import annotations

import datetime
import io
import os
from collections.abc import AsyncIterator

import pytest
import pytest_asyncio
from fastapi import BackgroundTasks, UploadFile
from PIL import Image
from sqlalchemy import select
from sqlalchemy.ext.asyncio import AsyncSession, async_sessionmaker

from app.config import settings
from app.models.entry import Entry
from app.models.photo import Photo
from app.models.photo_analysis import PhotoAnalysis
from app.services.food_analysis_orchestrator import FoodAnalysisOrchestrator
from app.services.meal_tags import MealTagService
from app.services.photos import PhotoService


# ---------------------------------------------------------------------------
# Helpers
# ---------------------------------------------------------------------------


def _png_bytes() -> bytes:
    img = Image.new("RGB", (10, 10), color="blue")
    buf = io.BytesIO()
    img.save(buf, format="PNG")
    return buf.getvalue()


async def _make_entry(db: AsyncSession, day: datetime.date) -> Entry:
    entry = Entry(
        date=day,
        overall=2,
        bloating=0,
        stool_normal=True,
        joint_pain=0,
        neuro=0,
        sleep_quality=2,
        stress=1,
        diet_risk="normal",
        supplements="",
        sick=False,
        hot_shower=False,
    )
    db.add(entry)
    await db.commit()
    await db.refresh(entry)
    return entry


async def _upload(
    service: PhotoService,
    day: datetime.date,
) -> Photo:
    upload = UploadFile(filename="test.png", file=io.BytesIO(_png_bytes()))
    return await service.upload(
        entry_date=day,
        file=upload,
        label=None,
        meal_time=None,
        background_tasks=BackgroundTasks(),
    )


# ---------------------------------------------------------------------------
# Fixture: real on-disk storage, no monkeypatched collaborators
# ---------------------------------------------------------------------------


@pytest_asyncio.fixture
async def real_storage(tmp_path, monkeypatch: pytest.MonkeyPatch) -> AsyncIterator[None]:
    """Redirect ``photo_dir`` to a tmp directory.

    Critically, this fixture does NOT monkeypatch ``save_photo`` or
    ``delete_photo``. Those are the seams under test — mocking them is the bug
    this test file exists to prevent (see ``feedback_no_mocks_at_seam_under_test.md``).
    """
    photo_dir = tmp_path / "photos"
    photo_dir.mkdir()
    monkeypatch.setattr(settings, "photo_dir", str(photo_dir))
    monkeypatch.setattr(settings, "food_analysis_enabled", False)
    monkeypatch.setattr(settings, "openrouter_api_key", "")
    yield


# ---------------------------------------------------------------------------
# Test A — happy path: three sequential uploads
# ---------------------------------------------------------------------------


async def test_sequential_uploads_write_files_and_db_rows(
    async_db: AsyncSession, real_storage: None
) -> None:
    day = datetime.date(2026, 5, 16)
    await _make_entry(async_db, day)
    service = PhotoService(async_db, FoodAnalysisOrchestrator(), MealTagService(async_db))

    photos = [await _upload(service, day) for _ in range(3)]

    # Expected filename progression.
    expected = [f"{day.isoformat()}_photo-{n}.jpg" for n in (1, 2, 3)]
    assert [p.filename for p in photos] == expected

    # Each file exists on disk under settings.photo_dir.
    for name in expected:
        path = os.path.join(settings.photo_dir, name)
        assert os.path.exists(path), f"Photo file missing on disk: {path}"

    # Each row exists in the photos table.
    rows = (
        await async_db.execute(select(Photo.filename).where(Photo.entry_id == photos[0].entry_id))
    ).all()
    db_filenames = sorted(r[0] for r in rows)
    assert db_filenames == sorted(expected)


# ---------------------------------------------------------------------------
# Test B — orphan file regression
# ---------------------------------------------------------------------------


async def test_orphan_file_on_disk_does_not_collide_with_next_upload(
    async_db: AsyncSession, real_storage: None
) -> None:
    """Regression for the 2026-05-16 production outage.

    A stale ``_photo-2.jpg`` exists on disk with no matching DB row. The
    next upload must skip that number, not raise FileExistsError.
    """
    day = datetime.date(2026, 5, 16)
    await _make_entry(async_db, day)

    orphan_name = f"{day.isoformat()}_photo-2.jpg"
    orphan_path = os.path.join(settings.photo_dir, orphan_name)
    with open(orphan_path, "wb") as f:
        f.write(b"orphan-bytes-not-a-real-image")

    service = PhotoService(async_db, FoodAnalysisOrchestrator(), MealTagService(async_db))

    # Pre-bug behaviour: this would raise FileExistsError because the
    # filename generator picked _photo-1, then a real upload for _photo-2
    # collided with the orphan. Post-fix: scan disk + DB and pick _photo-3.
    photo = await _upload(service, day)
    assert photo.filename == f"{day.isoformat()}_photo-3.jpg"

    # Orphan untouched.
    assert os.path.exists(orphan_path)
    with open(orphan_path, "rb") as f:
        assert f.read() == b"orphan-bytes-not-a-real-image"

    # And a follow-up upload jumps to _photo-4 (orphan still counted).
    photo2 = await _upload(service, day)
    assert photo2.filename == f"{day.isoformat()}_photo-4.jpg"


async def test_orphan_thumb_on_disk_does_not_collide_with_next_upload(
    async_db: AsyncSession, real_storage: None
) -> None:
    """Lazy thumb generation can leave ``_photo-N_thumb.jpg`` without a full file.

    ``next_photo_filename`` must treat those as occupied numbers so upload does
    not 500 with FileExistsError on the thumb write.
    """
    day = datetime.date(2026, 5, 17)
    await _make_entry(async_db, day)

    orphan_thumb = f"{day.isoformat()}_photo-2_thumb.jpg"
    orphan_path = os.path.join(settings.photo_dir, orphan_thumb)
    with open(orphan_path, "wb") as f:
        f.write(b"orphan-thumb-bytes")

    service = PhotoService(async_db, FoodAnalysisOrchestrator(), MealTagService(async_db))
    photo = await _upload(service, day)
    assert photo.filename == f"{day.isoformat()}_photo-3.jpg"
    assert os.path.exists(orphan_path)


# ---------------------------------------------------------------------------
# Test C — commit failure cleans up the just-written file
# ---------------------------------------------------------------------------


async def test_commit_failure_removes_file_from_disk(
    async_db: AsyncSession, real_storage: None, monkeypatch: pytest.MonkeyPatch
) -> None:
    """If the post-write DB commit fails, the file must not remain orphaned.

    Invariant under test: ``a file on disk implies a DB row exists``.
    """
    day = datetime.date(2026, 5, 16)
    entry = await _make_entry(async_db, day)
    entry.meals_complete = False
    await async_db.commit()

    # Patch ``commit`` only AFTER setup so _make_entry's own commit succeeds.
    # Use a one-shot failure so post-exception cleanup (delete_photo) and
    # the SAVEPOINT teardown still work normally.
    original_commit = async_db.commit
    state = {"raised": False}

    async def _fail_once(*args, **kwargs):
        if not state["raised"]:
            state["raised"] = True
            raise RuntimeError("simulated commit failure")
        return await original_commit(*args, **kwargs)

    monkeypatch.setattr(async_db, "commit", _fail_once)

    service = PhotoService(async_db, FoodAnalysisOrchestrator(), MealTagService(async_db))

    # Snapshot disk state before — we want to assert no NEW file was orphaned.
    files_before = set(os.listdir(settings.photo_dir))

    with pytest.raises(RuntimeError, match="simulated commit failure"):
        await _upload(service, day)

    # No new files appeared. The just-written file was cleaned up.
    # This is the load-bearing invariant for the bug: a failed commit must
    # not leave an orphan file that the next upload would collide with.
    files_after = set(os.listdir(settings.photo_dir))
    assert files_after == files_before, (
        f"Orphan files left behind after commit failure: {files_after - files_before}"
    )
    await async_db.refresh(entry)
    assert entry.meals_complete is False
    assert entry.photos == []


async def test_failed_delete_preserves_the_meal_and_its_confirmation(
    async_db: AsyncSession, real_storage: None, monkeypatch: pytest.MonkeyPatch
) -> None:
    day = datetime.date(2026, 5, 16)
    entry = await _make_entry(async_db, day)
    service = PhotoService(async_db, FoodAnalysisOrchestrator(), MealTagService(async_db))
    photo = await _upload(service, day)
    entry.meals_complete = True
    await async_db.commit()

    async def fail_commit() -> None:
        await async_db.flush()
        assert (
            await async_db.scalar(select(Entry.meals_complete).where(Entry.id == entry.id))
        ) is None
        raise RuntimeError("simulated commit failure")

    with monkeypatch.context() as patch:
        patch.setattr(async_db, "commit", fail_commit)
        with pytest.raises(RuntimeError, match="simulated commit failure"):
            await service.delete(photo.id)
    await async_db.refresh(entry)
    assert entry.meals_complete is True
    assert [item.id for item in entry.photos] == [photo.id]
    assert os.path.exists(os.path.join(settings.photo_dir, photo.filename))


# ---------------------------------------------------------------------------
# Test D — background analysis fallback writes a short error_message
# ---------------------------------------------------------------------------


async def test_analysis_fallback_error_message_is_short_no_traceback(
    async_db: AsyncSession,
    async_engine,
    monkeypatch: pytest.MonkeyPatch,
    tmp_path,
) -> None:
    """The analysis fallback must record a single-line error, not a traceback.

    Covers two surfaces of ``food_analysis.py``:

    1. The guard path (empty API key) — already short and well-formed.
    2. The except-block path — where ``error_message = traceback.format_exc()``
       used to leak multi-line stack traces to the frontend. After the fix it
       must be ``f"{type(e).__name__}: {str(e)[:200]}"``.

    Both branches are exercised here so any regression in either is caught.

    ``trigger_analysis_background`` opens its own session via
    ``async_session_maker``. The SAVEPOINT fixture's connection isn't visible
    to that maker, so we COMMIT onto the real container DB (entry + photo + a
    real on-disk image) and clean up at the end.
    """
    photo_dir = tmp_path / "photos"
    photo_dir.mkdir()
    monkeypatch.setattr(settings, "photo_dir", str(photo_dir))
    monkeypatch.setattr(settings, "food_analysis_enabled", True)

    # Use a session-maker bound to the same container engine the test uses,
    # because the trigger calls async_session_maker() internally.
    real_maker = async_sessionmaker(async_engine, expire_on_commit=False, class_=AsyncSession)
    monkeypatch.setattr("app.services.food_analysis_orchestrator.async_session_maker", real_maker)

    day = datetime.date(2026, 5, 16)
    filename = f"{day.isoformat()}_photo-1.jpg"

    # Seed entry + photo committed to the real engine so the trigger can find
    # them when it opens its own session.
    async with real_maker() as setup:
        entry = Entry(
            date=day,
            overall=2,
            bloating=0,
            stool_normal=True,
            joint_pain=0,
            neuro=0,
            sleep_quality=2,
            stress=1,
            diet_risk="normal",
            supplements="",
            sick=False,
            hot_shower=False,
        )
        setup.add(entry)
        await setup.commit()
        await setup.refresh(entry)

        photo = Photo(
            entry_id=entry.id,
            filename=filename,
            original_filename="test.png",
            created_at=datetime.datetime.utcnow(),
        )
        setup.add(photo)
        await setup.commit()
        await setup.refresh(photo)
        photo_id = photo.id
        entry_id = entry.id

    # Also drop a real JPEG file on disk in case the trigger reads it before
    # the exception path is reached.
    with open(os.path.join(str(photo_dir), filename), "wb") as f:
        f.write(_png_bytes())

    from app.services import food_analysis_orchestrator as fa

    try:
        # ---- Branch 1: guard path (empty key) ----
        monkeypatch.setattr(settings, "openrouter_api_key", "")
        await fa.trigger_analysis_background(photo_id)

        async with real_maker() as verify:
            analysis = (
                await verify.execute(
                    select(PhotoAnalysis).where(PhotoAnalysis.photo_id == photo_id)
                )
            ).scalar_one_or_none()
        assert analysis is not None
        assert analysis.status == "failed"
        assert analysis.error_message is not None
        assert len(analysis.error_message) < 250, (
            f"Guard error_message too long ({len(analysis.error_message)} chars): "
            f"{analysis.error_message!r}"
        )
        assert "Traceback (most recent call last)" not in analysis.error_message

        # ---- Branch 2: exception in the analysis pipeline ----
        # Provide a non-empty key so the guard is bypassed, then force the
        # OpenRouter call to raise so we hit the except block at
        # food_analysis.py:341.
        monkeypatch.setattr(settings, "openrouter_api_key", "test-key-not-real")

        class _BoomClient:
            def __init__(self, *args, **kwargs) -> None:
                pass

            async def complete_with_image(self, *args, **kwargs) -> str:
                raise RuntimeError("simulated upstream failure: " + ("x" * 500))

        monkeypatch.setattr("app.services.llm.openrouter.OpenRouterClient", _BoomClient)

        await fa.trigger_analysis_background(photo_id)

        async with real_maker() as verify:
            analysis = (
                await verify.execute(
                    select(PhotoAnalysis).where(PhotoAnalysis.photo_id == photo_id)
                )
            ).scalar_one_or_none()
        assert analysis is not None
        assert analysis.status == "failed"
        assert analysis.error_message is not None
        assert len(analysis.error_message) < 250, (
            f"Exception-path error_message too long "
            f"({len(analysis.error_message)} chars): {analysis.error_message!r}"
        )
        assert "Traceback (most recent call last)" not in analysis.error_message
        # And the type name should be carried through (sanity check that the
        # sanitization keeps something useful in the message).
        assert "RuntimeError" in analysis.error_message

    finally:
        # Clean up the rows we COMMITted onto the real engine.
        async with real_maker() as cleanup:
            await cleanup.execute(
                PhotoAnalysis.__table__.delete().where(PhotoAnalysis.photo_id == photo_id)
            )
            await cleanup.execute(Photo.__table__.delete().where(Photo.id == photo_id))
            await cleanup.execute(Entry.__table__.delete().where(Entry.id == entry_id))
            await cleanup.commit()


# ---------------------------------------------------------------------------
# Test E — credential resolution must not fail an already-persisted upload
# ---------------------------------------------------------------------------


async def test_upload_succeeds_when_credential_resolution_raises(
    async_db: AsyncSession, real_storage: None, monkeypatch: pytest.MonkeyPatch
) -> None:
    """BYOK decrypt / resolve failures after commit must not surface as upload errors."""
    monkeypatch.setattr(settings, "food_analysis_enabled", True)

    async def _boom(_db: AsyncSession) -> tuple[str, str]:
        raise ValueError("simulated credential resolution failure")

    monkeypatch.setattr(
        "app.services.llm.factory.resolve_llm_credentials",
        _boom,
    )

    day = datetime.date(2026, 6, 1)
    await _make_entry(async_db, day)
    service = PhotoService(async_db, FoodAnalysisOrchestrator(), MealTagService(async_db))

    photo = await _upload(service, day)

    assert photo.id is not None
    assert os.path.exists(os.path.join(settings.photo_dir, photo.filename))
