from __future__ import annotations

import uuid
from collections import defaultdict
from dataclasses import dataclass
from decimal import Decimal
from typing import Optional, Sequence

from app.models.pick import Pick
from app.models.transfer import Transfer, TransferStatus

OriginSku = tuple[uuid.UUID, uuid.UUID]


@dataclass(frozen=True)
class StagingCoverage:
    missing: dict[OriginSku, Decimal]
    pending: dict[OriginSku, Decimal]

    @property
    def ready(self) -> bool:
        return not self.missing and not self.pending


def staging_coverage(
    pick: Pick, destination: uuid.UUID, transfers: Sequence[Transfer]
) -> Optional[StagingCoverage]:
    """Account for each allocation by source, SKU and destination.

    A cancelled transfer contributes nothing. Only a recorded receipt can satisfy
    a remote allocation; a draft or dispatch prevents a duplicate retry.
    """
    if not pick.lines:
        return None
    required: dict[OriginSku, Decimal] = defaultdict(Decimal)
    for line in pick.lines:
        if sum(item.qty for item in line.allocations) != line.qty_needed:
            return None
        for item in line.allocations:
            if item.location_id != destination:
                required[item.location_id, line.sku_id] += item.qty

    pending: dict[OriginSku, Decimal] = defaultdict(Decimal)
    for transfer in transfers:
        if transfer.status == TransferStatus.CANCELLED:
            continue
        if transfer.to_location_id != destination or not transfer.lines:
            return None
        for line in transfer.lines:
            key = (transfer.from_location_id, line.sku_id)
            received = transfer.status == TransferStatus.RECEIVED
            qty = line.qty_received if received else line.qty_dispatched
            if qty is None or qty <= 0 or qty > required.get(key, 0):
                return None
            required[key] -= qty
            if not received:
                pending[key] += qty

    return StagingCoverage({key: qty for key, qty in required.items() if qty}, dict(pending))
