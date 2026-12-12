"""BR8: a foreign bill paid at a different rate is matched from the bank, the rate
difference going to 6100 Foreign exchange the way a hand-recorded payment books it."""

from __future__ import annotations

from decimal import Decimal

import pytest
from httpx import AsyncClient
from sqlalchemy.ext.asyncio import AsyncSession

from tests.test_bank_document_match import _balances, _payment_lines, _upload


async def _usd_bill(client: AsyncClient) -> dict:
    """USD 100 booked at 18.00: R 1 800 owing."""
    supplier = await client.post(
        "/api/v1/suppliers", json={"name": "Factory USD", "default_currency": "USD"}
    )
    assert supplier.status_code == 201
    bill = await client.post(
        "/api/v1/bills",
        json={
            "supplier_id": supplier.json()["id"],
            "supplier_ref": "F-1",
            "issue_date": "2026-09-01",
            "currency": "USD",
            "fx_to_zar": "18.00",
            "lines": [{"description": "Sofa", "qty": 1, "unit_amount": "100.00"}],
        },
    )
    assert bill.status_code == 201, bill.text
    return bill.json()


@pytest.mark.parametrize(
    ("statement", "fx_line", "gain_loss"),
    [
        ("1850.00", ("6100", "50.00", "0.00"), "-50.00"),  # paid at 18.50: a loss
        ("1750.00", ("6100", "0.00", "50.00"), "50.00"),  # paid at 17.50: a gain
    ],
    ids=["loss", "gain"],
)
async def test_foreign_bill_settles_at_the_statement_rate(
    owner_client: AsyncClient,
    async_db: AsyncSession,
    statement: str,
    fx_line: tuple[str, str, str],
    gain_loss: str,
) -> None:
    bill = await _usd_bill(owner_client)
    uploaded = await _upload(
        owner_client,
        f"Date,Description,Reference,Amount\n2026-09-20,SWIFT {bill['bill_number']},S1,-{statement}\n",
    )
    line = uploaded["lines"][0]
    suggestion = next(
        item for item in line["document_suggestions"] if item["document_id"] == bill["id"]
    )
    assert suggestion["currency"] == "USD"
    assert suggestion["outstanding_foreign"] == "100.00"
    assert Decimal(suggestion["fx_to_zar"]) == Decimal("18")

    matched = await owner_client.post(
        f"/api/v1/bank-imports/{uploaded['id']}/lines/{line['id']}/match-document",
        json={"bill_id": bill["id"]},
    )
    assert matched.status_code == 200, matched.text
    payment_id = matched.json()["matched_payment_id"]
    assert await _payment_lines(async_db, payment_id) == sorted(
        [("1100", "0.00", statement), ("2100", "1800.00", "0.00"), fx_line]
    )
    payment = (await owner_client.get(f"/api/v1/payments?bill_id={bill['id']}")).json()["items"][0]
    assert payment["amount"] == "100.00"
    assert payment["amount_zar"] == statement
    assert payment["fx_gain_loss_zar"] == gain_loss
    detail = (await owner_client.get(f"/api/v1/bills/{bill['id']}")).json()
    assert detail["balance_foreign"] == detail["balance_zar"] == "0.00"
    balances = await _balances(owner_client)
    assert balances["1100"] == f"-{statement}"
    assert Decimal(balances["2100"]) == 0

    # Unmatch voids the payment: the bill is owing again at its own rate.
    assert (
        await owner_client.post(f"/api/v1/bank-imports/{uploaded['id']}/lines/{line['id']}/unmatch")
    ).status_code == 200
    detail = (await owner_client.get(f"/api/v1/bills/{bill['id']}")).json()
    assert detail["balance_foreign"] == "100.00" and detail["balance_zar"] == "1800.00"
    assert Decimal((await _balances(owner_client))["6100"]) == 0


