"use client";

import { createWorkspaceTable, type WorkspaceField, type WorkspaceOption } from "@/components/record-workspace";
import {
  formatZarAmount,
  type AgedLine,
  type AgedStockLine,
  type AgedStockReport,
  type JournalDocumentType,
  type JournalReport,
  type JournalReportEntry,
  type JournalReportLine,
  type JournalStatus,
  type SalesBySkuLine,
  type StockValuationLine,
} from "@/lib/api";
import { booksHref } from "@/lib/books-period";
import { formatDate } from "@/lib/dates";
import { formatInvoiceBalance } from "@/lib/payment-status";
import { rowOptions } from "@/lib/record-workspace";

const labelled = (labels: Record<string, string>): WorkspaceOption[] =>
  Object.entries(labels).map(([value, label]) => ({ value, label }));

/** The bucket labels of backend/src/domain/reports.rs. */
const AGED_BUCKET_LABELS: Record<string, string> = {
  current: "Current",
  "1-30": "1–30 days",
  "31-60": "31–60 days",
  "61-90": "61–90 days",
  "90+": "90+ days",
};

/** Aged receivables or payables: one row per open document, oldest first. */
function agedTable(id: string, title: string, plural: string, singular: string, formatBalance: (amount: string) => string) {
  return createWorkspaceTable<AgedLine & { accountHref?: string }, readonly AgedLine[] | undefined>({
    id,
    title,
    plural,
    singular,
    source: { kind: "rows" },
    defaultSort: "-days_outstanding",
    // Document numbers are unique per team (uq_tax_invoices_invoice_number, uq_bills_bill_number).
    getRowId: (row) => row.document_number,
    getRowLabel: (row) => row.document_number,
    searchPlaceholder: "Search by document or contact",
    empty: { title: `No outstanding ${plural}`, description: "Nothing is outstanding on this date." },
    fields: (rows): WorkspaceField[] => [
      { key: "document_number", label: "Document", type: "text" },
      { key: "contact_name", label: "Contact", type: "enum", options: rowOptions(rows, (row) => row.contact_name) },
      { key: "issue_date", label: "Issue date", type: "date" },
      { key: "days_outstanding", label: "Days", type: "number" },
      { key: "bucket", label: "Bucket", type: "enum", quick: true, allLabel: "All buckets", options: labelled(AGED_BUCKET_LABELS) },
      { key: "balance_zar", label: "Balance", type: "number" },
    ],
    columns: [
      { key: "document_number", label: "Document", sortable: true, render: (row) => <a href={(id==="aged-ar"?"/invoices/":"/bills/")+row.document_id}>{row.document_number}</a> },
      { key: "contact_name", label: "Contact", sortable: true, render: (row) => row.contact_name },
      { key: "issue_date", label: "Issue date", sortable: true, render: (row) => formatDate(row.issue_date) },
      { key: "days_outstanding", label: "Days", numeric: true, sortable: true, render: (row) => row.days_outstanding },
      // Not sortable: slugs sort as text (90+ before current); Days sorts in bucket order.
      { key: "bucket", label: "Bucket", render: (row) => AGED_BUCKET_LABELS[row.bucket] ?? row.bucket },
      { key: "balance_zar", label: "Balance", numeric: true, sortable: true, render: (row) => row.accountHref ? <a href={row.accountHref}>{formatBalance(row.balance_zar)}</a> : formatBalance(row.balance_zar) },
    ],
  });
}
// Receivables can be negative (a customer in credit after a credit note); show those as credit.
export const AgedReceivablesTable = agedTable("aged-ar", "Aged accounts receivable", "invoices", "invoice", formatInvoiceBalance);
export const AgedPayablesTable = agedTable("aged-ap", "Aged accounts payable", "bills", "bill", formatZarAmount);

