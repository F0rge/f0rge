import {
  PO_STATUS_LABELS,
  type DeliverySourceType,
  type DeliveryStatus,
  type InventoryLevel,
  type PurchaseOrderStatus,
  type Transfer,
  type TransferStatus,
  type WorkspaceDeliveryRow,
  type WorkspaceInboundOrderRow,
  type WorkspacePickRow,
} from "./api";
import { optionalMovementBinId } from "./bin-helpers";
import { can, canReceiveTransfer, canTransfer, type PermissionHolder } from "./permissions";
import { isQuantity } from "./quantity";
import { readWorkspaceQuery, workspaceSearch } from "./record-workspace";
import type { WorkspaceFilter } from "./record-workspace-api";
import { withSkuPanelParams } from "./sku-panel";

type StatusTag = "blue" | "teal" | "purple" | "green" | "gray";

export const TRANSFER_STATUS_TAGS: Record<TransferStatus, StatusTag> = {
  draft: "blue",
  in_transit: "teal",
  received: "green",
  cancelled: "gray",
};

export const DELIVERY_STATUS_TAGS: Record<DeliveryStatus, StatusTag> = {
  draft: "blue",
  packed: "teal",
  loaded: "purple",
  delivered: "green",
  cancelled: "gray",
};

export function formatDateTime(iso: string | null | undefined): string {
  return iso ? new Date(iso).toLocaleString("en-ZA") : "—";
}

/** A date-only value (YYYY-MM-DD) in the local calendar, not shifted by the time zone. */
export function formatDate(iso: string | null | undefined): string {
  return iso ? new Date(`${iso.slice(0, 10)}T00:00:00`).toLocaleDateString("en-ZA") : "—";
}

/** What a transfer offers this user. The server checks each action again. */
export function transferActions(transfer: Pick<Transfer, "status">, user: PermissionHolder) {
  const { status } = transfer;
  return {
    dispatch: status === "draft" && canTransfer(user),
    receive: status === "in_transit" && canReceiveTransfer(user),
    pdf: status !== "cancelled",
    // A draft cancels with stock.transfer; an in-transit one restocks the source, owner only.
    cancel: (status === "draft" && canTransfer(user)) || (status === "in_transit" && can(user, "users.manage")),
  };
}

/** v1 receive: the destination takes every dispatched unit. */
export function fullQtyReceivePayload(transfer: Pick<Transfer, "lines">) {
  return { lines: transfer.lines.map((line) => ({ line_id: line.id, qty_received: line.qty_dispatched })) };
}

export type TransferDraftLine = {
  key: string;
  skuId: string;
  qty: number | "";
  fromBinId: string;
  toBinId: string;
};

export function newTransferDraftLine(): TransferDraftLine {
  return { key: `${Date.now()}-${Math.random().toString(36).slice(2, 8)}`, skuId: "", qty: 1, fromBinId: "", toBinId: "" };
}

export function onHandAt(inventory: ReadonlyMap<string, InventoryLevel>, skuId: string, locationId: string): number {
  return inventory.get(skuId)?.locations.find((loc) => loc.location_id === locationId)?.on_hand ?? 0;
}

/** Two different locations and at least one SKU line, each a valid quantity no larger than the source holds. */
export function transferDraftValid(
  draft: { from: string; to: string; lines: readonly TransferDraftLine[] },
  onHand: (skuId: string) => number,
): boolean {
  const chosen = draft.lines.filter((line) => line.skuId);
  return Boolean(draft.from && draft.to) && draft.from !== draft.to && chosen.length > 0 &&
    chosen.every((line) => isQuantity(line.qty) && line.qty <= onHand(line.skuId));
}

/** Lines for POST /transfers: blank lines dropped, a default bin left for the server to pick. */
export function transferPayloadLines(lines: readonly TransferDraftLine[], fromDefaultBinId: string, toDefaultBinId: string) {
  return lines.filter((line) => line.skuId).map((line) => ({
    sku_id: line.skuId,
    qty: line.qty as number,
    from_bin_id: optionalMovementBinId(line.fromBinId, fromDefaultBinId),
    to_bin_id: optionalMovementBinId(line.toBinId, toDefaultBinId),
  }));
}

export const DELIVERY_SOURCE_LABELS: Record<DeliverySourceType, string> = {
  invoice: "Invoice",
  layby: "Layby",
  sales_order: "Sales order",
};

