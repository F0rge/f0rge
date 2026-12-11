import type { PurchaseOrder, Sku } from "./api";

export function isValidCartonCount(value: number | ""): value is number {
  return typeof value === "number" && Number.isInteger(value) && value >= 1;
}

export function skuCartonCount(sku: Sku | undefined): number {
  const count = sku?.carton_count;
  return typeof count === "number" && count >= 1 ? count : 1;
}

export function expectedCartonsForPo(
  po: PurchaseOrder,
): { cartons: number; sellableQty: number } {
  let cartons = 0;
  let sellableQty = 0;
  for (const line of po.lines) {
    if (!line.sku_id) {
      continue;
    }
    sellableQty += line.qty;
    cartons += line.qty * (line.carton_count ?? 1);
  }
  return { cartons, sellableQty };
}

export function formatExpectedCartons(po: PurchaseOrder): string {
  const { cartons, sellableQty } = expectedCartonsForPo(po);
  return `Expected cartons: ${cartons} (sellable qty ${sellableQty})`;
}
