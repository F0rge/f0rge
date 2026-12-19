import type { components } from "./generated/api-schema";

export const CONFIRM_SPLIT_REQUIRED_MESSAGE = "confirm_split required";

type Schema = components["schemas"];

export type PickStatus = Schema["PickStatus"];
export type PickAllocation = Schema["PickAllocationResponse"];
export type PickLine = Schema["PickLineResponse"];
export type PickDocument = Schema["PickResponse"];
export type PickPreview = Schema["PickPreviewResponse"];
/** One origin per pick: the schema cannot say so, the API refuses anything else. */
export type CreatePickPayload =
  | { sku_id: string; qty: number; customer_id?: string }
  | { invoice_id: string }
  | { layby_id: string }
  | { sales_order_line_id: string };
export type UpdatePickPayload = { lines: Required<Schema["PickLineUpdate"]>[] };
/** The allocator's choice on live stock for a draft pick, not saved (GET /picks/{id}/default-allocations). */
export type PickDefaultAllocations = Schema["PickDefaultAllocationsResponse"];

export type PickQtyMap = Record<string, Record<string, number>>;

export const PICK_STATUS_LABELS: Record<PickStatus, string> = {
  draft: "Draft",
  confirmed: "Confirmed",
  picking: "Picking",
  staged: "Staged",
  cancelled: "Cancelled",
};

export function pickStatusTagType(
  status: PickStatus,
): "blue" | "teal" | "purple" | "green" | "gray" {
  if (status === "draft") {
    return "blue";
  }
  if (status === "confirmed") {
    return "teal";
  }
  if (status === "picking") {
    return "purple";
  }
  if (status === "staged") {
    return "green";
  }
  return "gray";
}

export function isConfirmSplitRequiredMessage(message: string): boolean {
  return (
    message === CONFIRM_SPLIT_REQUIRED_MESSAGE ||
    message.toLowerCase().includes(CONFIRM_SPLIT_REQUIRED_MESSAGE)
  );
}

export function firstWarehouseId(
  locations: { id: string; type: string; is_archived: boolean }[],
): string {
  return locations.find((loc) => !loc.is_archived && loc.type === "warehouse")?.id ?? "";
}

export function picksCreateHref(skuId: string, qty: number): string {
  const params = new URLSearchParams();
  params.set("prefill_sku", skuId); // not "sku": that opens the SKU panel
  params.set("qty", String(qty));
  return `/picks?${params.toString()}`;
}

export function isPickEditable(status: PickStatus): boolean {
  return status === "draft";
}

export function canConfirmPick(status: PickStatus): boolean {
  return status === "draft";
}

export function canCompletePick(status: PickStatus): boolean {
  return status === "confirmed" || status === "picking";
}

export function canCancelPick(status: PickStatus): boolean {
  return status === "draft" || status === "confirmed";
}

export function qtyMapFromAllocations(lines: PickDefaultAllocations["lines"]): PickQtyMap {
  const next: PickQtyMap = {};
  for (const line of lines) {
    next[line.sku_id] = {};
    for (const allocation of line.allocations) {
      next[line.sku_id][allocation.location_id] = allocation.qty;
    }
  }
  return next;
}

export function onHandFromLines(lines: PickLine[]): Record<string, Record<string, number>> {
  const next: Record<string, Record<string, number>> = {};
  for (const line of lines) {
    next[line.sku_id] = {};
    for (const allocation of line.allocations) {
      next[line.sku_id][allocation.location_id] = allocation.on_hand;
    }
  }
  return next;
}

export function allocationsPayload(lines: PickLine[], qty: PickQtyMap): UpdatePickPayload {
  return {
    lines: lines.map((line) => ({
      sku_id: line.sku_id,
      allocations: Object.entries(qty[line.sku_id] ?? {})
        .map(([location_id, amount]) => ({ location_id, qty: amount }))
        .filter((entry) => entry.qty > 0),
    })),
  };
}
