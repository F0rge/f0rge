from __future__ import annotations

import datetime
import hashlib
import json
import uuid
from decimal import Decimal, InvalidOperation
from types import SimpleNamespace
from typing import Optional, Union

from f0rge_core.exceptions import ValidationError
from pydantic import BaseModel

from app.schemas.price_list import PriceListResponse
from app.schemas.record_workspace import WorkspaceDeliveryRow, WorkspaceFilter, WorkspaceQuery
from app.schemas.sku import SkuResponse
from app.shop_dates import shop_date

# A full response, or the light row standing in for it (record_workspace_index.py).
WorkspaceRecord = Union[BaseModel, SimpleNamespace]


def revision(row: BaseModel) -> str:
    # Additive read projections must not invalidate previously signed bulk selections.
    exclude = set()
    if isinstance(row, WorkspaceDeliveryRow):
        exclude.add("line_count")
    elif isinstance(row, SkuResponse):
        exclude.add("photo_version")
    elif isinstance(row, PriceListResponse):
        exclude.add("is_cin7_generated")
    return payload_hash(_canonical(row.model_dump(mode="python", exclude=exclude)))


def _canonical(value):
    """Database numeric scale and relationship load order are not edits."""
    if isinstance(value, Decimal):
        return format(value.normalize(), "f") if value else "0"
    if isinstance(value, dict):
        return {key: _canonical(item) for key, item in value.items()}
    if isinstance(value, list):
        items = [_canonical(item) for item in value]
        if items and all(
            isinstance(item, dict) and ("id" in item or "sku_id" in item) for item in items
        ):
            items.sort(key=lambda item: str(item.get("id", item.get("sku_id"))))
        return items
    return value


def serialized_payload(payload: dict) -> str:
    return json.dumps(payload, sort_keys=True, separators=(",", ":"), default=str)


def payload_hash(payload: dict) -> str:
    return hashlib.sha256(serialized_payload(payload).encode()).hexdigest()


def archived(row: WorkspaceRecord, field: str) -> bool:
    if not field:
        return False
    value = bool(getattr(row, field, False))
    return not value if field == "is_active" else value


# In order: a delivery, return or credit note is labelled by its own number before the invoice
# number it also carries, and a quote by its number before its sales order's.
LABEL_FIELDS = (
    "name",
    "display_name",
    "delivery_number",
    "transfer_number",
    "po_number",
    "number",
    "return_number",
    "credit_note_number",
    "journal_number",
    "invoice_number",
    "quote_number",
    "so_number",
    "layby_number",
    "bill_number",
    "email",
)


def label(row: WorkspaceRecord) -> str:
    return str(next(filter(None, (getattr(row, field, None) for field in LABEL_FIELDS)), row.id))


def scalar(value, kind: str):
    if value is None:
        return None
    try:
        if kind == "number":
            result = Decimal(str(value))
            if not result.is_finite():
                raise ValueError
            return result
        if kind == "boolean":
            if value is True or value == "true":
                return True
            if value is False or value == "false":
                return False
            raise ValueError
        if kind == "date":
            if isinstance(value, datetime.datetime):
                return shop_date(value).isoformat()
            if isinstance(value, datetime.date):
                return value.isoformat()
            return datetime.date.fromisoformat(str(value)).isoformat()
        if isinstance(value, list):
            return " ".join(str(part) for part in value).casefold()
        return str(getattr(value, "value", value)).casefold()
    except (ValueError, InvalidOperation, TypeError) as exc:
        raise ValidationError(f"Invalid {kind} filter value") from exc


def _sort_scalar(value, kind: str):
    """Like ``scalar``, but a timestamp sorts by its full UTC time, not just its day.

    Filters keep ``scalar``'s day-level dates, so ``created_at eq 2026-11-30`` matches any time.
    """
    if kind == "date" and isinstance(value, datetime.datetime):
        if value.tzinfo is not None:
            value = value.astimezone(datetime.timezone.utc).replace(tzinfo=None)
        # Fixed width, so it orders as text after a same-day plain date ("YYYY-MM-DD").
        return value.isoformat(timespec="microseconds")
    return scalar(value, kind)


