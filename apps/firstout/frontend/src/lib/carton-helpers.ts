import type { PurchaseOrder, Sku } from "./api";

export function isValidCartonCount(value: number | ""): value is number {
  return typeof value === "number" && Number.isInteger(value) && value >= 1;
}

export function skuCartonCount(sku: Sku | undefined): number {
  const count = sku?.carton_count;
  return typeof count === "number" && count >= 1 ? count : 1;
}

export function formatExpectedCartons(po: Pick<PurchaseOrder, "expected_cartons" | "sellable_qty">): string {
  return `Expected cartons: ${po.expected_cartons} (sellable qty ${po.sellable_qty})`;
}
