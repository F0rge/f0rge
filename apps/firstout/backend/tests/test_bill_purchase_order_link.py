"""Bills link to the purchase order whose goods or landing invoices they bill."""

from __future__ import annotations

from httpx import AsyncClient

from tests.test_purchase_orders import MINIMAL_PDF, _create_sku, _create_supplier


async def _landed_po(client: AsyncClient, supplier_id: str, ref: str) -> dict:
    sku = await _create_sku(client, ref, f"{ref}-BAR", f"Sofa {ref}", "Design", "Fabric")
    po = await client.post(
        "/api/v1/purchase-orders",
        json={
            "supplier_id": supplier_id,
            "lines": [{"sku_id": sku["id"], "qty": 2, "factory_unit_amount": "100.00"}],
        },
    )
    assert po.status_code == 201, po.text
    po_id = po.json()["id"]
    await client.post(f"/api/v1/purchase-orders/{po_id}/on-water")
    land = await client.post(
        f"/api/v1/purchase-orders/{po_id}/land",
        data={
            "fx_to_zar": "18.50",
            "factory_invoice_number": f"{ref}-F",
            "factory_amount": "200.00",
            "factory_currency": "USD",
            "freight_invoice_number": f"{ref}-FR",
            "freight_amount": "100.00",
            "freight_currency": "ZAR",
            "clearance_invoice_number": f"{ref}-CL",
            "clearance_amount": "50.00",
            "clearance_currency": "ZAR",
        },
        files={
            "factory_file": ("f.pdf", MINIMAL_PDF, "application/pdf"),
            "freight_file": ("fr.pdf", MINIMAL_PDF, "application/pdf"),
            "clearance_file": ("c.pdf", MINIMAL_PDF, "application/pdf"),
        },
    )
    assert land.status_code == 200, land.text
    return land.json()


async def _bill(client: AsyncClient, supplier_id: str, ref: str, **extra):
    return await client.post(
        "/api/v1/bills",
        json={
            "supplier_id": supplier_id,
            "supplier_ref": ref,
            "issue_date": "2026-09-01",
            "currency": "ZAR",
            "approval_status": "draft",
            "lines": [{"description": "Landing", "qty": 1, "unit_amount": "100.00"}],
            **extra,
        },
    )


async def test_a_bill_links_to_its_purchase_order_and_the_po_shows_it(
    owner_client: AsyncClient,
) -> None:
    factory = await _create_supplier(owner_client, "Link Factory")
    shipper = await _create_supplier(owner_client, "Link Shipper")
    po = await _landed_po(owner_client, factory, "LNK")
    before = (await owner_client.get(f"/api/v1/purchase-orders/{po['id']}")).json()
    assert [landing["bill_id"] for landing in before["bills"]] == [None, None, None]

    factory_bill = await _bill(
        owner_client, factory, "LNK-F", purchase_order_id=po["id"], currency="USD", fx_to_zar="18.5"
    )
    assert factory_bill.status_code == 201, factory_bill.text
    assert factory_bill.json()["purchase_order_id"] == po["id"]
    # A freight bill is from another supplier: it links through its landing invoice number.
    freight_bill = await _bill(owner_client, shipper, "lnk-fr", purchase_order_id=po["id"])
    assert freight_bill.status_code == 201, freight_bill.text

    shown = (await owner_client.get(f"/api/v1/purchase-orders/{po['id']}")).json()
    by_kind = {landing["kind"]: landing["bill_id"] for landing in shown["bills"]}
    assert by_kind == {
        "factory": factory_bill.json()["id"],
        "freight": freight_bill.json()["id"],
        "clearance": None,
    }
    assert [link["bill_number"] for link in shown["linked_bills"]] == sorted(
        [factory_bill.json()["bill_number"], freight_bill.json()["bill_number"]]
    )

    # A discarded draft no longer counts, so the landing invoice offers a bill again.
    deleted = await owner_client.delete(f"/api/v1/bills/{freight_bill.json()['id']}")
    assert deleted.status_code == 204
    shown = (await owner_client.get(f"/api/v1/purchase-orders/{po['id']}")).json()
    assert {landing["kind"]: landing["bill_id"] for landing in shown["bills"]}["freight"] is None


async def test_a_bill_cannot_link_to_another_suppliers_purchase_order(
    owner_client: AsyncClient,
) -> None:
    factory = await _create_supplier(owner_client, "Own Factory")
    stranger = await _create_supplier(owner_client, "Stranger")
    po = await _landed_po(owner_client, factory, "OWN")

    refused = await _bill(owner_client, stranger, "RANDOM-1", purchase_order_id=po["id"])
    assert refused.status_code == 400 and "another supplier" in refused.json()["detail"]
    missing = await _bill(
        owner_client, factory, "X-1", purchase_order_id="00000000-0000-0000-0000-000000000000"
    )
    assert missing.status_code == 404

    # A draft can be linked and unlinked later; an approved bill cannot change its link.
    draft = (await _bill(owner_client, factory, "OWN-9")).json()
    linked = await owner_client.patch(
        f"/api/v1/bills/{draft['id']}", json={"purchase_order_id": po["id"]}
    )
    assert linked.status_code == 200 and linked.json()["purchase_order_id"] == po["id"]
    unlinked = await owner_client.patch(
        f"/api/v1/bills/{draft['id']}", json={"purchase_order_id": None}
    )
    assert unlinked.status_code == 200 and unlinked.json()["purchase_order_id"] is None
    approved = (await _bill(owner_client, factory, "OWN-10", approval_status="approved")).json()
    late = await owner_client.patch(
        f"/api/v1/bills/{approved['id']}", json={"purchase_order_id": po["id"]}
    )
    assert late.status_code == 400
