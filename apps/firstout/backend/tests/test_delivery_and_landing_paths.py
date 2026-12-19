"""Characterisation tests: delivery line text, and how landing bills are checked and stored."""

from __future__ import annotations

import re
import uuid
from decimal import Decimal
from pathlib import Path

import pytest
from httpx import AsyncClient
from sqlalchemy import func, select, update
from sqlalchemy.ext.asyncio import AsyncSession

from app.config import settings
from app.models.journal import JournalEntry
from app.models.purchase_order import LandingBill
from app.models.sales_order import SalesOrderLine
from app.models.sku import Sku
from tests.pdf_fixture import MINIMAL_PDF
from tests.test_deliveries import _create_customer, _layby_payload
from tests.test_purchase_orders import _create_sku, _create_supplier, _location_id_by_name
from tests.test_sales_orders import _open_held_order
from tests.test_till import _set_retail_price
from tests.test_transfers import _receive_qty_at_location

KINDS = ("factory", "freight", "clearance")
PDFS = {kind: MINIMAL_PDF + f"\n% {kind}\n".encode() for kind in KINDS}
INVOICE_NUMBERS = {"factory": "FAC-9", "freight": "FRE-9", "clearance": "CLR-9"}
AMOUNTS = {"factory": "1000.00", "freight": "500.00", "clearance": "200.00"}


async def _delivered_text(client: AsyncClient, source: dict) -> str:
    """The one line's text on a new delivery, which is cancelled so the source can deliver again."""
    created = await client.post("/api/v1/deliveries", json=source)
    assert created.status_code == 201, created.text
    cancelled = await client.post(f"/api/v1/deliveries/{created.json()['id']}/cancel")
    assert cancelled.status_code == 200, cancelled.text
    (line,) = created.json()["lines"]
    return line["description"]


async def _clear_sku_name(db: AsyncSession, sku_id: str) -> None:
    # The API refuses an empty name; older rows can still hold one.
    await db.execute(update(Sku).where(Sku.id == uuid.UUID(sku_id)).values(name=""))


async def test_layby_delivery_line_prints_the_sku_name_then_its_ref(
    async_client: AsyncClient, owner_client: AsyncClient, async_db: AsyncSession
) -> None:
    data = await _receive_qty_at_location(
        async_client, owner_client, qty=1, location_name="Kramerville", our_ref="TXT-LAYBY"
    )
    sku = data["sku"]
    await _set_retail_price(owner_client, sku["id"], "1000.00")
    location_id = await _location_id_by_name(owner_client, "Kramerville")
    customer_id = await _create_customer(owner_client)
    layby = await owner_client.post(
        "/api/v1/laybys",
        json={**_layby_payload(customer_id, location_id, sku["id"]), "hold_stock": False},
    )
    assert layby.status_code == 201, layby.text
    source = {"source_type": "layby", "layby_id": layby.json()["id"], "location_id": location_id}

    assert sku["name"] not in ("", "TXT-LAYBY")
    assert await _delivered_text(owner_client, source) == sku["name"]

    await _clear_sku_name(async_db, sku["id"])
    assert await _delivered_text(owner_client, source) == "TXT-LAYBY"


async def test_sales_order_delivery_line_prints_its_description_then_the_sku_text(
    async_client: AsyncClient, owner_client: AsyncClient, async_db: AsyncSession
) -> None:
    order = await _open_held_order(async_client, owner_client, "TXT-SO", qty=1, hold_qty=1)
    sku_id = order["_sku_id"]
    sku_name = (await owner_client.get(f"/api/v1/skus/{sku_id}")).json()["name"]
    source = {
        "source_type": "sales_order",
        "sales_order_id": order["id"],
        "location_id": order["_location_id"],
    }

    async def describe_line(text: str) -> None:
        await async_db.execute(
            update(SalesOrderLine)
            .where(SalesOrderLine.sales_order_id == uuid.UUID(order["id"]))
            .values(description=text)
        )

    await describe_line("Typed on the order")
    assert await _delivered_text(owner_client, source) == "Typed on the order"

    await describe_line("")
    assert sku_name not in ("", "TXT-SO")
    assert await _delivered_text(owner_client, source) == sku_name

    await _clear_sku_name(async_db, sku_id)
    assert await _delivered_text(owner_client, source) == "TXT-SO"


