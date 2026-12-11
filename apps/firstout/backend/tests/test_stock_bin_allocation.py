from __future__ import annotations

import asyncio
import uuid
from decimal import Decimal

import pytest
from httpx import AsyncClient
from sqlalchemy import select

from app.models.location import Location
from app.models.unit_cost_audit import UnitCostAuditSource
from app.schemas.location_bin import BinCreate, BinUpdate
from app.services.inventory import InventoryService
from app.services.location_bins import LocationBinService
from app.services.locations import LocationSeedService
from app.services.stock_movements import StockMovementService
from f0rge_core.exceptions import ConflictError
from f0rge_db.crud import unit_of_work
from tests.conftest import ClerkTestClient
from tests.test_bins import _inventory_location
from tests.test_purchase_orders import _location_id_by_name
from tests.test_sku_archive_commit_races import isolated_requests
from tests.test_stock_adjustments import _account_balances, _create_sku_with_opening


async def _create_bin(client: AsyncClient, location_id: str, row: str) -> uuid.UUID:
    response = await client.post(
        f"/api/v1/locations/{location_id}/bins",
        json={"row_code": row, "bay": 1, "level": 1},
    )
    assert response.status_code == 201, response.text
    return uuid.UUID(response.json()["id"])


async def test_damage_uses_default_then_other_bins_in_code_order(
    owner_client: ClerkTestClient,
) -> None:
    location_id = await _location_id_by_name(owner_client, "Kramerville")
    sku = await _create_sku_with_opening(owner_client, "MULTI-BIN", location_id, qty=2)
    receipt = StockMovementService(owner_client.test_db)
    actor = await owner_client.get("/api/v1/auth/me")
    assert actor.status_code == 200
    # Create and stock B first so insertion order differs from allocation order.
    for row, qty in (("B", 5), ("A", 3)):
        bin_id = await _create_bin(owner_client, location_id, row)
        async with unit_of_work(owner_client.test_db):
            await receipt.apply_incoming_qty(
                uuid.UUID(sku["id"]),
                uuid.UUID(location_id),
                Decimal(qty),
                Decimal("200"),
                uuid.UUID(actor.json()["id"]),
                UnitCostAuditSource.RECEIVE,
                "Synthetic receipt",
                bin_id=bin_id,
            )

    created = await owner_client.post(
        "/api/v1/adjustments", json={"location_id": location_id, "reason": "damage"}
    )
    assert created.status_code == 201, created.text
    adjustment_id = created.json()["id"]
    line = await owner_client.post(
        f"/api/v1/adjustments/{adjustment_id}/lines",
        json={"sku_id": sku["id"], "qty_delta": -6},
    )
    assert line.status_code == 201, line.text
    before = await _account_balances(owner_client)
    completed = await owner_client.post(f"/api/v1/adjustments/{adjustment_id}/complete")
    assert completed.status_code == 200, completed.text

    inventory = await owner_client.get("/api/v1/inventory")
    assert inventory.status_code == 200, inventory.text
    balance = _inventory_location(inventory.json(), sku["id"], location_id)
    assert balance["on_hand"] == 4
    assert {row["code"]: row["on_hand"] for row in balance["bins"]} == {"B-01-1": 4}
    assert Decimal(balance["unit_cost_zar"]) == Decimal("180")
    after = await _account_balances(owner_client)
    assert Decimal(after["5000"]) - Decimal(before["5000"]) == Decimal("1080")
    assert Decimal(after["1300"]) - Decimal(before["1300"]) == Decimal("-1080")


async def test_multibin_outgoing_rolls_back_and_serializes(second_postgres_url: str) -> None:
    async with isolated_requests(second_postgres_url) as (maker, ids):
        async with maker() as db:
            await LocationSeedService(db).seed_if_empty()
            location_id = await db.scalar(select(Location.id).order_by(Location.id).limit(1))
            bins = LocationBinService(db)
            for row, qty in (("A", "1.25"), ("B", "2.75")):
                location_bin = await bins.create(
                    location_id, BinCreate(row_code=row, bay=1, level=1)
                )
                async with unit_of_work(db):
                    await StockMovementService(db).apply_incoming_qty(
                        ids["sku"],
                        location_id,
                        Decimal(qty),
                        Decimal("40"),
                        ids["actor"],
                        UnitCostAuditSource.RECEIVE,
                        "Synthetic receipt",
                        bin_id=location_bin.id,
                    )
                if row == "A":
                    # The stock remains on hand after its bin is archived.
                    await bins.update(location_id, location_bin.id, BinUpdate(is_archived=True))

        async def take(db, qty: str):
            return await StockMovementService(db).apply_outgoing_qty(
                ids["sku"],
                location_id,
                Decimal(qty),
                ids["actor"],
                UnitCostAuditSource.TILL,
                "Synthetic sale",
            )

        async def balance():
            async with maker() as db:
                inventory = await InventoryService(db).list()
                stock = inventory[0].locations[0]
                return stock.on_hand, {row.code: row.on_hand for row in stock.bins}

        first_cost = None
        with pytest.raises(ConflictError, match="Insufficient on-hand quantity"):
            async with maker.begin() as db:
                first_cost = (await take(db, "3")).total_zar
                await take(db, "2")
        assert first_cost == Decimal("120")
        assert await balance() == (
            Decimal("4"),
            {"A-01-1": Decimal("1.25"), "B-01-1": Decimal("2.75")},
        )

        async def contender():
            try:
                async with maker.begin() as db:
                    return (await take(db, "3")).total_zar
            except ConflictError:
                return None

        outcomes = await asyncio.wait_for(asyncio.gather(contender(), contender()), timeout=15)
        assert outcomes.count(Decimal("120")) == 1
        assert outcomes.count(None) == 1
        assert await balance() == (Decimal("1"), {"B-01-1": Decimal("1")})