def validate_filters(query: WorkspaceQuery, fields: dict[str, str]) -> None:
    for condition in query.filters:
        if condition.field not in fields:
            raise ValidationError(f"Unsupported filter field: {condition.field}")
        kind = fields[condition.field]
        if condition.operator in {"gt", "gte", "lt", "lte"} and kind not in {"number", "date"}:
            raise ValidationError("Ranges require a number or date field")
        if condition.operator == "contains" and kind not in {"text", "text_any"}:
            raise ValidationError("Contains requires a text field")
        if condition.operator not in {"empty", "not_empty"}:
            if condition.value is None:
                raise ValidationError("A filter value is required")
            scalar(condition.value, kind)
    if query.sort and query.sort.field not in fields:
        raise ValidationError(f"Unsupported sort field: {query.sort.field}")


def matches(value, condition: WorkspaceFilter, fields: dict[str, str]) -> bool:
    empty = value is None or value == "" or value == []
    if condition.operator == "empty":
        return empty
    if condition.operator == "not_empty":
        return not empty
    if empty:
        return condition.operator == "ne"
    if fields[condition.field] == "text_any":
        # A list of names (main and other materials): eq/contains match any one of them.
        right = scalar(condition.value, "text")
        found = [scalar(item, "text") for item in value]
        if condition.operator == "contains":
            return any(right in item for item in found)
        return (right in found) == (condition.operator == "eq")
    left = scalar(value, fields[condition.field])
    right = scalar(condition.value, fields[condition.field])
    if condition.operator == "eq":
        return left == right
    if condition.operator == "ne":
        return left != right
    if condition.operator == "contains":
        return right in left
    if condition.operator == "gt":
        return left > right
    if condition.operator == "gte":
        return left >= right
    if condition.operator == "lt":
        return left < right
    return left <= right


def searched_fields(fields: dict[str, str], searched_ids: frozenset[str] = frozenset()) -> set[str]:
    """The free-text search reads text fields, but not ids (``id`` or ``*_id``): a fragment of a
    hidden UUID is not a match. Ids stay filterable and sortable. The browser engine keeps the
    same rule. ``searched_ids`` names the ids a resource shows and searches on purpose (the
    audit log's record and operation ids, which its list endpoint also searched)."""
    return {
        field
        for field, kind in fields.items()
        if kind == "text"
        and (field in searched_ids or (field != "id" and not field.endswith("_id")))
    }


def filter_rows(
    rows: list[WorkspaceRecord],
    query: WorkspaceQuery,
    fields: dict[str, str],
    derived_values: Optional[dict[str, dict[uuid.UUID, Decimal]]] = None,
    *,
    ordered: bool = False,
    searched_ids: frozenset[str] = frozenset(),
) -> list[WorkspaceRecord]:
    """Matching rows, sorted. ``ordered`` rows arrive in their list endpoint's order: rows that
    tie on the sort keep it (both directions), and without a sort it is the order. Other rows
    tie-break by id, so pages stay stable."""
    validate_filters(query, fields)
    searched = searched_fields(fields, searched_ids)

    def get_value(row: WorkspaceRecord, field: str):
        if derived_values is not None and field in derived_values:
            return derived_values[field].get(row.id, Decimal(0))
        return getattr(row, field, None)

    q = query.q.strip().casefold()
    result = []
    for row in rows:
        if q and not any(q in str(get_value(row, field) or "").casefold() for field in searched):
            continue
        values = [
            matches(get_value(row, condition.field), condition, fields)
            for condition in query.filters
        ]
        if values and not (all(values) if query.match == "all" else any(values)):
            continue
        result.append(row)
    if not ordered:
        result.sort(key=lambda row: str(row.id))
    if query.sort:
        field = query.sort.field

        def sort_value(row: WorkspaceRecord):
            value = get_value(row, field)
            return value is None, _sort_scalar(value, fields[field]) if value is not None else ""

        # A reversed Python sort is still stable: ties keep the order above.
        result.sort(
            key=sort_value,
            reverse=query.sort.direction == "desc",
        )
    elif not ordered:
        result.sort(key=lambda row: label(row).casefold())
    return result
