"use client";

import { Stack, Tag } from "@carbon/react";
import { SkuLink } from "@/components/sku-link";
import { useQuery } from "@tanstack/react-query";

import { createWorkspaceTable, type WorkspaceOption } from "@/components/record-workspace";
import type { StockByBinRow } from "@/lib/api";
import { referenceQueries } from "@/lib/queries";
import { formatQuantity } from "@/lib/quantity";

const StockByBinTable = createWorkspaceTable<StockByBinRow, { locations: readonly WorkspaceOption[] }>({
  id: "bins",
  title: "On hand by bin",
  plural: "bin lines",
  singular: "bin line",
  source: { kind: "server", resource: "stock-by-bin" },
  // The endpoint's order: location, bin, then ref.
  defaultSort: "location_name",
  getRowId: (row) => row.id,
  getRowLabel: (row) => `${row.our_ref} in ${row.bin_code}`,
  searchPlaceholder: "Search SKU, product or bin",
  empty: { title: "No stock in bins", description: "Stock appears here once it is put away in a bin." },
  fields: ({ locations }) => [
    { key: "location_id", label: "Location", type: "enum", quick: true, allLabel: "All locations", options: locations },
    { key: "location_name", label: "Location name", type: "text" },
    { key: "bin_code", label: "Bin", type: "text" },
    { key: "our_ref", label: "SKU", type: "text" },
    { key: "sku_name", label: "Product", type: "text" },
    { key: "on_hand", label: "On hand", type: "number" },
    { key: "is_archived", label: "Archived SKU", type: "boolean" },
  ],
  columns: [
    { key: "location_name", label: "Location", sortable: true, render: (row) => row.location_name },
    { key: "bin_code", label: "Bin", sortable: true, render: (row) => row.bin_code },
    { key: "our_ref", label: "SKU", sortable: true, render: (row) => <SkuLink id={row.sku_id}>{row.our_ref}</SkuLink> },
    {
      key: "sku_name", label: "Product", sortable: true,
      render: (row) => <>{row.sku_name}{row.is_archived && <Tag type="gray" size="sm">Archived</Tag>}</>,
    },
    { key: "on_hand", label: "On hand", numeric: true, sortable: true, render: (row) => formatQuantity(row.on_hand) },
  ],
});

export default function StockByBinPage() {
  const locations = useQuery(referenceQueries.locations).data ?? [];

  return (
    <Stack gap={6}>
      <h1 className="cds--type-productive-heading-04">Stock by bin</h1>
      <StockByBinTable context={{ locations: locations.map(({ id, name }) => ({ value: id, label: name })) }} />
    </Stack>
  );
}
