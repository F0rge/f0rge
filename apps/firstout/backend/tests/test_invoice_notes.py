"""Printed and internal notes on till sales and tax invoices."""

from __future__ import annotations

from io import BytesIO

from httpx import AsyncClient
from pypdf import PdfReader

from tests.test_purchase_orders import _create_till, _relogin_owner
from tests.test_till import _ready_showroom_sale

PRINTED = "Deliver after 10:00. Call on arrival."
INTERNAL = "Agreed free re-delivery if the Saturday slot is missed."


def _pdf_text(pdf_bytes: bytes) -> str:
    reader = PdfReader(BytesIO(pdf_bytes))
    return "\n".join(page.extract_text() or "" for page in reader.pages)


async def test_till_sale_notes_reach_invoice_and_only_printed_note_is_printed(
    async_client: AsyncClient,
    owner_client: AsyncClient,
) -> None:
    sku_id, bedford_id = await _ready_showroom_sale(async_client, owner_client, "TILL-NOTES-1")
    till = await _create_till(async_client, owner_client)
    sale = await till.post(
        "/api/v1/till/sales",
        json={
            "location_id": bedford_id,
            "lines": [{"sku_id": sku_id, "qty": 1}],
            "tender": "card",
            "note_printed": f"  {PRINTED} ",
            "note_internal": INTERNAL,
        },
    )
    assert sale.status_code == 201, sale.text
    invoice_id = sale.json()["invoice_id"]

    # The till role reads the invoice but cannot edit its internal note.
    denied = await till.patch(f"/api/v1/invoices/{invoice_id}", json={"note_internal": "x"})
    assert denied.status_code == 403

    await _relogin_owner(owner_client)
    invoice = (await owner_client.get(f"/api/v1/invoices/{invoice_id}")).json()
    assert invoice["note_printed"] == PRINTED
    assert invoice["note_internal"] == INTERNAL

    pdf = await owner_client.get(f"/api/v1/invoices/{invoice_id}/pdf")
    assert pdf.status_code == 200
    text = " ".join(_pdf_text(pdf.content).split())
    assert "Note" in text and PRINTED in text
    assert "Saturday" not in text

    updated = await owner_client.patch(
        f"/api/v1/invoices/{invoice_id}", json={"note_internal": "Customer prefers email."}
    )
    assert updated.status_code == 200, updated.text
    assert updated.json()["note_internal"] == "Customer prefers email."
    assert updated.json()["note_printed"] == PRINTED

    cleared = await owner_client.patch(
        f"/api/v1/invoices/{invoice_id}", json={"note_internal": " "}
    )
    assert cleared.json()["note_internal"] is None

    # The printed note is part of the issued document and is not editable.
    refused = await owner_client.patch(
        f"/api/v1/invoices/{invoice_id}", json={"note_printed": "changed"}
    )
    assert refused.status_code == 422
    too_long = await owner_client.patch(
        f"/api/v1/invoices/{invoice_id}", json={"note_internal": "x" * 2001}
    )
    assert too_long.status_code == 422
