"use client";

import { Stack, Tab, TabList, TabPanel, TabPanels, Tabs, Tag } from "@carbon/react";
import Link from "next/link";
import { usePathname, useRouter, useSearchParams } from "next/navigation";
import { useQuery } from "@tanstack/react-query";
import { Suspense, useMemo } from "react";

import { PageLoading } from "@/components/page-loading";
import { createWorkspaceTable, type WorkspaceField, type WorkspaceOption } from "@/components/record-workspace";
import { SkuLink } from "@/components/sku-link";
import { listSupplierOptions, type PurchaseHistoryRow, type SalesHistoryRow, type SupplierPriceRow } from "@/lib/api";
import { formatDate } from "@/lib/dates";
import { formatCurrencyAmount } from "@/lib/money";
import { queryKeys } from "@/lib/queries";
import { formatArchiveCurrency } from "@/lib/source-history";

interface ArchiveContext {
  suppliers: readonly WorkspaceOption[];
}
const supplierField = ({ suppliers }: ArchiveContext): WorkspaceField => ({
  key: "supplier_id", label: "Supplier", type: "enum", quick: true, allLabel: "All suppliers", options: suppliers,
});

// These per-viewer resources have no default label sort, so each sends its own.
const SalesTable = createWorkspaceTable<SalesHistoryRow>({
  id: "sales",
  title: "Sales history",
  plural: "sales lines",
  singular: "sales line",
  source: { kind: "server", resource: "sales-history" },
  defaultSort: "-issue_date",
  getRowId: (row) => row.id,
  getRowLabel: (row) => `${row.document_number} ${row.description}`,
  searchPlaceholder: "Search document, product, customer, or SKU",
  empty: { title: "No sales history", description: "Imported Cin7 invoices and credit notes appear here." },
  fields: [
    { key: "issue_date", label: "Date", type: "date" },
    { key: "document_number", label: "Document", type: "text" },
    {
      key: "kind", label: "Kind", type: "enum", quick: true, allLabel: "Invoices and credits",
      options: [{ value: "invoice", label: "Invoice" }, { value: "credit_note", label: "Credit note" }],
    },
    { key: "customer_name", label: "Customer", type: "text", nullable: true },
    { key: "our_ref", label: "SKU", type: "text", nullable: true },
    { key: "description", label: "Product", type: "text" },
    { key: "qty", label: "Qty", type: "number" },
    { key: "ex_vat", label: "Ex VAT", type: "number" },
    { key: "vat_amount", label: "Tax", type: "number" },
    { key: "inc_vat", label: "Inc VAT", type: "number" },
  ],
  columns: [
    { key: "issue_date", label: "Date", sortable: true, render: (row) => formatDate(row.issue_date) },
    {
      key: "document_number", label: "Document", sortable: true,
      render: (row) => (
        <>
          {row.document_number}{" "}
          {row.kind === "credit_note" ? <Tag size="sm" type="purple">Credit</Tag> : null}
        </>
      ),
    },
    {
      key: "customer_name", label: "Customer", sortable: true,
      render: (row) =>
        row.customer_id ? <Link href={`/customers/${row.customer_id}`}>{row.customer_name ?? "—"}</Link> : "—",
    },
    { key: "our_ref", label: "SKU", sortable: true, render: (row) => row.our_ref ?? "—" },
    { key: "description", label: "Product", sortable: true, render: (row) => row.description },
    { key: "qty", label: "Qty", numeric: true, sortable: true, render: (row) => Number(row.qty).toString() },
    { key: "ex_vat", label: "Ex VAT", numeric: true, sortable: true, render: (row) => formatArchiveCurrency(row.ex_vat) },
    { key: "vat_amount", label: "Tax", numeric: true, sortable: true, render: (row) => formatArchiveCurrency(row.vat_amount) },
    { key: "inc_vat", label: "Inc VAT", numeric: true, sortable: true, render: (row) => formatArchiveCurrency(row.inc_vat) },
  ],
});

const PurchasesTable = createWorkspaceTable<PurchaseHistoryRow, ArchiveContext>({
  id: "purchases",
  title: "Purchase history",
  plural: "purchase lines",
  singular: "purchase line",
  source: { kind: "server", resource: "purchase-history" },
  defaultSort: "-issue_date",
  getRowId: (row) => row.id,
  getRowLabel: (row) => `${row.bill_number} ${row.description}`,
  searchPlaceholder: "Search bill, product, or supplier",
  empty: { title: "No purchase history", description: "Imported Cin7 supplier invoices appear here." },
  // Without stock.cost.view the money fields are null, so their filters match nothing more than the column shows.
  fields: (context) => [
    { key: "issue_date", label: "Date", type: "date" },
    { key: "bill_number", label: "Bill", type: "text" },
    supplierField(context),
    { key: "supplier_name", label: "Supplier name", type: "text" },
    { key: "description", label: "Product", type: "text" },
    { key: "qty", label: "Qty", type: "number" },
    { key: "currency", label: "Currency", type: "text" },
    { key: "unit_amount", label: "Unit", type: "number", nullable: true },
    { key: "amount_foreign", label: "Line total", type: "number", nullable: true },
    { key: "bill_amount_zar", label: "Bill in ZAR", type: "number", nullable: true },
    { key: "fx_rate_known", label: "ZAR rate known", type: "boolean", quick: true, allLabel: "Any ZAR rate" },
  ],
  columns: [
    { key: "issue_date", label: "Date", sortable: true, render: (row) => formatDate(row.issue_date) },
    { key: "bill_number", label: "Bill", sortable: true, render: (row) => row.bill_number },
    {
      key: "supplier_name", label: "Supplier", sortable: true,
      render: (row) => <Link href={`/suppliers/${row.supplier_id}`}>{row.supplier_name}</Link>,
    },
    { key: "description", label: "Product", sortable: true, render: (row) => row.description },
    { key: "qty", label: "Qty", numeric: true, sortable: true, render: (row) => row.qty },
    {
      key: "unit_amount", label: "Unit", numeric: true, sortable: true,
      render: (row) => formatCurrencyAmount(row.unit_amount, row.currency),
    },
    {
      key: "amount_foreign", label: "Line total", numeric: true, sortable: true,
      render: (row) => formatCurrencyAmount(row.amount_foreign, row.currency),
    },
    {
      key: "bill_amount_zar", label: "Bill in ZAR", numeric: true, sortable: true,
      render: (row) =>
        row.fx_rate_known ? formatArchiveCurrency(row.bill_amount_zar) : <Tag size="sm" type="warm-gray">No ZAR rate</Tag>,
    },
  ],
});

