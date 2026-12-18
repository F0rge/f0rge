from __future__ import annotations

import csv
from decimal import Decimal
from pathlib import Path
from typing import Any, Optional, TypedDict

BI_MARKER_REF = "VEL-BI-V1"
BI_PACK_NOTES_PREFIX = "VEL-BI-V1"


class SupplierSpec(TypedDict):
    key: str
    name: str
    default_currency: str


class CustomerSpec(TypedDict):
    name: str
    customer_type: str
    price_tier: str
    phone: str
    email: str
    vat_number: Optional[str]
    billing_address: str


class SkuSpec(TypedDict):
    our_ref: str
    name: str
    design: str
    fabric: str
    category: str
    retail_ex: str
    photo: str
    supplier_key: str
    role: str
    supplier_ref: str
    lead_days: int


def load_rows(filename: str) -> list[Any]:
    """Rows of a demo data CSV, every value a string; an empty cell is None."""
    path = Path(__file__).parent / "playground_data" / filename
    with path.open(encoding="utf-8", newline="") as file:
        return [{k: v or None for k, v in row.items()} for row in csv.DictReader(file)]


BI_SUPPLIERS: list[SupplierSpec] = [
    {"key": "poliform", "name": "Poliform Southern Africa", "default_currency": "EUR"},
    {"key": "bbitalia", "name": "B&B Italia Johannesburg", "default_currency": "EUR"},
    {"key": "cassina", "name": "Cassina Agency SA", "default_currency": "EUR"},
    {"key": "flexform", "name": "Flexform Sandton", "default_currency": "EUR"},
    {"key": "natuzzi", "name": "Natuzzi Italia Gauteng", "default_currency": "EUR"},
    {"key": "ethnicraft", "name": "Ethnicraft Africa", "default_currency": "ZAR"},
    {"key": "roche", "name": "Roche Bobois Hyde Park", "default_currency": "EUR"},
    {"key": "linea", "name": "Linea Pietra Imports", "default_currency": "EUR"},
    {"key": "kramlight", "name": "Kramerville Lighting Co", "default_currency": "ZAR"},
    {"key": "patio", "name": "Patio Lifestyle Trade", "default_currency": "ZAR"},
    {"key": "weylandts", "name": "Weylandts Contract", "default_currency": "ZAR"},
    {"key": "dstore", "name": "Design Store Africa", "default_currency": "ZAR"},
]


BI_CUSTOMERS: list[CustomerSpec] = load_rows("bi_customers.csv")


EUR_SUPPLIER_KEYS = frozenset(
    {"poliform", "bbitalia", "cassina", "flexform", "natuzzi", "roche", "linea"}
)
LOCAL_SUPPLIER_KEYS = frozenset({"ethnicraft", "kramlight", "patio", "weylandts", "dstore"})


def lead_days_for(supplier_key: str, category: str) -> int:
    """Canonical lead time: Italy/EU 6–14 weeks, local SA freight 2–5 weeks."""
    if supplier_key in EUR_SUPPLIER_KEYS:
        if category in ("Seating", "Bedroom"):
            return 90
        if category in ("Dining", "Tables", "Storage"):
            return 75
        return 49
    if category == "Decor":
        return 14
    if category == "Outdoor":
        return 28
    return 21


BI_SKUS: list[SkuSpec] = [
    SkuSpec(**row, lead_days=lead_days_for(row["supplier_key"], row["category"]))
    for row in load_rows("bi_skus.csv")
]


def sku_barcode(index: int) -> str:
    return f"600124{index:07d}"


def qty_for_role(role: str) -> tuple[int, int, int]:
    """Return (po_receive_qty, transfer_to_showroom, till_sell_qty).

    Every on-hand or sold unit comes from a PO receive at Kramerville.
    ``transfer_to_showroom <= po_receive_qty`` and ``till_sell_qty <= transfer``.
    """
    if role == "fast":
        return 12, 6, 1
    if role == "dead":
        return 8, 0, 0
    if role == "overstock":
        return 7, 1, 0
    if role == "cheap":
        return 8, 4, 1
    if role == "steep":
        return 4, 2, 0
    return 6, 3, 0


def pricing_for_role(retail_ex: Decimal, role: str) -> tuple[Decimal, Decimal]:
    """Return (wholesale_ex, unit_cost). Markup ~2–2.5x except outliers."""
    if role == "cheap":
        unit_cost = (retail_ex / Decimal("1.20")).quantize(Decimal("0.01"))
        wholesale = (retail_ex * Decimal("0.95")).quantize(Decimal("0.01"))
        return wholesale, unit_cost
    if role == "steep":
        unit_cost = (retail_ex / Decimal("4.20")).quantize(Decimal("0.01"))
        wholesale = (retail_ex * Decimal("0.55")).quantize(Decimal("0.01"))
        return wholesale, unit_cost
    markup = {
        "fast": Decimal("2.30"),
        "dead": Decimal("2.20"),
        "overstock": Decimal("2.45"),
        "normal": Decimal("2.35"),
    }[role]
    unit_cost = (retail_ex / markup).quantize(Decimal("0.01"))
    wholesale = (retail_ex * Decimal("0.70")).quantize(Decimal("0.01"))
    if role == "dead":
        # one inverted-price style: wholesale close to retail (mis-ticketed)
        wholesale = (retail_ex * Decimal("0.92")).quantize(Decimal("0.01"))
    return wholesale, unit_cost


def po_waves(role: str) -> list[tuple[int, int]]:
    """Split PO qty into (qty, receive_days_ago) waves so stock ages vary.

    Receive is always after order+lead (stamped in the pack from lead_days_for).
    Fast movers get an old container plus a later replenishment.
    """
    po_qty, _transfer, _sell = qty_for_role(role)
    if role == "dead":
        return [(po_qty, 260)]
    if role == "overstock":
        return [(po_qty, 210)]
    if role == "fast":
        replenish = min(4, po_qty - 1)
        return [(po_qty - replenish, 250), (replenish, 85)]
    if role == "cheap":
        return [(po_qty, 140)]
    return [(po_qty, 170)]