async def test_part_payment_of_a_foreign_bill(
    owner_client: AsyncClient, async_db: AsyncSession
) -> None:
    bill = await _usd_bill(owner_client)
    uploaded = await _upload(
        owner_client,
        f"Date,Description,Reference,Amount\n2026-09-20,SWIFT {bill['bill_number']},S2,-740.00\n",
    )
    url = f"/api/v1/bank-imports/{uploaded['id']}/lines/{uploaded['lines'][0]['id']}"
    too_much = await owner_client.post(
        f"{url}/match-document", json={"bill_id": bill["id"], "foreign_amount": "100.01"}
    )
    assert too_much.status_code == 400

    matched = await owner_client.post(
        f"{url}/match-document", json={"bill_id": bill["id"], "foreign_amount": "40.00"}
    )
    assert matched.status_code == 200, matched.text
    # USD 40 cleared R 720 of the bill at 18.00; R 740 left the bank (18.50).
    assert await _payment_lines(async_db, matched.json()["matched_payment_id"]) == [
        ("1100", "0.00", "740.00"),
        ("2100", "720.00", "0.00"),
        ("6100", "20.00", "0.00"),
    ]
    detail = (await owner_client.get(f"/api/v1/bills/{bill['id']}")).json()
    assert detail["balance_foreign"] == "60.00"
    assert detail["balance_zar"] == "1080.00"


async def test_foreign_amount_is_only_for_foreign_bills(owner_client: AsyncClient) -> None:
    from tests.test_bank_document_match import _zar_bill

    bill = await _zar_bill(owner_client, "Local Supplier FX", "100.00")
    uploaded = await _upload(
        owner_client, "Date,Description,Reference,Amount\n2026-09-20,EFT,S3,-50.00\n"
    )
    refused = await owner_client.post(
        f"/api/v1/bank-imports/{uploaded['id']}/lines/{uploaded['lines'][0]['id']}/match-document",
        json={"bill_id": bill["id"], "foreign_amount": "50.00"},
    )
    assert refused.status_code == 400


async def test_the_rounding_cent_of_the_statement_rate_goes_to_fx(
    owner_client: AsyncClient, async_db: AsyncSession
) -> None:
    """USD 99 999.99 at the statement's R 1 234 567.89: a 6-place rate books R 1 234 567.88,
    so the last cent also goes to 6100 and the bank agrees with the statement."""
    supplier = await owner_client.post(
        "/api/v1/suppliers", json={"name": "Factory Big USD", "default_currency": "USD"}
    )
    bill = (
        await owner_client.post(
            "/api/v1/bills",
            json={
                "supplier_id": supplier.json()["id"],
                "supplier_ref": "F-BIG",
                "issue_date": "2026-09-01",
                "currency": "USD",
                "fx_to_zar": "12.00",
                "lines": [{"description": "Container", "qty": 1, "unit_amount": "99999.99"}],
            },
        )
    ).json()
    uploaded = await _upload(
        owner_client,
        f"Date,Description,Reference,Amount\n2026-09-20,SWIFT {bill['bill_number']},S4,-1234567.89\n",
    )
    matched = await owner_client.post(
        f"/api/v1/bank-imports/{uploaded['id']}/lines/{uploaded['lines'][0]['id']}/match-document",
        json={"bill_id": bill["id"]},
    )
    assert matched.status_code == 200, matched.text
    rows = await _payment_lines(async_db, matched.json()["matched_payment_id"])
    assert ("1100", "0.00", "1234567.89") in rows
    assert ("2100", "1199999.88", "0.00") in rows
    fx = sum(Decimal(debit) - Decimal(credit) for code, debit, credit in rows if code == "6100")
    assert fx == Decimal("34568.01")
    payment = (await owner_client.get(f"/api/v1/payments?bill_id={bill['id']}")).json()["items"][0]
    assert payment["amount_zar"] == "1234567.89"
    assert payment["fx_gain_loss_zar"] == "-34568.01"
    detail = (await owner_client.get(f"/api/v1/bills/{bill['id']}")).json()
    assert detail["balance_foreign"] == detail["balance_zar"] == "0.00"
