"""Migration 120 keeps its own copy of two live lists; changing a live list must be deliberate."""

from __future__ import annotations

import importlib.util
from pathlib import Path

import pytest


pytestmark = pytest.mark.no_db
LISTS = "120_sku_catalogue_lists"
_spec = importlib.util.spec_from_file_location(
    "migration_120",
    Path(__file__).resolve().parents[1] / "migrations" / "versions" / f"{LISTS}.py",
)
assert _spec and _spec.loader
_migration = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(_migration)


def test_frozen_materials_match_the_model_at_this_revision() -> None:
    from app.models.catalogue_list import DEFAULT_MATERIALS

    assert _migration._MATERIALS == DEFAULT_MATERIALS


def test_frozen_shop_sections_match_the_live_shop_categories():
    # The backfill assigns shop sections from a frozen copy; the feed used the live dict.
    from app.crud.ops_commerce import SHOP_CATEGORIES

    assert _migration._SHOP_SECTIONS == SHOP_CATEGORIES
