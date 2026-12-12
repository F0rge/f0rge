"use client";

import {
  Button,
  DataTable,
  Stack,
  Table,
  TableBody,
  TableCell,
  TableContainer,
  TableHead,
  TableHeader,
  TableRow,
  Tag,
} from "@carbon/react";

import { rowOptions } from "@/lib/record-workspace";
import { createWorkspaceTable, type WorkspaceField } from "@/components/record-workspace";
import {
  downloadSkuCriticalityCsv,
  formatZarAmount,
  type AbcClass,
  type SkuCriticalityLine,
  type SkuCriticalityReport,
} from "@/lib/api";
import { abcTagType, buildCriticalitySummary, formatSharePct } from "@/lib/criticality";

const ABC_CLASSES: readonly AbcClass[] = ["A", "B", "C"];

const CATEGORY_HEADERS = [
  { key: "category", header: "Category" },
  { key: "qty", header: "Qty" },
  { key: "value_zar", header: "Value" },
  { key: "share_pct", header: "Share %" },
  { key: "cumulative_pct", header: "Cumulative %" },
  { key: "abc_class", header: "ABC" },
] as const;

type CriticalityReportProps = {
  /** Undefined while the report loads or after it failed. */
  report: SkuCriticalityReport | undefined;
  fromDate: string;
  toDate: string;
  loading: boolean;
  error: Error | null;
  onRetry: () => void;
  onCsvError: (message: string) => void;
};

function AbcTag({ abcClass }: { abcClass: AbcClass }) {
  return (
    <Tag type={abcTagType(abcClass)} size="sm">
      {abcClass}
    </Tag>
  );
}

function Band50Marker({ hits }: { hits: boolean }) {
  if (!hits) {
    return "—";
  }
  return (
    <Tag type="purple" size="sm">
      50%
    </Tag>
  );
}

const SkuCriticalityTable = createWorkspaceTable<SkuCriticalityLine, readonly SkuCriticalityLine[] | undefined>({
  id: "criticality",
  title: "SKU criticality",
  plural: "SKUs",
  singular: "SKU",
  source: { kind: "rows" },
  defaultSort: "-value_zar",
  getRowId: (row) => row.sku_id,
  getRowLabel: (row) => row.our_ref,
  searchPlaceholder: "Search by reference, name or category",
  empty: { title: "No SKU sales", description: "No invoice lines with SKUs in this date range." },
  fields: (rows): WorkspaceField[] => [
    { key: "our_ref", label: "Our ref", type: "text" },
    { key: "name", label: "Name", type: "text" },
    {
      key: "category", label: "Category", type: "enum", quick: true, allLabel: "All categories", nullable: true,
      options: rowOptions(rows, (row) => row.category),
    },
    { key: "qty", label: "Qty", type: "number" },
    { key: "value_zar", label: "Value", type: "number" },
    { key: "share_pct", label: "Share %", type: "number" },
    { key: "cumulative_pct", label: "Cumulative %", type: "number" },
    {
      key: "abc_class", label: "ABC", type: "enum", quick: true, allLabel: "All classes",
      options: ABC_CLASSES.map((value) => ({ value, label: value })),
    },
    { key: "hits_50pct_band", label: "50% band", type: "boolean", quick: true, allLabel: "All SKUs" },
  ],
  columns: [
    { key: "our_ref", label: "Our ref", sortable: true, render: (row) => row.our_ref },
    { key: "name", label: "Name", sortable: true, render: (row) => row.name },
    { key: "category", label: "Category", sortable: true, render: (row) => row.category ?? "—" },
    { key: "qty", label: "Qty", numeric: true, sortable: true, render: (row) => row.qty },
    { key: "value_zar", label: "Value", numeric: true, sortable: true, render: (row) => formatZarAmount(row.value_zar) },
    { key: "share_pct", label: "Share %", numeric: true, sortable: true, render: (row) => formatSharePct(row.share_pct) },
    { key: "cumulative_pct", label: "Cumulative %", numeric: true, sortable: true, render: (row) => formatSharePct(row.cumulative_pct) },
    { key: "abc_class", label: "ABC", sortable: true, render: (row) => <AbcTag abcClass={row.abc_class} /> },
    { key: "hits_50pct_band", label: "50% band", sortable: true, render: (row) => <Band50Marker hits={row.hits_50pct_band} /> },
  ],
});

export function CriticalityReport({
  report,
  fromDate,
  toDate,
  loading,
  error,
  onRetry,
  onCsvError,
}: CriticalityReportProps) {
  async function handleCsv() {
    try {
      await downloadSkuCriticalityCsv(fromDate, toDate);
    } catch (err) {
      onCsvError(err instanceof Error ? err.message : "Failed to download CSV.");
    }
  }

  const categoryRows = (report?.categories ?? []).map((line) => ({
    id: line.category,
    category: line.category,
    qty: String(line.qty),
    value_zar: formatZarAmount(line.value_zar),
    share_pct: formatSharePct(line.share_pct),
    cumulative_pct: formatSharePct(line.cumulative_pct),
    abc_class: line.abc_class,
  }));

  const categoryByName = new Map((report?.categories ?? []).map((line) => [line.category, line]));

  return (
    <Stack gap={6}>
      {report && (
        <Stack gap={4} orientation="horizontal">
          <p className="cds--type-body-01">
            {report.from_date} to {report.to_date} — {buildCriticalitySummary(report)}
          </p>
          <Button kind="tertiary" onClick={() => void handleCsv()}>
            Download CSV
          </Button>
        </Stack>
      )}
      <SkuCriticalityTable context={report?.lines} rows={report?.lines} loading={loading} error={error} onRetry={onRetry} />
      {categoryRows.length > 0 ? (
        <Stack gap={4}>
          <p className="cds--type-productive-heading-02">By category</p>
          <DataTable rows={categoryRows} headers={[...CATEGORY_HEADERS]}>
            {({ rows, headers, getTableProps, getHeaderProps, getRowProps }) => (
              <TableContainer title="Category criticality">
                <Table {...getTableProps()}>
                  <TableHead>
                    <TableRow>
                      {headers.map((header) => (
                        <TableHeader {...getHeaderProps({ header })} key={header.key}>
                          {header.header}
                        </TableHeader>
                      ))}
                    </TableRow>
                  </TableHead>
                  <TableBody>
                    {rows.map((row) => {
                      const source = categoryByName.get(row.id);
                      return (
                        <TableRow {...getRowProps({ row })} key={row.id}>
                          {row.cells.map((cell) => (
                            <TableCell key={cell.id}>
                              {cell.info.header === "abc_class" && source ? (
                                <AbcTag abcClass={source.abc_class} />
                              ) : (
                                cell.value
                              )}
                            </TableCell>
                          ))}
                        </TableRow>
                      );
                    })}
                  </TableBody>
                </Table>
              </TableContainer>
            )}
          </DataTable>
        </Stack>
      ) : null}
    </Stack>
  );
}
