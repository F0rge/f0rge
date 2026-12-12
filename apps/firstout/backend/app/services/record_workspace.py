"""The record workspace seam: complete scoped queries and reviewed bulk actions."""

from __future__ import annotations

import json
import uuid
from decimal import Decimal
from types import SimpleNamespace
from typing import Optional

from pydantic import BaseModel
from sqlalchemy.ext.asyncio import AsyncSession

import datetime

from app.crud.price_list import PriceListCRUD
from app.crud.purchase_order import LocationStockCRUD
from app.crud.reorder import below_reorder_min_sku_ids
from app.crud.sku_stock_figures import held_by_sku_id, on_order_by_sku_id
from app.exceptions import ForbiddenError
from app.schemas.account import AccountResponse
from app.schemas.role import RoleResponse
from app.schemas.price_list import PriceListResponse
from app.schemas.location import LocationResponse
from app.schemas.record_workspace import (
    WorkspaceBlocked,
    WorkspaceCatalogueRow,
    WorkspaceCounts,
    WorkspaceDeliveryRow,
    WorkspaceEligible,
    WorkspaceInboundOrderRow,
    WorkspacePickRow,
    WorkspacePreflight,
    WorkspacePreflightResponse,
    WorkspacePriceListRow,
    WorkspaceQuery,
    WorkspaceQueryResponse,
    WorkspaceSkuRow,
    WorkspaceStockLocation,
    WorkspaceTransferRow,
)
from app.services.audit_hub import AuditHubService
from app.services.bills import BillService
from app.services.credit_notes import CreditNoteService
from app.services.customers_crm import CustomersCrmService
from app.services.customer_credit import CREDIT_OVERRIDE_KEYS
from app.services.deliveries import DeliveriesService
from app.services.invoices import InvoiceService
from app.services.journals import JournalService, journals_visible_to
from app.services.laybys import LaybysService
from app.services.payments import PaymentService
from app.services.permissions import PermissionService
from app.services.picks import PickService
from app.services.price_lists import PriceListService
from app.services.proformas import ProformaService
from app.services.purchase_orders import PurchaseOrderService
from app.services.quotes import QuotesService
from app.services.record_workspace_actions import blocked_reason, validate_patch
from app.services.record_workspace_filters import (
    LABEL_FIELDS,
    archived,
    filter_rows,
    label,
    revision,
    searched_fields,
    serialized_payload,
)
from app.services.record_workspace_index import light_rows
from app.services.record_workspace_registry import DEFINITIONS
from app.services.records import RecordsService
from app.services.record_workspace_tokens import (
    issue_token,
    read_token,
    require_signing_key,
    signing_key,
)
from app.services.repeating_invoices import RepeatingInvoiceService
from app.services.sales_orders import SalesOrdersService
from app.services.suppliers import SupplierService
from app.services.users import UserService
from app.services.skus import SkuService
from app.services.sku_archive import SkuArchiveService
from app.services.stock_availability import StockAvailability
from app.services.stock_returns import StockReturnsService
from app.services.transfers import TransferService
from f0rge_core.exceptions import NotFoundError, ValidationError


SERVICES = {
    "skus": SkuService,
    "customers": CustomersCrmService,
    "suppliers": SupplierService,
    "proformas": ProformaService,
    "price-lists": PriceListService,
    "quotes": QuotesService,
    "payments": PaymentService,
    "bills": BillService,
    "invoices": InvoiceService,
    "repeating-invoices": RepeatingInvoiceService,
    "transfers": TransferService,
    "picks": PickService,
    "deliveries": DeliveriesService,
    "inbound-orders": PurchaseOrderService,
    "purchase-orders": PurchaseOrderService,
    "sales-orders": SalesOrdersService,
    "laybys": LaybysService,
    "returns": StockReturnsService,
    "credit-notes": CreditNoteService,
    "journals": JournalService,
    "users": UserService,
}
# These response models contain only columns and the same derived fields as the index.
INDEX_RESPONSES = {
    "accounts": AccountResponse,
    "locations": LocationResponse,
    "roles": RoleResponse,
}

