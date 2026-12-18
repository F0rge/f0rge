import { conflictCode, type ApiError } from "@/lib/api";
import { picksCreateHref } from "@/lib/picks";

export type TillKitPickReason = "missing_parts" | "split_pick";

export type TillKitBlock = {
  sku_id: string;
  sku_code: string;
  sku_name: string;
  qty: number;
  location_id: string;
  location_name: string;
  reason: TillKitPickReason;
  message: string;
};

export type TillCartSnapshot = {
  locationId: string;
  customerId: string;
  pickId: string;
  linkedPickIds: Record<string, string>;
  note?: string;
  notePrinted?: string;
  noteInternal?: string;
  salesStaffId?: string;
  /** The open quote this sale converts. */
  quoteId?: string;
  lines: { skuId: string; qty: number; discountPercent: number }[];
};

export type TillKitSaleState<TCart> = {
  cart: TCart[];
  pickId: string;
  linkedPickIds: Record<string, string>;
  blocks: TillKitBlock[];
};

const KIT_FIELDS = {
  sku_id: "string", sku_code: "string", sku_name: "string", qty: "number",
  location_id: "string", location_name: "string", message: "string",
};

/**
 * The kits a sale's `kit_requires_pick` 409 names; null for any other failure. Null also when it
 * names none the till can show, so the sale's error message appears instead of nothing.
 */
export function parseKitRequiresPick(error: unknown): { message: string; kits: TillKitBlock[] } | null {
  if (conflictCode(error) !== "kit_requires_pick") return null;
  const { message, kits } = (error as ApiError).detail as { message: string; kits: unknown };
  const shown = (Array.isArray(kits) ? kits : []).filter((kit) =>
    ["missing_parts", "split_pick"].includes(kit?.reason) &&
    Object.entries(KIT_FIELDS).every(([field, type]) => typeof kit[field] === type));
  return shown.length ? { message, kits: shown } : null;
}

/** Open-picks link for this block, not whichever kit happens to be first in the cart. */
export function openPicksHrefForKit(kit: Pick<TillKitBlock, "sku_id" | "qty">): string {
  return picksCreateHref(kit.sku_id, kit.qty);
}

export function salePickIds(linkedPickIds: Record<string, string>, pickId: string): string[] {
  const ids: string[] = [];
  for (const id of Object.values(linkedPickIds)) {
    if (id && !ids.includes(id)) {
      ids.push(id);
    }
  }
  if (pickId && !ids.includes(pickId)) {
    ids.push(pickId);
  }
  return ids;
}

export function nextTillStateAfterKitConfirm<TCart>(
  state: TillKitSaleState<TCart>,
  confirmed: { id: string; skuId: string },
): TillKitSaleState<TCart> {
  return {
    cart: state.cart,
    pickId: confirmed.id,
    linkedPickIds: { ...state.linkedPickIds, [confirmed.skuId]: confirmed.id },
    blocks: state.blocks.filter((block) => block.sku_id !== confirmed.skuId),
  };
}
