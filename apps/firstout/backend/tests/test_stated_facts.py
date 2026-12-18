"""Facts a response states so that no client derives them again.

Each case is ported from the Firstout frontend helper the field replaced.
"""

from __future__ import annotations

import datetime
import uuid
from decimal import Decimal

import pytest

from app.models.pick import PickSourceType, PickStatus
from app.schemas.pick import PickLineResponse, PickPreviewResponse, PickResponse
from app.schemas.price_list import PriceListOption, PriceListResponse
from app.schemas.purchase_order import PoLineResponse, PurchaseOrderResponse
from app.schemas.reorder import ReorderItemResponse
from app.services.record_workspace_filters import payload_hash, revision

pytestmark = pytest.mark.no_db

NOW = datetime.datetime(2026, 11, 15, 9, tzinfo=datetime.timezone.utc)
KIT = uuid.uuid4()


def _line(ref: str, needed: int, *allocated: int, short: int = 0) -> PickLineResponse:
    return PickLineResponse(
        sku_id=uuid.uuid4(),
        sku_our_ref=ref,
        sku_name=f"{ref} name",
        qty_needed=needed,
        qty_allocated=needed - short,
        qty_short=short,
        allocations=[
            {"location_id": uuid.uuid4(), "location_name": "Kramerville", "qty": qty}
            for qty in allocated
        ],
    )


def _pick(**values) -> PickResponse:
    fields = {
        "id": uuid.uuid4(),
        "number": "PICK-0001",
        "source_type": PickSourceType.TILL,
        "source_id": None,
        "kit_sku_id": KIT,
        "kit_sku_our_ref": "KIT",
        "kit_sku_name": "Dining set",
        "kit_qty": 2,
        "status": PickStatus.STAGED,
        "staging_location_id": None,
        "customer_id": None,
        "customer_name": None,
        "invoice_id": None,
        "needs_confirm": False,
        "lines": [],
        "created_at": NOW,
        "updated_at": NOW,
    }
    return PickResponse(**{**fields, **values})


NO_KIT = {"kit_sku_id": None, "kit_sku_our_ref": None, "kit_sku_name": None, "kit_qty": None}


def test_pick_is_for_its_kit() -> None:
    body = _pick(lines=[_line("LEG", 8, 8)]).model_dump(mode="json")
    assert (body["pick_number"], body["sku_id"], body["sku_our_ref"], body["sku_name"]) == (
        "PICK-0001",
        str(KIT),
        "KIT",
        "Dining set",
    )
    assert body["qty"] == 2


def test_pick_without_a_kit_is_for_its_first_line() -> None:
    sofa, lamp = _line("SOFA", 3, 3), _line("LAMP", 5, 5)
    body = _pick(**NO_KIT, lines=[sofa, lamp]).model_dump(mode="json")
    assert (body["sku_id"], body["sku_our_ref"], body["sku_name"], body["qty"]) == (
        str(sofa.sku_id),
        "SOFA",
        "SOFA name",
        3,
    )


def test_pick_with_neither_kit_nor_lines_is_blank() -> None:
    body = _pick(**NO_KIT).model_dump(mode="json")
    assert (body["sku_id"], body["sku_our_ref"], body["sku_name"], body["qty"]) == ("", "", "", 0)
    assert body["listed_allocations_short"] is False


def test_pick_is_short_when_the_listed_allocations_do_not_cover_a_line() -> None:
    assert (
        _pick(lines=[_line("LEG", 8, 6, 2), _line("TOP", 2, 2)]).listed_allocations_short is False
    )
    assert _pick(lines=[_line("LEG", 8, 6, 2), _line("TOP", 2, 1)]).listed_allocations_short is True
    assert _pick(lines=[_line("LEG", 1)]).listed_allocations_short is True
    # Allocated from an archived location: not listed, so short, though the line is not.
    archived = _line("LEG", 2, 0)
    assert archived.qty_short == 0
    assert _pick(lines=[archived]).listed_allocations_short is True


@pytest.mark.parametrize("shorts, expected", [((2, 0), True), ((0, 1), True), ((0, 0), False)])
def test_pick_preview_is_short_when_any_line_is(shorts: tuple[int, int], expected: bool) -> None:
    preview = PickPreviewResponse(
        kit_sku_id=KIT,
        kit_qty=2,
        needs_confirm=False,
        lines=[_line("LEG", 8, 8, short=shorts[0]), _line("TOP", 2, 2, short=shorts[1])],
    )
    assert preview.model_dump()["has_short_line"] is expected


