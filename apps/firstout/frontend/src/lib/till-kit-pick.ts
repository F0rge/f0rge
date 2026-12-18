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

/** The kits a sale's `kit_requires_pick` 409 names (the API's KitRequiresPickError); null for any other failure. */
export function parseKitRequiresPick(error: unknown): { message: string; kits: TillKitBlock[] } | null {
  return conflictCode(error) === "kit_requires_pick"
    ? ((error as ApiError).detail as { message: string; kits: TillKitBlock[] })
    : null;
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
