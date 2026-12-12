"use client";

import { Button, Stack, Tag } from "@carbon/react";

import { createWorkspaceTable, type WorkspaceField } from "@/components/record-workspace";
import {
  downloadSkuLeadTimesCsv,
  downloadSupplierLeadTimesCsv,
  type SkuLeadTimeRow,
  type SupplierLeadTimeRow,
} from "@/lib/api";
import { formatLeadDays, isWeakLeadTimeSample } from "@/lib/lead-times";

type LeadTimesReportProps = {
  /** Undefined while the report loads or after it failed. */
  suppliers: SupplierLeadTimeRow[] | undefined;
  skus: SkuLeadTimeRow[] | undefined;
  loading: boolean;
  error: Error | null;
  onRetry: () => void;
  onCsvError: (message: string) => void;
};

function Last3Cell({ days, n }: { days: number; n: number }) {
  return (
    <span style={{ display: "inline-flex", alignItems: "center", gap: "0.5rem" }}>
      {formatLeadDays(days)}
      {isWeakLeadTimeSample(n) ? (
        <Tag type="magenta" size="sm">
          Weak
        </Tag>
      ) : null}
    </span>
  );
}

/** The day columns both tables share, after their own identity columns. */
const DAY_FIELDS: WorkspaceField[] = [
  { key: "n", label: "n", type: "number" },
  { key: "median_days", label: "Median PO→receive", type: "number" },
  { key: "median_last_3_days", label: "Last 3", type: "number" },
  { key: "weak", label: "Weak sample (n < 3)", type: "boolean", quick: true, allLabel: "Any sample size" },
  { key: "median_water_days", label: "Water median", type: "number", nullable: true },
  { key: "p90_days", label: "P90", type: "number", nullable: true },
];
/** `weak` is derived from n, as the Weak tag is. */
function leadTimeValue<T extends SupplierLeadTimeRow | SkuLeadTimeRow>(row: T, field: string): unknown {
  return field === "weak" ? isWeakLeadTimeSample(row.n) : row[field as keyof T];
}

export const SupplierLeadTimesTable = createWorkspaceTable<SupplierLeadTimeRow>({
  id: "supplier-lead-times",
  title: "Supplier lead times",
  plural: "suppliers",
  singular: "supplier",
  source: { kind: "rows" },
  defaultSort: "supplier_name",
  getRowId: (row) => row.supplier_id,
  getRowLabel: (row) => row.supplier_name,
  searchPlaceholder: "Search by supplier",
  empty: { title: "No supplier lead times", description: "No completed purchase orders yet." },
  fields: [{ key: "supplier_name", label: "Supplier", type: "text" }, ...DAY_FIELDS],
  getValue: leadTimeValue,
  columns: [
    { key: "supplier_name", label: "Supplier", sortable: true, render: (row) => row.supplier_name },
    { key: "n", label: "n", numeric: true, sortable: true, render: (row) => row.n },
    { key: "median_days", label: "Median PO→receive", numeric: true, sortable: true, render: (row) => formatLeadDays(row.median_days) },
    { key: "median_last_3_days", label: "Last 3", numeric: true, sortable: true, render: (row) => <Last3Cell days={row.median_last_3_days} n={row.n} /> },
    { key: "median_water_days", label: "Water median", numeric: true, sortable: true, render: (row) => formatLeadDays(row.median_water_days) },
    { key: "p90_days", label: "P90", numeric: true, sortable: true, render: (row) => formatLeadDays(row.p90_days) },
  ],
});

export const SkuLeadTimesTable = createWorkspaceTable<SkuLeadTimeRow>({
  id: "sku-lead-times",
  title: "SKU lead times",
  plural: "SKUs",
  singular: "SKU",
  source: { kind: "rows" },
  defaultSort: "our_ref",
  getRowId: (row) => row.sku_id,
  getRowLabel: (row) => row.our_ref,
  searchPlaceholder: "Search by reference or name",
  empty: { title: "No SKU lead times", description: "No completed purchase orders yet." },
  fields: [
    { key: "our_ref", label: "Our ref", type: "text" },
    { key: "name", label: "Name", type: "text" },
    { key: "manual_lead_time_days", label: "Manual lead time", type: "number", nullable: true },
    ...DAY_FIELDS.map((field) => (field.key === "median_days" ? { ...field, label: "Observed median" } : field)),
  ],
  getValue: leadTimeValue,
  columns: [
    { key: "our_ref", label: "Our ref", sortable: true, render: (row) => row.our_ref },
    { key: "name", label: "Name", sortable: true, render: (row) => row.name },
    { key: "n", label: "n", numeric: true, sortable: true, render: (row) => row.n },
    {
      key: "manual_lead_time_days", label: "Manual lead time", numeric: true, sortable: true,
      render: (row) => formatLeadDays(row.manual_lead_time_days),
    },
    { key: "median_days", label: "Observed median", numeric: true, sortable: true, render: (row) => formatLeadDays(row.median_days) },
    { key: "median_last_3_days", label: "Last 3", numeric: true, sortable: true, render: (row) => <Last3Cell days={row.median_last_3_days} n={row.n} /> },
    { key: "median_water_days", label: "Water median", numeric: true, sortable: true, render: (row) => formatLeadDays(row.median_water_days) },
    { key: "p90_days", label: "P90", numeric: true, sortable: true, render: (row) => formatLeadDays(row.p90_days) },
  ],
});

export function LeadTimesReport({ suppliers, skus, loading, error, onRetry, onCsvError }: LeadTimesReportProps) {
  async function handleCsv(download: () => Promise<void>) {
    try {
      await download();
    } catch (err) {
      onCsvError(err instanceof Error ? err.message : "Failed to download CSV.");
    }
  }
  const table = { loading, error, onRetry };

  return (
    <Stack gap={6}>
      <p className="cds--type-body-01">
        Lifetime completed purchase orders. Last-3 is marked Weak when n &lt; 3.
      </p>
      <Stack gap={4}>
        <Stack gap={4} orientation="horizontal">
          <p className="cds--type-productive-heading-02">Suppliers</p>
          <Button
            kind="tertiary"
            onClick={() => void handleCsv(downloadSupplierLeadTimesCsv)}
          >
            Download CSV
          </Button>
        </Stack>
        <SupplierLeadTimesTable rows={suppliers} {...table} />
      </Stack>
      <Stack gap={4}>
        <Stack gap={4} orientation="horizontal">
          <p className="cds--type-productive-heading-02">SKUs</p>
          <Button kind="tertiary" onClick={() => void handleCsv(downloadSkuLeadTimesCsv)}>
            Download CSV
          </Button>
        </Stack>
        <SkuLeadTimesTable rows={skus} {...table} />
      </Stack>
    </Stack>
  );
}
