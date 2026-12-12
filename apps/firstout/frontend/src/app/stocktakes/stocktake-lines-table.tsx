"use client";

import { NumberInput } from "@carbon/react";

import { createWorkspaceTable, type WorkspaceField, type WorkspaceOption } from "@/components/record-workspace";
import { SkuLink } from "@/components/sku-link";
import type { StocktakeLine } from "@/lib/api";
import { formatQuantity, QUANTITY_STEP, quantityError } from "@/lib/quantity";

export type DraftQty = number | "";

export interface StocktakeLinesContext {
  drafts: Record<string, DraftQty>;
  /** Every line's SKU, for the SKU panel's previous/next. */
  skuIds: readonly string[];
  categories: readonly WorkspaceOption[];
  canMutate: boolean;
  busy: boolean;
  onDraftChange: (lineId: string, value: DraftQty) => void;
  onCountedBlur: (lineId: string) => void;
}

const COUNT_STATES: readonly WorkspaceOption[] = [
  { value: "uncounted", label: "Uncounted" },
  { value: "matched", label: "Counted, no variance" },
  { value: "variance", label: "With variances" },
];

/**
 * Filters and sorts read the saved count (`counted_qty`), not the draft being typed, so a row
 * does not jump or vanish mid-entry; it moves once the count is saved on blur.
 */
export function stocktakeLineValue(line: StocktakeLine, field: string): unknown {
  if (field === "count_state")
    return line.counted_qty === null ? "uncounted" : line.counted_qty === line.expected_qty ? "matched" : "variance";
  if (field === "category") return line.category?.trim() || null;
  return line[field as keyof StocktakeLine];
}

function varianceOf(expected: number, counted: DraftQty): number | null {
  return counted === "" ? null : counted - expected;
}

function formatVariance(variance: number | null): string {
  if (variance === null) {
    return "—";
  }
  if (variance > 0) {
    return `+${formatQuantity(variance)}`;
  }
  return formatQuantity(variance);
}

function varianceColor(variance: number | null): string | undefined {
  if (variance === null) {
    return undefined;
  }
  if (variance === 0) {
    return "var(--cds-support-success, #24a148)";
  }
  if (variance < 0) {
    return "var(--cds-support-error, #da1e28)";
  }
  return "var(--cds-link-primary, #0f62fe)";
}

export const StocktakeLinesTable = createWorkspaceTable<StocktakeLine, StocktakeLinesContext>({
  id: "stocktake-lines",
  title: "Inventory list",
  plural: "lines",
  singular: "line",
  source: { kind: "rows" },
  urlPrefix: "count",
  defaultSort: "our_ref",
  // The old count list showed every line; 100 keeps most counts on one page.
  defaultPageSize: 100,
  getRowId: (line) => line.id,
  getRowLabel: (line) => line.our_ref,
  searchPlaceholder: "Search by reference, name or barcode",
  empty: { title: "No SKUs", description: "This location has no catalogue lines to count." },
  getValue: stocktakeLineValue,
  fields: ({ categories }): WorkspaceField[] => [
    { key: "our_ref", label: "Our ref", type: "text" },
    { key: "name", label: "Name", type: "text" },
    { key: "category", label: "Category", type: "enum", quick: true, allLabel: "All categories", nullable: true, options: categories },
    { key: "our_barcode", label: "Our barcode", type: "text" },
    { key: "count_state", label: "Show", type: "enum", quick: true, allLabel: "All items", options: COUNT_STATES },
    { key: "expected_qty", label: "Expected", type: "number" },
    { key: "counted_qty", label: "Counted", type: "number", nullable: true },
    { key: "variance", label: "Variance", type: "number", nullable: true },
  ],
  columns: [
    {
      key: "our_ref", label: "Our ref", sortable: true,
      render: (line, { skuIds }) => <SkuLink id={line.sku_id} context={{ ids: skuIds, label: "Count" }}>{line.our_ref}</SkuLink>,
    },
    { key: "name", label: "Name", sortable: true, render: (line) => line.name },
    { key: "category", label: "Category", sortable: true, render: (line) => line.category?.trim() || "—" },
    { key: "our_barcode", label: "Our barcode", sortable: true, render: (line) => line.our_barcode },
    { key: "expected_qty", label: "Expected", numeric: true, sortable: true, render: (line) => formatQuantity(line.expected_qty) },
    {
      key: "counted_qty", label: "Counted", sortable: true,
      render: (line, { drafts, canMutate, busy, onDraftChange, onCountedBlur }) => {
        const draft = drafts[line.id] ?? "";
        return (
          <div style={{ maxWidth: "8rem" }}>
            <NumberInput
              id={`stocktake-counted-${line.id}`}
              label={`Counted ${line.our_ref}`}
              hideLabel
              allowEmpty
              min={0}
              step={QUANTITY_STEP}
              size="sm"
              value={draft}
              invalid={draft !== "" && Boolean(quantityError(draft, "nonnegative"))}
              invalidText={quantityError(draft, "nonnegative") ?? undefined}
              disabled={!canMutate || busy}
              onChange={(_event, { value }) => {
                onDraftChange(line.id, value === "" ? "" : Number(value));
              }}
              onBlur={() => onCountedBlur(line.id)}
            />
          </div>
        );
      },
    },
    {
      key: "variance", label: "Variance", numeric: true, sortable: true,
      render: (line, { drafts }) => {
        const variance = varianceOf(line.expected_qty, drafts[line.id] ?? "");
        return <span style={{ color: varianceColor(variance), fontWeight: 600 }}>{formatVariance(variance)}</span>;
      },
    },
  ],
});
