import { queryOptions, useQueries } from "@tanstack/react-query";

import {
  getSettings,
  listCustomerOptions,
  listInventoryLevels,
  listLocations,
  listPicks,
  listPriceListOptions,
  listSalesStaffOptions,
  listSupplierOptions,
  listSkuOptions,
  listSkuLabels,
  type CustomerOption,
  type PriceListOption,
  type SkuOption,
} from "@/lib/api";

/**
 * Query keys for reference data shared across pages. Each key is a prefix: a page that
 * filters (for example archived customers) appends to it, so invalidating the base key
 * after a write refreshes every variant.
 */
export const queryKeys = {
  skus: ["skus"],
  customers: ["customers"],
  suppliers: ["suppliers"],
  priceLists: ["price-lists"],
  settings: ["settings"],
  locations: ["locations"],
  salesStaffOptions: ["sales-staff", "options"],
  inventory: ["inventory"],
  tillReservations: ["till-reservations"],
  picks: ["picks"],
} as const;

// Reference data changes rarely; pages share one copy for this long.
const REFERENCE_STALE_MS = 30_000;

/** Pass to `useQuery`, `useQueries` or `queryClient.fetchQuery`. */
export const referenceQueries = {
  skuLabels: (options?: { q?: string; limit?: number }) => queryOptions({
    queryKey: [...queryKeys.skus, "labels", options ?? {}],
    queryFn: () => listSkuLabels(options),
    staleTime: REFERENCE_STALE_MS,
  }),
  skus: queryOptions({ queryKey: [...queryKeys.skus, "options"], queryFn: () => listSkuOptions(), staleTime: REFERENCE_STALE_MS }),
  /** Archived SKUs too: older documents (purchase orders, transfers) still name them. */
  allSkus: queryOptions({
    queryKey: [...queryKeys.skus, "options", { lifecycle: "all" }],
    queryFn: () => listSkuOptions("all"),
    staleTime: REFERENCE_STALE_MS,
  }),
  suppliers: queryOptions({ queryKey: [...queryKeys.suppliers, "options"], queryFn: () => listSupplierOptions(), staleTime: REFERENCE_STALE_MS }),
  customers: queryOptions({ queryKey: [...queryKeys.customers, "options"], queryFn: () => listCustomerOptions(), staleTime: REFERENCE_STALE_MS }),
  priceLists: queryOptions({ queryKey: [...queryKeys.priceLists, "options"], queryFn: listPriceListOptions, staleTime: REFERENCE_STALE_MS }),
  settings: queryOptions({ queryKey: queryKeys.settings, queryFn: getSettings, staleTime: REFERENCE_STALE_MS }),
  locations: queryOptions({ queryKey: queryKeys.locations, queryFn: listLocations, staleTime: REFERENCE_STALE_MS }),
  salesStaffOptions: queryOptions({ queryKey: queryKeys.salesStaffOptions, queryFn: listSalesStaffOptions, staleTime: REFERENCE_STALE_MS }),
};

/** Stock and till picks: every sale changes them, so they are never fresh for long. */
export const stockQueries = {
  inventory: queryOptions({ queryKey: [...queryKeys.inventory, "levels"], queryFn: () => listInventoryLevels() }),
  tillPicks: queryOptions({ queryKey: [...queryKeys.picks, "till", "open"], queryFn: () => listPicks("till", { openOnly: true }) }),
};

type Result<T> = { data?: T; error: Error | null };

// Module-level so TanStack keeps the combined object stable between renders.
export function combineSaleReference([skus, customers, priceLists]: [
  Result<SkuOption[]>, Result<CustomerOption[]>, Result<PriceListOption[]>,
]) {
  return {
    error: skus.error ?? customers.error ?? priceLists.error,
    data: skus.data && customers.data && priceLists.data
      ? { skus: skus.data, customers: customers.data, priceLists: priceLists.data }
      : undefined,
  };
}

/**
 * What a sale's finder offers: catalogue, customers, and the price lists that decide
 * which SKUs the server can price (`mayBePriced`). The invoice and quote editors load
 * this one copy. `data` is undefined until all three arrive; `error` is the first failure.
 */
export function useSaleReference(enabled: boolean) {
  return useQueries({
    queries: [{ ...referenceQueries.skus, enabled }, { ...referenceQueries.customers, enabled }, { ...referenceQueries.priceLists, enabled }],
    combine: combineSaleReference,
  });
}