export const StockValuationTable = createWorkspaceTable<StockValuationLine, readonly StockValuationLine[] | undefined>({
  id: "stock-valuation",
  title: "Stock valuation",
  plural: "stock lines",
  singular: "stock line",
  source: { kind: "rows" },
  defaultSort: "location_name",
  // ponytail: our_ref leads the id so rows in one location keep the report's location-then-ref order.
  getRowId: (row) => `${row.our_ref}|${row.location_id}|${row.sku_id}`,
  getRowLabel: (row) => `${row.our_ref} at ${row.location_name}`,
  searchPlaceholder: "Search by reference, name or location",
  empty: { title: "No stock on hand", description: "No location holds stock." },
  fields: (rows): WorkspaceField[] => [
    {
      key: "location_name", label: "Location", type: "enum", quick: true, allLabel: "All locations",
      options: rowOptions(rows, (row) => row.location_name),
    },
    { key: "our_ref", label: "Our ref", type: "text" },
    { key: "name", label: "Name", type: "text" },
    { key: "on_hand", label: "On hand", type: "number" },
    { key: "unit_cost_zar", label: "Unit cost", type: "number", nullable: true },
    { key: "value_zar", label: "Value", type: "number" },
  ],
  columns: [
    { key: "location_name", label: "Location", sortable: true, render: (row) => row.location_name },
    { key: "our_ref", label: "Our ref", sortable: true, render: (row) => row.our_ref },
    { key: "name", label: "Name", sortable: true, render: (row) => row.name },
    { key: "on_hand", label: "On hand", numeric: true, sortable: true, render: (row) => row.on_hand },
    { key: "unit_cost_zar", label: "Unit cost", numeric: true, sortable: true, render: (row) => formatZarAmount(row.unit_cost_zar) },
    { key: "value_zar", label: "Value", numeric: true, sortable: true, render: (row) => formatZarAmount(row.value_zar) },
  ],
});

/** Context: the report, for its bucket labels and the detail rows' locations. */
export const AgedStockTable = createWorkspaceTable<AgedStockLine, AgedStockReport | undefined>({
  id: "aged-stock",
  title: "Aged stock detail",
  plural: "stock lines",
  singular: "stock line",
  source: { kind: "rows" },
  defaultSort: "-days",
  getRowId: (row) => `${row.our_ref}|${row.location_id}|${row.sku_id}`,
  getRowLabel: (row) => `${row.our_ref} at ${row.location_name}`,
  searchPlaceholder: "Search by reference, name or location",
  empty: { title: "No stock on hand", description: "No location holds stock." },
  fields: (report): WorkspaceField[] => [
    { key: "our_ref", label: "Our ref", type: "text" },
    { key: "name", label: "Name", type: "text" },
    {
      key: "location_name", label: "Location", type: "enum", quick: true, allLabel: "All locations",
      options: rowOptions(report?.buckets.flatMap((bucket) => bucket.lines), (row) => row.location_name),
    },
    { key: "on_hand", label: "On hand", type: "number" },
    { key: "days", label: "Days", type: "number" },
    {
      key: "bucket", label: "Bucket", type: "enum", quick: true, allLabel: "All buckets",
      options: (report?.buckets ?? []).map((bucket) => ({ value: bucket.bucket, label: bucket.label })),
    },
    { key: "value_zar", label: "Value", type: "number" },
  ],
  columns: [
    { key: "our_ref", label: "Our ref", sortable: true, render: (row) => row.our_ref },
    { key: "location_name", label: "Location", sortable: true, render: (row) => row.location_name },
    { key: "on_hand", label: "On hand", numeric: true, sortable: true, render: (row) => row.on_hand },
    { key: "days", label: "Days", numeric: true, sortable: true, render: (row) => row.days },
    {
      // Not sortable: slugs sort as text (0-90, 180+, 91-180); Days sorts in bucket order.
      key: "bucket", label: "Bucket",
      render: (row, report) => report?.buckets.find((bucket) => bucket.bucket === row.bucket)?.label ?? row.bucket,
    },
    { key: "value_zar", label: "Value", numeric: true, sortable: true, render: (row) => formatZarAmount(row.value_zar) },
  ],
});

export const SalesBySkuTable = createWorkspaceTable<SalesBySkuLine>({
  id: "sales-by-sku",
  title: "Sales by SKU",
  plural: "SKUs",
  singular: "SKU",
  source: { kind: "rows" },
  defaultSort: "our_ref",
  getRowId: (row) => row.sku_id,
  getRowLabel: (row) => row.our_ref,
  searchPlaceholder: "Search by reference or name",
  empty: { title: "No SKU sales", description: "No invoice lines with SKUs in this date range." },
  fields: [
    { key: "our_ref", label: "Our ref", type: "text" },
    { key: "name", label: "Name", type: "text" },
    { key: "qty", label: "Qty", type: "number" },
    { key: "ex_vat_zar", label: "Ex VAT", type: "number" },
    { key: "inc_vat_zar", label: "Inc VAT", type: "number" },
  ],
  columns: [
    { key: "our_ref", label: "Our ref", sortable: true, render: (row) => row.our_ref },
    { key: "name", label: "Name", sortable: true, render: (row) => row.name },
    { key: "qty", label: "Qty", numeric: true, sortable: true, render: (row) => row.qty },
    { key: "ex_vat_zar", label: "Ex VAT", numeric: true, sortable: true, render: (row) => formatZarAmount(row.ex_vat_zar) },
    { key: "inc_vat_zar", label: "Inc VAT", numeric: true, sortable: true, render: (row) => formatZarAmount(row.inc_vat_zar) },
  ],
});