const PricesTable = createWorkspaceTable<SupplierPriceRow, ArchiveContext>({
  id: "prices",
  title: "Supplier prices",
  plural: "supplier prices",
  singular: "supplier price",
  source: { kind: "server", resource: "supplier-prices" },
  defaultSort: "supplier_name",
  getRowId: (row) => row.id,
  getRowLabel: (row) => `${row.supplier_name} ${row.our_ref}`,
  searchPlaceholder: "Search SKU, product, or supplier SKU",
  empty: { title: "No supplier prices", description: "Cin7 prices by supplier appear here." },
  fields: (context) => [
    supplierField(context),
    { key: "supplier_name", label: "Supplier name", type: "text" },
    { key: "our_ref", label: "SKU", type: "text" },
    { key: "sku_name", label: "Product", type: "text" },
    { key: "supplier_sku", label: "Supplier SKU", type: "text", nullable: true },
    { key: "currency", label: "Currency", type: "text" },
    { key: "latest_price", label: "Latest", type: "number", nullable: true },
    { key: "fixed_price", label: "Fixed", type: "number", nullable: true },
  ],
  columns: [
    {
      key: "supplier_name", label: "Supplier", sortable: true,
      render: (row) => <Link href={`/suppliers/${row.supplier_id}`}>{row.supplier_name}</Link>,
    },
    { key: "our_ref", label: "SKU", sortable: true, render: (row) => <SkuLink id={row.sku_id}>{row.our_ref}</SkuLink> },
    { key: "sku_name", label: "Product", sortable: true, render: (row) => row.sku_name },
    { key: "supplier_sku", label: "Supplier SKU", sortable: true, render: (row) => row.supplier_sku ?? "—" },
    {
      key: "latest_price", label: "Latest", numeric: true, sortable: true,
      render: (row) => formatCurrencyAmount(row.latest_price, row.currency),
    },
    {
      key: "fixed_price", label: "Fixed", numeric: true, sortable: true,
      render: (row) => formatCurrencyAmount(row.fixed_price, row.currency),
    },
  ],
});

const TABS = [
  { id: "sales", label: "Sales", description: "Imported Cin7 invoices and credit notes. Archive only: no journals, no stock.", table: () => <SalesTable /> },
  { id: "purchases", label: "Purchases", description: "Imported Cin7 supplier invoices in their original currency. Amounts need cost access.", table: (context: ArchiveContext) => <PurchasesTable context={context} /> },
  { id: "prices", label: "Supplier prices", description: "Cin7 price by supplier. Prices need cost access.", table: (context: ArchiveContext) => <PricesTable context={context} /> },
] as const;

function HistoryTabs() {
  // Archived suppliers too: the archive is mostly old Cin7 suppliers.
  const suppliers = useQuery({
    queryKey: [...queryKeys.suppliers, "options", "all"],
    queryFn: () => listSupplierOptions("all"),
  }).data;
  const context = useMemo(
    () => ({ suppliers: (suppliers ?? []).map(({ id, name }) => ({ value: id, label: name })) }),
    [suppliers],
  );
  const params = useSearchParams();
  const pathname = usePathname();
  const router = useRouter();
  // ?tab= sits beside each table's own prefixed keys, so a table's URL write keeps the tab.
  const selected = Math.max(0, TABS.findIndex((tab) => tab.id === params.get("tab")));
  return (
    <Tabs
      selectedIndex={selected}
      onChange={({ selectedIndex }) => {
        const next = new URLSearchParams(params);
        next.set("tab", TABS[selectedIndex]?.id ?? "sales");
        router.replace(`${pathname}?${next.toString()}`, { scroll: false });
      }}
    >
      <TabList aria-label="Archive">
        {TABS.map((tab) => <Tab key={tab.id}>{tab.label}</Tab>)}
      </TabList>
      <TabPanels>
        {TABS.map(({ id, description, table }, index) => (
          <TabPanel key={id}>
            {/* Only the open tab queries its archive. */}
            {index === selected && (
              <Stack gap={4}>
                <p className="cds--type-helper-text-01">{description}</p>
                {table(context)}
              </Stack>
            )}
          </TabPanel>
        ))}
      </TabPanels>
    </Tabs>
  );
}

export default function HistoryPage() {
  return (
    <Stack gap={6}>
      <h1 className="cds--type-productive-heading-04">Archive</h1>
      <p className="cds--type-body-01">The old Cin7 records: past sales, purchases and supplier prices.</p>
      <Suspense fallback={<PageLoading kind="status" label="Loading archive…" />}>
        <HistoryTabs />
      </Suspense>
    </Stack>
  );
}
