from __future__ import annotations

from datetime import date, datetime

import pytest

from app.shop_dates import shop_date, shop_today

pytestmark = pytest.mark.no_db


@pytest.mark.parametrize(
    ("timestamp", "expected"),
    [
        ("2026-12-10T21:59:59+00:00", date(2026, 12, 10)),
        ("2026-12-10T22:00:00+00:00", date(2026, 12, 11)),
    ],
)
def test_shop_today_rolls_over_at_midnight_in_johannesburg(timestamp: str, expected: date) -> None:
    assert shop_today(datetime.fromisoformat(timestamp)) == expected


def test_shop_date_treats_legacy_timestamp_without_offset_as_utc() -> None:
    assert shop_date(datetime(2026, 12, 10, 22, 30)) == date(2026, 12, 11)