@pytest.mark.parametrize("status", list(PickStatus))
def test_confirmed_till_kit_pick_is_an_open_commitment(status: PickStatus) -> None:
    confirmed = status in {PickStatus.CONFIRMED, PickStatus.PICKING, PickStatus.STAGED}
    assert _pick(status=status).is_till_commitment is confirmed


@pytest.mark.parametrize(
    "values",
    [
        {"invoice_id": uuid.uuid4()},
        {"source_type": PickSourceType.SALES_ORDER},
        {"source_type": PickSourceType.INVOICE},
        {"source_type": PickSourceType.LAYBY},
        {"kit_sku_id": None},
        {"kit_qty": None},
        {"kit_qty": 0},
    ],
)
def test_other_picks_are_not_till_commitments(values: dict) -> None:
    assert _pick(**values).is_till_commitment is False


def _order(*lines: tuple[bool, str, int | None]) -> dict:
    return PurchaseOrderResponse(
        id=uuid.uuid4(),
        po_number="PO-0001",
        status="landed",
        supplier_id=uuid.uuid4(),
        supplier_name="Factory",
        lines=[
            PoLineResponse(
                id=uuid.uuid4(),
                sku_id=uuid.uuid4() if has_sku else None,
                name="Line",
                qty=Decimal(qty),
                carton_count=cartons,
                factory_unit_amount=None,
            )
            for has_sku, qty, cartons in lines
        ],
        bills=[],
        created_at=NOW,
        updated_at=NOW,
    ).model_dump(mode="json")


def test_purchase_order_counts_units_and_cartons_of_lines_with_a_sku() -> None:
    body = _order((True, "4", 3), (True, "2", None), (False, "9", 5))
    assert (body["expected_cartons"], body["sellable_qty"]) == (14, 6)
    body = _order()
    assert (body["expected_cartons"], body["sellable_qty"]) == (0, 0)


def test_purchase_order_totals_equal_adding_up_its_json_lines() -> None:
    body = _order((True, "0.1", 1), (True, "0.2", 3), (True, "2.5", 2))
    lines = body["lines"]
    assert body["sellable_qty"] == lines[0]["qty"] + lines[1]["qty"] + lines[2]["qty"]
    assert body["expected_cartons"] == sum(line["qty"] * line["carton_count"] for line in lines)


@pytest.mark.parametrize(
    "need, suggested, minimum, pack, note",
    [
        ("7", "12", 12, 2, "Needs 7, rounded to 12 (minimum order 12, packs of 2)"),
        ("7", "8", None, 2, "Needs 7, rounded to 8 (packs of 2)"),
        ("7", "10", 10, 1, "Needs 7, rounded to 10 (minimum order 10)"),
        ("2.5000", "3.0000", None, 1, "Needs 2.5, rounded to 3"),
        ("7", "7", 1, 1, None),
        ("7", "7.0000", None, None, None),
    ],
)
def test_reorder_row_says_why_its_suggestion_was_rounded(need, suggested, minimum, pack, note):
    row = ReorderItemResponse(
        sku_id=uuid.uuid4(),
        our_ref="REF",
        name="Chair",
        reorder_min=1,
        on_hand=0,
        on_order=0,
        need_qty=Decimal(need),
        suggested_qty=Decimal(suggested),
        min_order_qty=minimum,
        pack_multiple=pack,
        requires_factory_unit_amount=False,
    )
    assert row.model_dump()["suggestion_note"] == note


@pytest.mark.parametrize(
    "name, generated",
    [
        ("Cin7 Retail", True),
        ("Cin7 Tier 10", True),
        (" Cin7 Tier 4 ", True),
        ("Cin7 Tier 0", False),
        ("Decorator", False),
    ],
)
def test_price_list_says_whether_cin7_generated_it(name: str, generated: bool) -> None:
    option = PriceListOption(id=uuid.uuid4(), name=name, till_require_listed_price=False)
    assert option.model_dump()["is_cin7_generated"] is generated


def test_the_cin7_flag_leaves_price_list_revisions_alone() -> None:
    """A selection signed before the flag existed must still match."""
    row = PriceListResponse(
        id=uuid.uuid4(), name="Cin7 Retail", items=[], created_at=NOW, updated_at=NOW
    )
    before = row.model_dump(mode="python")
    assert before.pop("is_cin7_generated") is True
    assert revision(row) == payload_hash(before)