const JOURNAL_TYPE_LABELS: Record<JournalDocumentType, string> = {
  invoice: "Invoice",
  credit_note: "Credit note",
  bill: "Bill",
  payment: "Payment",
  stock_adjustment: "Stock adjustment",
  manual: "Manual",
};
const JOURNAL_STATUS_LABELS: Record<JournalStatus, string> = { draft: "Draft", posted: "Posted", voided: "Voided" };

/** One journal line with its entry; `key` is its place in the report. */
export interface JournalReportRow extends Omit<JournalReportEntry, "lines">, JournalReportLine {
  key: string;
  accountHref?: string;
}
/** The report's entries as one row per line. Lines have no id, and one account can repeat in an entry. */
export function journalReportRows(report: JournalReport, search?: string): JournalReportRow[] {
  return report.entries.flatMap(({ lines, ...entry }, entryIndex) =>
    lines.map((line, lineIndex) => ({
      ...entry,
      ...line,
      ...(search!==undefined?{accountHref:booksHref("/ledger?account="+encodeURIComponent(line.account_code),new URLSearchParams(search))}:{}),
      // Zero-padded so rows on one date keep the report's order (ties sort by id as text).
      key: `${String(entryIndex).padStart(6, "0")}.${String(lineIndex).padStart(4, "0")}`,
    })),
  );
}

export const JournalsReportTable = createWorkspaceTable<JournalReportRow, readonly JournalReportRow[] | undefined>({
  id: "journals",
  title: "Journals",
  plural: "journal lines",
  singular: "journal line",
  source: { kind: "rows" },
  defaultSort: "entry_date",
  getRowId: (row) => row.key,
  getRowLabel: (row) => `${row.journal_number ?? "Journal"} ${row.account_code}`,
  searchPlaceholder: "Search by number, memo or account",
  empty: { title: "No journals", description: "No posted journals in this date range." },
  fields: (rows): WorkspaceField[] => [
    { key: "entry_date", label: "Date", type: "date" },
    { key: "journal_number", label: "Number", type: "text", nullable: true },
    {
      key: "document_type", label: "Type", type: "enum", quick: true, allLabel: "All types",
      options: labelled(JOURNAL_TYPE_LABELS),
    },
    {
      key: "source", label: "Source", type: "enum", quick: true, allLabel: "All sources", nullable: true,
      options: rowOptions(rows, (row) => row.source),
    },
    { key: "memo", label: "Memo", type: "text", nullable: true },
    {
      // The report leaves drafts out.
      key: "status", label: "Status", type: "enum", quick: true, allLabel: "All statuses",
      options: labelled({ posted: JOURNAL_STATUS_LABELS.posted, voided: JOURNAL_STATUS_LABELS.voided }),
    },
    { key: "account_code", label: "Account", type: "text" },
    { key: "account_name", label: "Account name", type: "text" },
    { key: "debit_zar", label: "Debit", type: "number" },
    { key: "credit_zar", label: "Credit", type: "number" },
  ],
  columns: [
    { key: "entry_date", label: "Date", sortable: true, render: (row) => formatDate(row.entry_date) },
    { key: "journal_number", label: "Number", sortable: true, render: (row) => row.journal_number ?? "" },
    { key: "document_type", label: "Type", sortable: true, render: (row) => JOURNAL_TYPE_LABELS[row.document_type] },
    { key: "source", label: "Source", sortable: true, render: (row) => row.source ?? "" },
    { key: "memo", label: "Memo", render: (row) => row.memo ?? "" },
    { key: "status", label: "Status", sortable: true, render: (row) => JOURNAL_STATUS_LABELS[row.status] },
    { key: "account_code", label: "Account", sortable: true, render: (row) => row.accountHref?<a href={row.accountHref}>{row.account_code}</a>:row.account_code },
    { key: "account_name", label: "Name", sortable: true, render: (row) => row.account_name },
    { key: "debit_zar", label: "Debit", numeric: true, sortable: true, render: (row) => row.accountHref?<a href={row.accountHref}>{formatZarAmount(row.debit_zar)}</a>:formatZarAmount(row.debit_zar) },
    { key: "credit_zar", label: "Credit", numeric: true, sortable: true, render: (row) => row.accountHref?<a href={row.accountHref}>{formatZarAmount(row.credit_zar)}</a>:formatZarAmount(row.credit_zar) },
  ],
});