# Warehouse rows: the list endpoint's own response plus the columns the workspace derives from it.
DERIVED_ROWS = {
    "transfers": WorkspaceTransferRow,
    "picks": WorkspacePickRow,
    "deliveries": WorkspaceDeliveryRow,
    "inbound-orders": WorkspaceInboundOrderRow,
    # One row model for both purchase order lists: a second model with the same fields would
    # tie in the WorkspaceRow union and serialise one list's rows as the other's.
    "purchase-orders": WorkspaceInboundOrderRow,
}

# Read-only reports: every row the list endpoint would page through for this viewer, from the
# endpoint's own service (its visibility rules and cost masking included). No light index:
# these rows are already flat SQL projections.
REPORTS = {
    "audit-events": lambda db, actor: AuditHubService(db).list_events(actor, None),
    "stock-by-bin": lambda db, actor: RecordsService(db).stock_by_bin(None),
    "sales-history": lambda db, actor: RecordsService(db).sales_history(None),
    "purchase-history": lambda db, actor: RecordsService(db).purchase_history(actor, None),
    "supplier-prices": lambda db, actor: RecordsService(db).supplier_prices(actor, None),
}

# Indexed resources whose rows depend on the viewer, as their list endpoint's do.
VIEWER_SCOPES = {"journals": journals_visible_to}


