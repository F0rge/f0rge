"use client";

import {
  Button,
  DatePicker,
  DatePickerInput,
  InlineNotification,
  SkeletonText,
  Stack,
  Tab,
  TabList,
  TabPanel,
  TabPanels,
  Tabs,
  Table,
  TableBody,
  TableCell,
  TableContainer,
  TableHead,
  TableHeader,
  TableRow,
} from "@carbon/react";
import { useQuery } from "@tanstack/react-query";
import { Suspense, useMemo, useState, type ReactNode } from "react";
import { legacyBooksUrl } from "@/lib/books-period";
import { redirect, usePathname, useRouter, useSearchParams } from "next/navigation";

import { CriticalityReport } from "@/components/criticality-report";
import { LoadingRegion, LoadingTableRows } from "@/components/page-loading";
import { LeadTimesReport } from "@/components/lead-times-report";
import {
  downloadAgedStockCsv,
  downloadSalesBySkuCsv,
  downloadSalesVatCsv,
  downloadStockValuationCsv,
  formatZarAmount,
  getAgedStock,
  getSalesBySku,
  getSalesVat,
  getSkuCriticality,
  getSkuLeadTimes,
  getStockValuation,
  getSupplierLeadTimes,
} from "@/lib/api";
import { usePageError } from "@/hooks/use-page-error";
import { useAuth } from "@/lib/auth";
import { calendarIsoDate, formatDate, localIsoDate } from "@/lib/dates";
import { reportsView, type ReportTabId } from "@/lib/reports-sections";
import {
  AgedStockTable,
  SalesBySkuTable,
  StockValuationTable,
} from "./report-tables";

function monthStartIso(): string {
  return `${localIsoDate().slice(0, 7)}-01`;
}

/** Reports whose rows are a data table (search, filters, sort, pages); the rest are statements. */
const TABLE_TABS: readonly ReportTabId[] = [
  "stock-valuation", "aged-stock", "sales-by-sku", "lead-times", "criticality",
];


/**
 * A report date filter. Carbon writes a typed, pasted or picked date into the input itself, so
 * DatePickerInput's onChange misses it: dates come from DatePicker's onChange. An emptied field
 * still reports "" through the input, which falls back to the default date. The "" is applied
 * first: Carbon redraws the input only when `value` changes.
 */
function ReportDatePicker({ id, labelText, value, fallback, onChange }: {
  id: string;
  labelText: string;
  value: string;
  fallback: string;
  onChange: (value: string) => void;
}) {
  const change = (next: string) => {
    onChange(next);
    if (!next) setTimeout(() => onChange(fallback));
  };
  return (
    <DatePicker
      datePickerType="single"
      dateFormat="Y-m-d"
      value={value}
      onChange={([date]) => change(date ? calendarIsoDate(date.getFullYear(), date.getMonth(), date.getDate()) : "")}
    >
      <DatePickerInput
        id={id}
        labelText={labelText}
        placeholder="YYYY-MM-DD"
        onChange={(event) => {
          if (!event.target.value) change("");
        }}
      />
    </DatePicker>
  );
}

function ReportLoading({ title, columns, sections = [title] }: {
  title: string;
  columns: readonly string[] | number;
  sections?: readonly string[];
}) {
  return (
    <LoadingRegion label={`Loading ${title.toLowerCase()}…`}>
      <Stack gap={4}>
        <div aria-hidden="true"><SkeletonText width="min(24rem, 85%)" /></div>
        {sections.map((section) => (
          <TableContainer key={section} title={section}>
            <LoadingTableRows columns={columns} />
          </TableContainer>
        ))}
      </Stack>
    </LoadingRegion>
  );
}

export default function ReportsPage() {
  return (
    <Suspense>
      <ReportsRoute />
    </Suspense>
  );
}

function ReportsRoute() {
  const params = useSearchParams();
  const legacy = legacyBooksUrl("/reports",new URLSearchParams(params.toString()));
  if (legacy) redirect(legacy);
  return <ReportsScreen />;
}