/** "Invoice INV-0012"; the type alone when the document number is unknown. */
export function deliverySource(
  row: Pick<WorkspaceDeliveryRow, "source_type" | "source_number" | "invoice_number" | "so_number" | "layby_number">,
): string {
  const number = row.source_number ?? (
    row.source_type === "invoice" ? row.invoice_number : row.source_type === "sales_order" ? row.so_number : row.layby_number
  );
  const label = DELIVERY_SOURCE_LABELS[row.source_type];
  return number ? `${label} ${number}` : label;
}

/** The delivery steps a user with (or without) sales.deliveries can take from this status. */
export function deliveryActions(status: DeliveryStatus, canMutate: boolean) {
  return {
    pack: canMutate && status === "draft",
    cancel: canMutate && status === "draft",
    load: canMutate && status === "packed",
    complete: canMutate && (status === "packed" || status === "loaded"),
  };
}

/** Kit picks carry their kit quantity; a sale's pick counts every unit it needs. */
export function pickQty(row: Pick<WorkspacePickRow, "kit_qty" | "lines">): number {
  return row.kit_qty ?? row.lines.reduce((total, line) => total + line.qty_needed, 0);
}

/** Status choices for one lifecycle of the inbound list: nothing received sits in "In transit". */
export function inboundStatusOptions(viewingReceived: boolean) {
  const statuses: PurchaseOrderStatus[] = viewingReceived ? ["received"] : ["on_water", "landed"];
  return statuses.map((value) => ({ value, label: PO_STATUS_LABELS[value] }));
}

export const LANDED_FILTER: WorkspaceFilter = { field: "status", operator: "eq", value: "landed" };
// Everything readWorkspaceQuery reads except `record`: any of them means the URL already chose a view.
const LIST_PARAMS = ["q", "lifecycle", "archived", "match", "filters", "sort", "direction", "size", "page"];

/** Only Receive's own default filter (status is landed), however the URL spells it. */
function onlyLandedFilter(params: URLSearchParams): boolean {
  const filters = readWorkspaceQuery(params).filters;
  return filters.length === 1 && filters[0].field === "status" && filters[0].operator === "eq" && filters[0].value === "landed";
}

/**
 * Where /receive should be instead, or null when the URL is fine. A bare /receive lands on
 * landed purchase orders, ready to receive, and `?po=<id>` (older links) becomes the
 * selected record. The lifecycle switch keeps filters, so the landed default is dropped in
 * the Received view, where nothing is landed.
 */
export function receiveLandingSearch(params: URLSearchParams): string | null {
  const po = params.get("po");
  const bare = !LIST_PARAMS.some((key) => params.has(key));
  const staleLanded = params.get("lifecycle") === "archived" && onlyLandedFilter(params);
  if (!po && !bare && !staleLanded) return null;
  const next = new URLSearchParams(params);
  next.delete("po");
  if (po) next.set("record", po);
  if (bare) next.set("filters", JSON.stringify([LANDED_FILTER]));
  if (staleLanded) next.delete("filters");
  return next.toString();
}

/**
 * The workspace URL after an action on one record: that record selected, so the details
 * pane never moves to another one. An action that closes it (receive, cancel, deliver)
 * opens the closed view, newest change first, without status filters (each lifecycle has
 * its own statuses), so the record and its new state are on screen.
 */
export function recordSearch(params: URLSearchParams, id: string, defaultSort: string, closed: boolean): string {
  const query = readWorkspaceQuery(params, defaultSort);
  const next = closed
    ? {
        ...query,
        lifecycle: "archived" as const,
        filters: query.filters.filter((filter) => filter.field !== "status"),
        sort: { field: "updated_at", direction: "desc" as const },
        offset: 0,
      }
    : query;
  return withSkuPanelParams(workspaceSearch(next, id), params);
}

/** Stock on hand, filtered to SKUs with stock on order. */
export function stockOnOrderHref(): string {
  const query = readWorkspaceQuery(new URLSearchParams(), "name");
  return `/stock?${workspaceSearch({ ...query, filters: [{ field: "on_order", operator: "gt", value: 0 }] })}`;
}

/** Whether a purchase order can be received here, or why not. */
export function receiveState(row: Pick<WorkspaceInboundOrderRow, "status">): "ready" | "not_landed" | "received" {
  if (row.status === "received") return "received";
  return row.status === "landed" ? "ready" : "not_landed";
}
