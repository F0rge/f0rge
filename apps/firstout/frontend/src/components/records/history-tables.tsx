"use client";

import { formatCurrencyAmount } from "@/lib/money";
import { formatDate } from "@/lib/dates";
import { Stack, TableContainer, Tag } from "@carbon/react";
import Link from "next/link";
import { SkuLink } from "@/components/sku-link";
import { useCallback } from "react";
import { LoadingField, LoadingTableRows } from "@/components/page-loading";

import {
  listPurchaseHistory,
  listSalesHistory,
  listSupplierPrices,
  type ListParams,
  type PurchaseHistoryRow,
  type SalesHistoryRow,
  type SupplierPriceRow,
} from "@/lib/api";
import { formatArchiveCurrency } from "@/lib/source-history";

import { RecordsTable, type RecordsColumn } from "./records-table";

const SALES_COLUMNS: RecordsColumn<SalesHistoryRow>[] = [
  { key: "issue_date", header: "Date", render: (row) => formatDate(row.issue_date) },
  {
    key: "document_number",
    header: "Document",
    render: (row) => (
      <>
        {row.document_number}{" "}
        {row.kind === "credit_note" ? (
          <Tag size="sm" type="purple">
            Credit
          </Tag>
        ) : null}
      </>
    ),
  },
  {
    key: "customer_name",
    header: "Customer",
    render: (row) =>
      row.customer_id ? (
        <Link href={`/customers/${row.customer_id}`}>{row.customer_name ?? "—"}</Link>
      ) : (
        "—"
      ),
  },
  { key: "our_ref", header: "SKU", render: (row) => row.our_ref ?? "—" },
  { key: "description", header: "Product", render: (row) => row.description },
  { key: "qty", header: "Qty", render: (row) => Number(row.qty).toString() },
  { key: "ex_vat", header: "Ex VAT", render: (row) => formatArchiveCurrency(row.ex_vat) },
  { key: "vat_amount", header: "Tax", render: (row) => formatArchiveCurrency(row.vat_amount) },
  { key: "inc_vat", header: "Inc VAT", render: (row) => formatArchiveCurrency(row.inc_vat) },
];

const PURCHASE_COLUMNS: RecordsColumn<PurchaseHistoryRow>[] = [
  { key: "issue_date", header: "Date", render: (row) => formatDate(row.issue_date) },
  { key: "bill_number", header: "Bill", render: (row) => row.bill_number },
  {
    key: "supplier_name",
    header: "Supplier",
    render: (row) => <Link href={`/suppliers/${row.supplier_id}`}>{row.supplier_name}</Link>,
  },
  { key: "description", header: "Product", render: (row) => row.description },
  { key: "qty", header: "Qty", render: (row) => row.qty },
  { key: "unit_amount", header: "Unit", render: (row) => formatCurrencyAmount(row.unit_amount, row.currency) },
  {
    key: "amount_foreign",
    header: "Line total",
    render: (row) => formatCurrencyAmount(row.amount_foreign, row.currency),
  },
  {
    key: "bill_amount_zar",
    header: "Bill in ZAR",
    render: (row) =>
      row.fx_rate_known ? (
        formatArchiveCurrency(row.bill_amount_zar)
      ) : (
        <Tag size="sm" type="warm-gray">
          No ZAR rate
        </Tag>
      ),
  },
];

const PRICE_COLUMNS: RecordsColumn<SupplierPriceRow>[] = [
  {
    key: "supplier_name",
    header: "Supplier",
    render: (row) => <Link href={`/suppliers/${row.supplier_id}`}>{row.supplier_name}</Link>,
  },
  {
    key: "our_ref",
    header: "SKU",
    render: (row) => <SkuLink id={row.sku_id}>{row.our_ref}</SkuLink>,
  },
  { key: "sku_name", header: "Product", render: (row) => row.sku_name },
  { key: "supplier_sku", header: "Supplier SKU", render: (row) => row.supplier_sku ?? "—" },
  { key: "latest_price", header: "Latest", render: (row) => formatCurrencyAmount(row.latest_price, row.currency) },
  { key: "fixed_price", header: "Fixed", render: (row) => formatCurrencyAmount(row.fixed_price, row.currency) },
];

export function PartyHistoryLoading({ type }: { type: "sales" | "purchases" | "prices" }) {
  const table = {
    sales: {
      title: "Sales history",
      description: "Imported Cin7 invoices and credit notes. Archive only: no journals, no stock.",
      columns: SALES_COLUMNS,
    },
    purchases: {
      title: "Purchase history",
      description: "Imported Cin7 supplier invoices in their original currency. Amounts need cost access.",
      columns: PURCHASE_COLUMNS,
    },
    prices: {
      title: "Supplier prices",
      description: "Cin7 price by supplier. Prices need cost access.",
      columns: PRICE_COLUMNS,
    },
  }[type];
  return (
    <Stack gap={4}>
      <LoadingField />
      <TableContainer title={table.title} description={table.description}>
        <LoadingTableRows columns={table.columns.map(({ header }) => header)} size="sm" pagination />
      </TableContainer>
    </Stack>
  );
}

export function SalesHistoryTable({ customerId }: { customerId?: string }) {
  const load = useCallback(
    (params: ListParams) => listSalesHistory(params, { customer_id: customerId }),
    [customerId],
  );
  return (
    <RecordsTable
      title="Sales history"
      description="Imported Cin7 invoices and credit notes. Archive only: no journals, no stock."
      columns={SALES_COLUMNS}
      load={load}
      rowId={(row, index) => `${row.document_id}-${index}`}
      hideWhenMissing={Boolean(customerId)}
      searchPlaceholder="Search document, product, customer, or SKU"
    />
  );
}

export function PurchaseHistoryTable({ supplierId }: { supplierId?: string }) {
  const load = useCallback(
    (params: ListParams) => listPurchaseHistory(params, { supplier_id: supplierId }),
    [supplierId],
  );
  return (
    <RecordsTable
      title="Purchase history"
      description="Imported Cin7 supplier invoices in their original currency. Amounts need cost access."
      columns={PURCHASE_COLUMNS}
      load={load}
      rowId={(row, index) => `${row.bill_id}-${index}`}
      searchPlaceholder="Search bill, product, or supplier"
    />
  );
}

export function SupplierPricesTable({ supplierId }: { supplierId?: string }) {
  const load = useCallback(
    (params: ListParams) => listSupplierPrices(params, { supplier_id: supplierId }),
    [supplierId],
  );
  return (
    <RecordsTable
      title="Supplier prices"
      description="Cin7 price by supplier. Prices need cost access."
      columns={PRICE_COLUMNS}
      load={load}
      rowId={(row) => row.id}
      searchPlaceholder="Search SKU, product, or supplier SKU"
    />
  );
}
