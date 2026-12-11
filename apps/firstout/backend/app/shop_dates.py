from __future__ import annotations

from datetime import date, datetime, timezone
from typing import Optional
from zoneinfo import ZoneInfo

_SHOP_ZONE = ZoneInfo("Africa/Johannesburg")


def shop_date(instant: datetime) -> date:
    """Get the shop's calendar day for an instant. Legacy naive timestamps are UTC."""
    if instant.tzinfo is None:
        instant = instant.replace(tzinfo=timezone.utc)
    return instant.astimezone(_SHOP_ZONE).date()


def shop_today(instant: Optional[datetime] = None) -> date:
    return shop_date(datetime.now(timezone.utc) if instant is None else instant)