class RecordWorkspaceService:
    def __init__(self, db: AsyncSession) -> None:
        self.db = db
        self.permissions = PermissionService(db)

    async def require_access(self, resource: str, actor: uuid.UUID, action="", patch=None):
        definition = DEFINITIONS[resource]
        key = definition.permission if action else definition.read_permission
        if resource == "customers" and action == "edit":
            await CustomersCrmService(self.db)._assert_patch_permissions(actor, set(patch or {}))
        elif key and not await self.permissions.has_permission(actor, key):
            raise ForbiddenError("You do not have permission to perform this action")
        if action and action not in definition.actions:
            raise ValidationError("This action is not supported for these records")
        return definition

    async def load(
        self, resource: str, ids: list[uuid.UUID], actor: uuid.UUID
    ) -> dict[uuid.UUID, BaseModel]:
        """Full responses by id, for reviewing and executing. Ids that are not records of this
        resource in this business are left out."""
        found = await light_rows(
            self.db, resource, ids=ids, where=await self._viewer_scope(resource, actor)
        )
        return await self._responses(resource, [row.id for row in found], actor)

    async def _viewer_scope(self, resource: str, actor: uuid.UUID) -> list:
        scope = VIEWER_SCOPES.get(resource)
        return await scope(self.db, actor) if scope else []

    async def _responses(
        self, resource: str, ids: list[uuid.UUID], actor: uuid.UUID
    ) -> dict[uuid.UUID, BaseModel]:
        """The one mapping behind query, preflight and execute, so their revisions agree.
        ``ids`` must come from ``light_rows``, which knows what the resource lists."""
        if not ids:
            return {}
        if resource in INDEX_RESPONSES:
            model = INDEX_RESPONSES[resource]
            rows = [
                model.model_validate(vars(row))
                for row in await light_rows(self.db, resource, model.model_fields, ids)
            ]
        else:
            # SKU and transfer responses hide costs from a viewer without stock.cost.view.
            viewer = (actor,) if resource in {"skus", "transfers"} else ()
            rows = await SERVICES[resource](self.db).list_by_ids(ids, *viewer)
        if resource in DERIVED_ROWS:
            rows = [DERIVED_ROWS[resource](**row.model_dump()) for row in rows]
        return {row.id: row for row in rows}

    async def row(self, resource: str, record_id: uuid.UUID, actor: uuid.UUID) -> BaseModel:
        """Reload just the reviewed record."""
        record = (await self.load(resource, [record_id], actor)).get(record_id)
        if record is None:
            raise NotFoundError("Record not found")
        return record

    async def query(
        self, resource: str, query: WorkspaceQuery, actor: uuid.UUID
    ) -> WorkspaceQueryResponse:
        definition = await self.require_access(resource, actor)
        requested_fields = {condition.field for condition in query.filters}
        if query.sort:
            requested_fields.add(query.sort.field)
        if (
            resource == "customers"
            and "on_hold" in requested_fields
            and not await self.permissions.has_any(actor, CREDIT_OVERRIDE_KEYS)
        ):
            raise ForbiddenError("Credit fields require additional permission")
        searched = (
            searched_fields(definition.fields, definition.searched_ids)
            if query.q.strip()
            else set()
        )
        index_fields = requested_fields | searched
        if query.sort is None:
            index_fields.update(LABEL_FIELDS)
        report = REPORTS.get(resource)
        rows = (
            (await report(self.db, actor)).items
            if report
            else await light_rows(
                self.db, resource, index_fields, where=await self._viewer_scope(resource, actor)
            )
        )
        active = [row for row in rows if not archived(row, definition.archive_field)]
        past = [row for row in rows if archived(row, definition.archive_field)]
        candidates = (
            rows if query.lifecycle == "all" else past if query.lifecycle == "archived" else active
        )
        catalogue = resource == "skus" and query.projection == "catalogue"
        stock_locations = None
        derived: dict[str, dict] = {}
        if resource == "skus":
            stock_locations, derived = await self._sku_figures(
                candidates, requested_fields, catalogue
            )
        matching = filter_rows(
            candidates,
            query,
            definition.fields,
            derived,
            ordered=report is not None,
            searched_ids=definition.searched_ids,
        )
        page = matching[query.offset : query.offset + query.limit]
        token = None
        # A read-only resource has nothing to select for: load and sign only the page.
        bulk_available = bool(definition.actions) and signing_key() is not None
        selectable = len(matching) <= 500 and bulk_available
        # Full responses for the page, and for every match when a token freezes their revisions.
        needed = matching if selectable else page
        needed_ids = [row.id for row in needed]
        if resource == "price-lists" and not query.include_items:
            records, revisions = await self._price_summaries(needed_ids)
        else:
            records = (
                {row.id: row for row in needed}
                if report
                else await self._responses(resource, needed_ids, actor)
            )
            revisions = {str(record_id): revision(record) for record_id, record in records.items()}
        if selectable:
            token = issue_token(
                "selection",
                resource,
                actor,
                {"ids": [str(row.id) for row in matching], "revisions": revisions},
            )
        items = [records[row.id] for row in page]
        # Stock is a read projection. Bulk preflight/execute still compare original SKU revisions.
        if catalogue:
            # Hash the original viewer-specific responses above: even edits to fields hidden
            # from the compact table must invalidate a selection made before the edit.
            on_hand = derived.get("on_hand")
            if on_hand is None:
                on_hand = await LocationStockCRUD(self.db).catalogue_on_hand(
                    [row.id for row in page]
                )
            items = [
                WorkspaceCatalogueRow(
                    id=sku.id,
                    name=sku.name,
                    our_ref=sku.our_ref,
                    category=sku.category,
                    subcategory=sku.subcategory,
                    preferred_supplier_name=sku.preferred_supplier_name,
                    is_kit=sku.is_kit,
                    retail_inc_vat=sku.retail_inc_vat,
                    photo_version=sku.photo_version,
                    on_hand=on_hand.get(sku.id, Decimal(0)),
                )
                for sku in items
            ]
        elif resource == "skus":
            items = await self._add_catalogue_stock(items, stock_locations, derived)
        if resource == "price-lists" and query.include_items:
            items = [
                WorkspacePriceListRow(
                    **row.model_dump(exclude={"items"}),
                    item_count=len(row.items),
                    items=row.items,
                )
                for row in items
            ]
        return WorkspaceQueryResponse(
            items=items,
            total=len(matching),
            counts=WorkspaceCounts(active=len(active), archived=len(past)),
            revisions={key: revisions[key] for key in (str(item.id) for item in items)},
            selection_token=token,
            selection_ids=[row.id for row in matching] if token else [],
            selection_count=len(matching),
            bulk_available=bulk_available,
        )

    async def _price_summaries(
        self, ids: list[uuid.UUID]
    ) -> tuple[dict[uuid.UUID, WorkspacePriceListRow], dict[str, str]]:
        if not ids:
            return {}, {}
        headers = await light_rows(self.db, "price-lists", PriceListResponse.model_fields, ids)
        by_id = {row.id: row for row in headers}
        parts = []
        for row in headers:
            # Same sorted JSON and datetime representation as revision(PriceListResponse).
            header = serialized_payload({**vars(row), "items": []})
            before, after = header.split('"items":[]')
            parts.append(
                {
                    "id": str(row.id),
                    "prefix": before + '"items":[',
                    "suffix": "]" + after,
                }
            )
        records, revisions = {}, {}
        for digest in await PriceListCRUD(self.db).workspace_price_digests(json.dumps(parts)):
            row = by_id[digest.id]
            records[row.id] = WorkspacePriceListRow(
                **vars(row), items=[], item_count=digest.item_count
            )
            revisions[str(row.id)] = digest.revision
        return records, revisions

    async def _sku_figures(
        self, candidates: list[SimpleNamespace], requested_fields: set[str], catalogue: bool
    ) -> tuple[Optional[dict], dict[str, dict]]:
        """Derived values for every candidate, fetched in bulk only when a filter or the sort
        needs them; the page fills the rest in ``_add_catalogue_stock``."""
        ids = [row.id for row in candidates]
        derived: dict[str, dict] = {}
        stock_locations = None
        if catalogue and "on_hand" in requested_fields and "stocked_at" not in requested_fields:
            derived["on_hand"] = await LocationStockCRUD(self.db).catalogue_on_hand()
        elif requested_fields & {"on_hand", "stocked_at"}:
            stock_locations = await LocationStockCRUD(self.db).on_hand_locations_by_sku_id()
            derived["on_hand"] = {
                sku_id: sum((qty for _, _, qty in locations), Decimal(0))
                for sku_id, locations in stock_locations.items()
            }
            # ponytail: the row's own per-location stock (on hand > 0, any location, archived
            # included), so the filter matches what the By location column shows.
            derived["stocked_at"] = {
                sku_id: [name for _, name, _ in stock_locations.get(sku_id, [])] for sku_id in ids
            }
        if "held" in requested_fields:
            derived["held"] = await held_by_sku_id(self.db)
        if "available" in requested_fields:
            derived["available"] = await _available(self.db, ids)
        if "on_order" in requested_fields:
            derived["on_order"] = await on_order_by_sku_id(self.db)
        if "below_reorder_min" in requested_fields:
            below = await below_reorder_min_sku_ids(self.db)
            derived["below_reorder_min"] = {sku_id: sku_id in below for sku_id in ids}
        return stock_locations, derived

    async def _add_catalogue_stock(
        self,
        page: list[BaseModel],
        locations_by_id: Optional[dict[uuid.UUID, list[tuple[uuid.UUID, str, Decimal]]]],
        derived: dict[str, dict],
    ) -> list[BaseModel]:
        """Stock figures for one page: reused from ``derived`` when already fetched for every
        candidate, else one bulk query per figure for the page (never per row)."""
        sku_ids = [row.id for row in page]
        if locations_by_id is None:
            locations_by_id = await LocationStockCRUD(self.db).on_hand_locations_by_sku_id(sku_ids)
        on_order_by_id = (
            derived["on_order"]
            if "on_order" in derived
            else await on_order_by_sku_id(self.db, sku_ids)
        )
        held_by_id = (
            derived["held"] if "held" in derived else await held_by_sku_id(self.db, sku_ids)
        )
        available_by_id = (
            derived["available"] if "available" in derived else await _available(self.db, sku_ids)
        )
        below = (
            {sku_id for sku_id, flag in derived["below_reorder_min"].items() if flag}
            if "below_reorder_min" in derived
            else await below_reorder_min_sku_ids(self.db, sku_ids)
        )
        items: list[BaseModel] = []
        for sku in page:
            locations = locations_by_id.get(sku.id, [])
            items.append(
                WorkspaceSkuRow(
                    **sku.model_dump(),
                    on_hand=sum((qty for _, _, qty in locations), Decimal(0)),
                    held=held_by_id.get(sku.id, Decimal(0)),
                    on_order=on_order_by_id.get(sku.id, Decimal(0)),
                    available=available_by_id[sku.id],
                    below_reorder_min=sku.id in below,
                    stock_locations=[
                        WorkspaceStockLocation(location_id=id_, location_name=name, on_hand=qty)
                        for id_, name, qty in locations
                    ],
                )
            )
        return items

    async def preflight(
        self, resource: str, body: WorkspacePreflight, actor: uuid.UUID
    ) -> WorkspacePreflightResponse:
        definition = await self.require_access(resource, actor, body.action, body.patch)
        await self.require_access(resource, actor)
        require_signing_key()
        patch = (
            validate_patch(resource, body.patch, definition.editable)
            if body.action == "edit"
            else {}
        )
        ids = [str(value) for value in dict.fromkeys(body.ids)]
        revisions = body.revisions
        if body.selection_token:
            selection = read_token(body.selection_token, "selection", resource, actor)
            excluded = {str(value) for value in body.excluded_ids}
            ids = [value for value in selection["ids"] if value not in excluded]
            revisions = selection["revisions"]
        if not ids or len(ids) > 500:
            raise ValidationError(
                "Choose between 1 and 500 records; refine filters for a larger result"
            )
        if len(str(patch)) > 16000:
            raise ValidationError("The bulk changes are too large")
        found = await self.load(resource, [uuid.UUID(value) for value in ids], actor)
        records = {str(record_id): record for record_id, record in found.items()}
        eligible, blocked, expected, dependencies = [], [], {}, {}
        for record_id in ids:
            row = records.get(record_id)
            reason = "Record is no longer available" if row is None else None
            if row is not None:
                current_revision = revision(row)
                if revisions.get(record_id, current_revision) != current_revision:
                    reason = "Record changed since selection; refresh and review again"
                else:
                    if resource == "skus":
                        past = archived(row, definition.archive_field)
                        if (body.action == "archive") == past:
                            reason = (
                                "This record is already inactive"
                                if past
                                else "This record is already active"
                            )
                    else:
                        reason = await self.eligibility(resource, body.action, row, len(ids), patch)
            impact = (
                await SkuArchiveService(self.db).impact(row.id, body.action)
                if resource == "skus" and row is not None
                else None
            )
            if impact and not reason:
                reason = impact.reason
            if reason:
                blocked.append(
                    WorkspaceBlocked(
                        id=record_id,
                        label=label(row) if row else "Unavailable record",
                        reason=reason,
                        warnings=impact.warnings if impact else [],
                        dependencies=impact.dependencies if impact else [],
                    )
                )
            else:
                eligible.append(
                    WorkspaceEligible(
                        id=row.id,
                        label=label(row),
                        warnings=impact.warnings if impact else [],
                    )
                )
                if impact:
                    dependencies[record_id] = impact.fingerprint
                expected[record_id] = revision(row)
        token = issue_token(
            "preflight",
            resource,
            actor,
            {
                "action": body.action,
                "patch": patch,
                "ids": [str(row.id) for row in eligible],
                "revisions": expected,
                "dependencies": dependencies,
            },
        )
        return WorkspacePreflightResponse(
            preflight_token=token,
            eligible=eligible,
            blocked=blocked,
            eligible_count=len(eligible),
            blocked_count=len(blocked),
        )

    async def eligibility(self, resource: str, action: str, row, count: int, patch: dict):
        definition = DEFINITIONS[resource]
        past = archived(row, definition.archive_field)
        if action in {"archive", "disable", "pause"} and past:
            return "This record is already inactive"
        if action in {"restore", "enable", "resume"} and not past:
            return "This record is already active"
        return await blocked_reason(self.db, resource, action, row, count, patch)


async def _available(db: AsyncSession, sku_ids: list[uuid.UUID]) -> dict[uuid.UUID, Decimal]:
    now = datetime.datetime.now(datetime.timezone.utc)
    figures = await StockAvailability(db).company_available(sku_ids, now)
    return {sku_id: max(Decimal(0), figures.get(sku_id, Decimal(0))) for sku_id in sku_ids}