async def _order_on_water(client: AsyncClient) -> str:
    supplier_id = await _create_supplier(client, "Landing Paths Supplier")
    sku = await _create_sku(client, "PATH-1", "PATH-B1", "Path Chair", "PD", "PF")
    po = await client.post(
        "/api/v1/purchase-orders",
        json={
            "supplier_id": supplier_id,
            "lines": [{"sku_id": sku["id"], "qty": 2, "factory_unit_amount": "100.00"}],
        },
    )
    assert po.status_code == 201, po.text
    po_id = po.json()["id"]
    assert (await client.post(f"/api/v1/purchase-orders/{po_id}/on-water")).status_code == 200
    return po_id


async def _land(client: AsyncClient, po_id: str, currencies: dict, pdfs: dict):
    data = {"fx_to_zar": "20.00"}
    for kind in KINDS:
        data[f"{kind}_invoice_number"] = INVOICE_NUMBERS[kind]
        data[f"{kind}_amount"] = AMOUNTS[kind]
        data[f"{kind}_currency"] = currencies[kind]
    files = {f"{kind}_file": (f"{kind}.pdf", pdfs[kind], "application/pdf") for kind in KINDS}
    return await client.post(f"/api/v1/purchase-orders/{po_id}/land", data=data, files=files)


def _stored_files() -> list[Path]:
    return [path for path in Path(settings.storage_dir).resolve().rglob("*") if path.is_file()]


@pytest.mark.parametrize("missing", KINDS)
async def test_landing_without_every_bill_pdf_is_refused_and_stores_nothing(
    owner_client: AsyncClient, async_db: AsyncSession, missing: str
) -> None:
    po_id = await _order_on_water(owner_client)
    files_before = _stored_files()
    journals = select(func.count()).select_from(JournalEntry)
    journals_before = await async_db.scalar(journals)

    refused = await _land(owner_client, po_id, dict.fromkeys(KINDS, "ZAR"), {**PDFS, missing: b""})

    assert refused.status_code == 400, refused.text
    assert refused.json()["detail"] == "All three bill PDFs are required"
    po = (await owner_client.get(f"/api/v1/purchase-orders/{po_id}")).json()
    assert (po["status"], po["bills"]) == ("on_water", [])
    assert po["lines"][0]["unit_cost_zar"] is None
    assert await async_db.scalar(select(func.count()).select_from(LandingBill)) == 0
    assert await async_db.scalar(journals) == journals_before
    assert _stored_files() == files_before


@pytest.mark.parametrize("foreign", KINDS)
async def test_each_landing_bill_keeps_its_own_pdf_path_and_currency(
    owner_client: AsyncClient, async_db: AsyncSession, foreign: str
) -> None:
    po_id = await _order_on_water(owner_client)
    files_before = set(_stored_files())
    # One foreign currency per landing, so moving it shows whose currency is stored where.
    currencies = {kind: "USD" if kind == foreign else "ZAR" for kind in KINDS}

    landed = await _land(owner_client, po_id, currencies, PDFS)

    assert landed.status_code == 200, landed.text
    rows = await async_db.scalars(select(LandingBill).where(LandingBill.po_id == uuid.UUID(po_id)))
    bills = {bill.kind.value: bill for bill in rows}
    assert set(bills) == set(KINDS)
    for kind, bill in bills.items():
        assert (bill.invoice_number, bill.amount, bill.currency) == (
            INVOICE_NUMBERS[kind],
            Decimal(AMOUNTS[kind]),
            currencies[kind],
        )
        assert re.search(
            rf"/landing-bills/{po_id}/{kind}-[0-9a-f-]{{36}}\.pdf$", bill.pdf_storage_key
        )
        assert Path(bill.pdf_storage_key).read_bytes() == PDFS[kind]
    stored = {Path(bill.pdf_storage_key).resolve() for bill in bills.values()}
    assert set(_stored_files()) - files_before == stored