function ReportsScreen() {
  const { user } = useAuth();
  const params = useSearchParams();
  const pathname = usePathname();
  const router = useRouter();
  const view = reportsView(params.get("section"), params.get("tab"));
  const { activeTab } = view;
  // The tab lives in the URL (?tab=), so it survives a reload; other parameters (section, SKU panel) are kept.
  function selectTab(id: string | undefined) {
    if (!id) return;
    const next = new URLSearchParams(params);
    next.set("tab", id);
    router.replace(`${pathname}?${next}`, { scroll: false });
  }
  const [fromDate, setFromDate] = useState(monthStartIso());
  const [toDate, setToDate] = useState(localIsoDate());
  const from = fromDate || monthStartIso();
  const to = toDate || localIsoDate();

  const dates = view.tabs[view.selected].dates;
  const period = dates === "range" ? { from, to } : null;
  const reportsQuery = useQuery({
    queryKey: ["reports", activeTab, period, null],
    queryFn: async () => {
      switch (activeTab) {
        case "stock-valuation": return { stockValuation: await getStockValuation() };
        case "aged-stock": return { agedStock: await getAgedStock() };
        case "sales-by-sku": return { salesBySku: await getSalesBySku(from, to) };
        case "sales-vat": return { salesVat: await getSalesVat(from, to) };
        case "criticality": return { skuCriticality: await getSkuCriticality(from, to) };
        case "lead-times": {
          const [suppliers, skus] = await Promise.all([getSupplierLeadTimes(), getSkuLeadTimes()]);
          return { leadTimes: { suppliers: suppliers.rows, skus: skus.rows } };
        }
      }
    },
    enabled: Boolean(user),
    placeholderData: (previous, query) => query?.queryKey[1] === activeTab ? previous : undefined,
  });
  const {
    stockValuation, agedStock, salesBySku, salesVat, skuCriticality,
  } = reportsQuery.data ?? {};
  const leadTimes = reportsQuery.data?.leadTimes;
  const agedStockLines = useMemo(() => agedStock?.buckets.flatMap((bucket) => bucket.lines), [agedStock]);
  // Data tables show their own load failure with Retry; the notice is for the statements and CSV errors.
  const tableTab = TABLE_TABS.includes(activeTab);
  const { error, setError } = usePageError(tableTab ? null : reportsQuery.error, "Failed to load reports.");
  const loading = reportsQuery.isFetching;
  function refresh() {
    setError(null);
    void reportsQuery.refetch();
  }

  const table = { loading, error: reportsQuery.error, onRetry: refresh };

  async function handleCsvDownload(download: () => Promise<void>) {
    try {
      await download();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to download CSV.");
    }
  }

  const panels: Record<ReportTabId, ReactNode> = {
    "stock-valuation": (
      <Stack gap={4}>
        {stockValuation && (
          <Stack gap={4} orientation="horizontal">
            <p className="cds--type-body-01">
              Total inventory value: {formatZarAmount(stockValuation.total_value_zar)}
            </p>
            <Button
              kind="tertiary"
              onClick={() => void handleCsvDownload(downloadStockValuationCsv)}
            >
              Download CSV
            </Button>
          </Stack>
        )}
        <StockValuationTable context={stockValuation?.lines} rows={stockValuation?.lines} {...table} />
      </Stack>
    ),
    "aged-stock": (
      <Stack gap={4}>
        {agedStock && (
          <>
            <Stack gap={4} orientation="horizontal">
              <p className="cds--type-body-01">Current snapshot by age bucket.</p>
              <Button
                kind="tertiary"
                onClick={() => void handleCsvDownload(downloadAgedStockCsv)}
              >
                Download CSV
              </Button>
            </Stack>
            <TableContainer title="Age buckets">
              <Table>
                <TableHead>
                  <TableRow>
                    <TableHeader>Bucket</TableHeader>
                    <TableHeader>Qty</TableHeader>
                    <TableHeader>Value</TableHeader>
                  </TableRow>
                </TableHead>
                <TableBody>
                  {agedStock.buckets.map((bucket) => (
                    <TableRow key={bucket.bucket}>
                      <TableCell>{bucket.label}</TableCell>
                      <TableCell>{bucket.qty}</TableCell>
                      <TableCell>{formatZarAmount(bucket.value_zar)}</TableCell>
                    </TableRow>
                  ))}
                </TableBody>
              </Table>
            </TableContainer>
          </>
        )}
        <AgedStockTable context={agedStock} rows={agedStockLines} {...table} />
      </Stack>
    ),
    "sales-by-sku": (
      <Stack gap={4}>
        {salesBySku && (
          <Stack gap={4} orientation="horizontal">
            <p className="cds--type-body-01">
              {formatDate(salesBySku.from_date)} to {formatDate(salesBySku.to_date)}
            </p>
            <Button
              kind="tertiary"
              onClick={() =>
                void handleCsvDownload(() =>
                  downloadSalesBySkuCsv(fromDate, toDate),
                )
              }
            >
              Download CSV
            </Button>
          </Stack>
        )}
        <SalesBySkuTable rows={salesBySku?.lines} {...table} />
      </Stack>
    ),
    "lead-times": (
      <LeadTimesReport
        suppliers={leadTimes?.suppliers}
        skus={leadTimes?.skus}
        {...table}
        onCsvError={setError}
      />
    ),
    "criticality": (
      <CriticalityReport
        report={skuCriticality}
        fromDate={fromDate}
        toDate={toDate}
        {...table}
        onCsvError={setError}
      />
    ),
    "sales-vat": (
      <>
        {salesVat ? (
          <Stack gap={4}>
            <Stack gap={4} orientation="horizontal">
              <p className="cds--type-body-01">
                {formatDate(salesVat.from_date)} to {formatDate(salesVat.to_date)}
              </p>
              <Button
                kind="tertiary"
                onClick={() =>
                  void handleCsvDownload(() => downloadSalesVatCsv(fromDate, toDate))
                }
              >
                Download CSV
              </Button>
            </Stack>
            <TableContainer title="Sales VAT summary">
              <Table>
                <TableBody>
                  <TableRow>
                    <TableCell>Invoices</TableCell>
                    <TableCell>{salesVat.invoice_count}</TableCell>
                  </TableRow>
                  <TableRow>
                    <TableCell>Subtotal (ex VAT)</TableCell>
                    <TableCell>{formatZarAmount(salesVat.subtotal_ex_vat)}</TableCell>
                  </TableRow>
                  <TableRow>
                    <TableCell>VAT amount</TableCell>
                    <TableCell>{formatZarAmount(salesVat.vat_amount)}</TableCell>
                  </TableRow>
                  <TableRow>
                    <TableCell>Total (inc VAT)</TableCell>
                    <TableCell>{formatZarAmount(salesVat.total_inc_vat)}</TableCell>
                  </TableRow>
                  <TableRow>
                    <TableCell>Amount paid</TableCell>
                    <TableCell>{formatZarAmount(salesVat.amount_paid)}</TableCell>
                  </TableRow>
                </TableBody>
              </Table>
            </TableContainer>
          </Stack>
        ) : loading && !error ? (
          <ReportLoading title="Sales VAT summary" columns={2} />
        ) : null}
      </>
    ),
  };

  return (
    <Stack gap={6} className="firstout-shrink-stack">
      <div>
        <h1 className="cds--type-productive-heading-04">{view.title}</h1>
        <p className="cds--type-body-01">{view.description}</p>
      </div>

      {error ? (
        <InlineNotification
          kind="error"
          title="Error"
          subtitle={error}
          onCloseButtonClick={() => setError(null)}
          lowContrast
        />
      ) : null}
      <div className="firstout-filter-row">
        {view.rangeLabels && (
          <>
            <ReportDatePicker id="from-date" labelText={view.rangeLabels.from} value={fromDate} fallback={monthStartIso()} onChange={setFromDate} />
            <ReportDatePicker id="to-date" labelText={view.rangeLabels.to} value={toDate} fallback={localIsoDate()} onChange={setToDate} />
          </>
        )}
        <Button kind="primary" disabled={loading} onClick={refresh}>
          {loading ? "Loading…" : "Refresh"}
        </Button>
      </div>

      <Tabs
        key={view.section ?? "all"}
        selectedIndex={view.selected}
        onChange={({ selectedIndex }) => selectTab(view.tabs[selectedIndex]?.id)}
      >
        <TabList aria-label={view.title}>
          {view.tabs.map((tab) => <Tab key={tab.id}>{tab.label}</Tab>)}
        </TabList>
        <TabPanels>
          {/* Only the open report: hidden tables would keep their own URL query in step with no rows. */}
          {view.tabs.map((tab) => <TabPanel key={tab.id}>{tab.id === activeTab && panels[tab.id]}</TabPanel>)}
        </TabPanels>
      </Tabs>
    </Stack>
  );
}
