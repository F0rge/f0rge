from __future__ import annotations

from collections.abc import Callable, Sequence
from typing import Any


def items_label(lines: Sequence[Any], name_of: Callable[[Any], Any]) -> str:
    """A document's lines in one cell: "REF — name +2"."""
    if not lines:
        return "—"
    base = f"{lines[0].sku.our_ref} — {name_of(lines[0])}"
    return base if len(lines) == 1 else f"{base} +{len(lines) - 1}"
