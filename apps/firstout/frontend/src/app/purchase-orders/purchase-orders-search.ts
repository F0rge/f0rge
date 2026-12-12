import { mergeWorkspaceSearch, readWorkspaceQuery } from "@/lib/record-workspace";
import type { WorkspaceFilter } from "@/lib/record-workspace-api";

/** "Needs SKUs": an order with at least one line that has no SKU yet. */
export const NEEDS_SKUS: WorkspaceFilter = { field: "needs_sku_count", operator: "gt", value: 0 };

/**
 * The purchase orders table's URL (`purchase-orders.` keys) on its first page, with `filters`
 * replacing any on the same fields. `reset` drops the search and every other filter first.
 * Other parameters stay; `record` selects an order (undefined keeps `?record=`).
 */
export function purchaseOrdersSearch(
  params: URLSearchParams,
  filters: WorkspaceFilter[],
  { reset = false, record }: { reset?: boolean; record?: string } = {},
): string {
  const query = readWorkspaceQuery(params, "-created_at", "purchase-orders");
  const fields = new Set(filters.map((filter) => filter.field));
  const kept = reset ? [] : query.filters.filter((filter) => !fields.has(filter.field));
  return mergeWorkspaceSearch(
    params,
    { ...query, q: reset ? "" : query.q, match: "all", offset: 0, filters: [...kept, ...filters] },
    "purchase-orders",
    record,
  );
}
