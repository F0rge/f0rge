"""Credit notes reduce an invoice's balance and settlement status (model + migration 121)."""

from __future__ import annotations

from decimal import Decimal

import pytest
import sqlalchemy as sa

from app.models.tax_invoice import TaxInvoice, _sync_invoice_payment_status
from app.services.settlement import SettlementStatus

pytestmark = pytest.mark.no_db

PAID, PART, UNPAID = (
    SettlementStatus.PAID,
    SettlementStatus.PARTIALLY_PAID,
    SettlementStatus.UNPAID,
)

# (total, paid, credited) -> (status, balance)
CASES = {
    "unpaid, full credit": (("115", "0", "115"), (PAID, "0")),
    "unpaid, partial credit": (("115", "0", "15"), (UNPAID, "100")),
    "partial credit, then rest paid": (("115", "100", "15"), (PAID, "0")),
    "part paid, partial credit": (("115", "50", "15"), (PART, "50")),
    "paid, then fully credited": (("115", "115", "115"), (PAID, "-115")),
    "no credit, unpaid": (("115", "0", "0"), (UNPAID, "115")),
    "no credit, part paid": (("115", "50", "0"), (PART, "65")),
    "no credit, paid": (("115", "115", "0"), (PAID, "0")),
    "zero total": (("0", "0", "0"), (UNPAID, "0")),
}


@pytest.mark.parametrize("case", CASES)
def test_status_and_balance_take_credit_notes_off(case):
    (total, paid, credited), (status, balance) = CASES[case]
    invoice = TaxInvoice(
        total_inc_vat=Decimal(total), amount_paid=Decimal(paid), amount_credited=Decimal(credited)
    )
    _sync_invoice_payment_status(None, None, invoice)
    assert invoice.payment_status == status
    assert invoice.balance == Decimal(balance)


def test_balance_is_in_cents_in_python_and_sql():
    # total_inc_vat keeps four decimals; a sub-cent residue is not owing.
    invoice = TaxInvoice(
        total_inc_vat=Decimal("38.3249"), amount_paid=Decimal("0"), amount_credited=Decimal("38.32")
    )
    assert invoice.balance == Decimal("0.00")
    compiled = str(sa.select(TaxInvoice.balance > 0).compile())
    assert "round(" in compiled


def test_new_invoice_without_credit_keeps_payments_rule():
    invoice = TaxInvoice(total_inc_vat=Decimal("115"), amount_paid=Decimal("20"))
    _sync_invoice_payment_status(None, None, invoice)
    assert invoice.payment_status == PART
    assert invoice.balance == Decimal("95")
