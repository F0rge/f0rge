from __future__ import annotations

from decimal import Decimal

import pytest

from app.services.bank_csv import _parse_amount, parse_bank_csv
from f0rge_core.exceptions import ValidationError


@pytest.mark.parametrize(
    ("text", "amount"),
    [
        ("1 000,50", "1000.50"),
        ("1000,50", "1000.50"),
        ("1000,5", "1000.50"),
        ("1.000,50", "1000.50"),
        ("R 1 000,50", "1000.50"),
        ("-1 000,50", "-1000.50"),
        ("(1 000,50)", "-1000.50"),
        ("1\u202f000,50", "1000.50"),
        ("1,000.50", "1000.50"),
        ("1,000,000.00", "1000000.00"),
        ("1000.50", "1000.50"),
        ("1 000.50", "1000.50"),
        ("1,000", "1000"),
    ],
)
def test_bank_amount_formats(text: str, amount: str) -> None:
    assert _parse_amount(text, 2) == Decimal(amount)


@pytest.mark.parametrize(
    "text", ["1 00,50", "1,23,456", "1000,001", "1.00,50", "NaN", "Infinity", "1e3", "(-100)"]
)
def test_invalid_bank_amount_identifies_row_and_text(text: str) -> None:
    with pytest.raises(ValidationError) as error:
        _parse_amount(text, 3)
    assert str(error.value) == f"Row 3: invalid amount {text!r}"


def test_trailing_empty_cells_are_ignored_but_a_split_amount_is_refused() -> None:
    lines = parse_bank_csv(b"Date,Description,Amount\n2026-12-01,Bank fee,-5.00,,\n")
    assert [line["amount_zar"] for line in lines] == [Decimal("-5.00")]
    with pytest.raises(ValidationError) as error:
        parse_bank_csv(b"Date,Description,Amount\n2026-12-01,Deposit,1000,50\n")
    assert str(error.value).startswith("Row 2: too many columns")
