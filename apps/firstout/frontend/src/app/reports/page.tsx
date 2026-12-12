"use client";

import {
  Button,
  DataTable,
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
  TextInput,
} from "@carbon/react";
import { useQuery } from "@tanstack/react-query";
import { Suspense, useMemo, useState, type ReactNode } from "react";
import { usePathname, useRouter, useSearchParams } from "next/navigation";

import { CriticalityReport } from "@/components/criticality-report";
import { LoadingRegion, LoadingTableRows } from "@/components/page-loading";
import { LeadTimesReport } from "@/components/lead-times-report";
import {
  downloadAgedStockCsv,
  downloadCashSummaryCsv,
  downloadJournalsCsv,
  downloadSalesBySkuCsv,
  downloadSalesVatCsv,
  downloadStockValuationCsv,
  downloadTrialBalanceCsv,
  formatZarAmount,
  getAgedAp,
  getAgedAr,
  getAgedStock,
  getBalanceSheet,
  getCashSummary,
  getJournalsReport,
  getProfitLoss,
  getSalesBySku,
  getSalesVat,
  getSkuCriticality,
  getSkuLeadTimes,
  getStockValuation,
  getSupplierLeadTimes,
  getTrialBalance,
  type CashSummaryReport,
  type TrialBalanceReport,
} from "@/lib/api";
import { usePageError } from "@/hooks/use-page-error";
import { useAuth } from "@/lib/auth";
import { calendarIsoDate, formatDate, localIsoDate } from "@/lib/dates";
import { invoiceBalance } from "@/lib/payment-status";
import { reportsView, type ReportTabId } from "@/lib/reports-sections";
import {
  AgedPayablesTable,
  AgedReceivablesTable,
  AgedStockTable,
  JournalsReportTable,
  SalesBySkuTable,
  StockValuationTable,
  journalReportRows,
} from "./report-tables";

function monthStartIso(): string {
  return `${localIsoDate().slice(0, 7)}-01`;
}

/** Reports whose rows are a data table (search, filters, sort, pages); the rest are statements. */
const TABLE_TABS: readonly ReportTabId[] = [
  "aged-ar", "aged-ap", "journals", "stock-valuation", "aged-stock", "sales-by-sku", "lead-times", "criticality",
];

const TRIAL_BALANCE_HEADERS = [
  { key: "code", header: "Code" },
  { key: "name", header: "Account" },
  { key: "debit_zar", header: "Debit" },
  { key: "credit_zar", header: "Credit" },
] as const;

const CASH_SUMMARY_HEADERS = [
  { key: "code", header: "Code" },
  { key: "name", header: "Account" },
  { key: "cash_in_zar", header: "Cash in" },
  { key: "cash_out_zar", header: "Cash out" },
  { key: "net_zar", header: "Net" },
] as const;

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
      <ReportsScreen />
    </Suspense>
  );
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
  const [asOf, setAsOf] = useState(localIsoDate());
  const [fromDate, setFromDate] = useState(monthStartIso());
  const [toDate, setToDate] = useState(localIsoDate());
  const [journalSource, setJournalSource] = useState("");
  const [appliedSource, setAppliedSource] = useState("");
  const onDate = asOf || localIsoDate();
  const from = fromDate || monthStartIso();
  const to = toDate || localIsoDate();

  const dates = view.tabs[view.selected].dates;
  const period = dates === "as_of" ? { onDate } : dates === "range" ? { from, to } : null;
  const reportsQuery = useQuery({
    queryKey: ["reports", activeTab, period, activeTab === "journals" ? appliedSource : null],
    queryFn: async () => {
      switch (activeTab) {
        case "aged-ar": return { agedAr: await getAgedAr(onDate) };
        case "aged-ap": return { agedAp: await getAgedAp(onDate) };
        case "profit-loss": return { profitLoss: await getProfitLoss(from, to) };
        case "balance-sheet": return { balanceSheet: await getBalanceSheet(onDate) };
        case "trial-balance": return { trialBalance: await getTrialBalance(onDate) };
        case "journals": return { journalsReport: await getJournalsReport(from, to, appliedSource) };
        case "cash-summary": return { cashSummary: await getCashSummary(from, to) };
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
    agedAr, agedAp, profitLoss, balanceSheet, trialBalance, journalsReport, cashSummary, stockValuation, agedStock, salesBySku, salesVat, skuCriticality,
  } = reportsQuery.data ?? {};
  const leadTimes = reportsQuery.data?.leadTimes;
  const agedStockLines = useMemo(() => agedStock?.buckets.flatMap((bucket) => bucket.lines), [agedStock]);
  const journalLines = useMemo(() => journalsReport && journalReportRows(journalsReport), [journalsReport]);
  // Data tables show their own load failure with Retry; the notice is for the statements and CSV errors.
  const tableTab = TABLE_TABS.includes(activeTab);
  const { error, setError } = usePageError(tableTab ? null : reportsQuery.error, "Failed to load reports.");
  const loading = reportsQuery.isFetching;
  function refresh() {
    setError(null);
    if (activeTab === "journals" && journalSource !== appliedSource) setAppliedSource(journalSource);
    else void reportsQuery.refetch();
  }

  const table = { loading, error: reportsQuery.error, onRetry: refresh };

  async function handleCsvDownload(download: () => Promise<void>) {
    try {
      await download();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to download CSV.");
    }
  }

  function trialBalanceRows(report: TrialBalanceReport | null) {
    return (
      report?.lines.map((line) => ({
        id: line.code,
        code: line.code,
        name: line.name,
        debit_zar: formatZarAmount(line.debit_zar),
        credit_zar: formatZarAmount(line.credit_zar),
      })) ?? []
    );
  }

  function cashSummaryRows(report: CashSummaryReport | null) {
    return (
      report?.accounts.map((account) => ({
        id: account.code,
        code: account.code,
        name: account.name,
        cash_in_zar: formatZarAmount(account.cash_in_zar),
        cash_out_zar: formatZarAmount(account.cash_out_zar),
        net_zar: formatZarAmount(account.net_zar),
      })) ?? []
    );
  }

  const panels: Record<ReportTabId, ReactNode> = {
    "aged-ar": (
      <Stack gap={4}>
        {agedAr && (
          <p className="cds--type-body-01">
            {invoiceBalance(agedAr.total_zar).label === "In credit" ? "Customers in credit" : "Total outstanding"}:{" "}
            {invoiceBalance(agedAr.total_zar).amount}
          </p>
        )}
        <AgedReceivablesTable context={agedAr?.lines} rows={agedAr?.lines} {...table} />
      </Stack>
    ),
    "aged-ap": (
      <Stack gap={4}>
        {agedAp && <p className="cds--type-body-01">Total outstanding: {formatZarAmount(agedAp.total_zar)}</p>}
        <AgedPayablesTable context={agedAp?.lines} rows={agedAp?.lines} {...table} />
      </Stack>
    ),
    "profit-loss": (
      <>
        {profitLoss ? (
          <Stack gap={4}>
            <p className="cds--type-body-01">
              Net profit: {formatZarAmount(profitLoss.net_profit_zar)} (
              {formatDate(profitLoss.from_date)} to {formatDate(profitLoss.to_date)})
            </p>
            <p className="cds--type-body-01">
              Income and expenses are grouped by account, including category sales.
            </p>
            <TableContainer title="Income">
              <Table>
                <TableHead>
                  <TableRow>
                    <TableHeader>Code</TableHeader>
                    <TableHeader>Account</TableHeader>
                    <TableHeader>Amount</TableHeader>
                  </TableRow>
                </TableHead>
                <TableBody>
                  {profitLoss.income.map((line) => (
                    <TableRow key={line.code}>
                      <TableCell>{line.code}</TableCell>
                      <TableCell>{line.name}</TableCell>
                      <TableCell>{formatZarAmount(line.amount_zar)}</TableCell>
                    </TableRow>
                  ))}
                  <TableRow>
                    <TableCell colSpan={2}>
                      <strong>Total income</strong>
                    </TableCell>
                    <TableCell>
                      <strong>{formatZarAmount(profitLoss.total_income_zar)}</strong>
                    </TableCell>
                  </TableRow>
                </TableBody>
              </Table>
            </TableContainer>
            <TableContainer title="Expenses">
              <Table>
                <TableHead>
                  <TableRow>
                    <TableHeader>Code</TableHeader>
                    <TableHeader>Account</TableHeader>
                    <TableHeader>Amount</TableHeader>
                  </TableRow>
                </TableHead>
                <TableBody>
                  {profitLoss.expenses.map((line) => (
                    <TableRow key={line.code}>
                      <TableCell>{line.code}</TableCell>
                      <TableCell>{line.name}</TableCell>
                      <TableCell>{formatZarAmount(line.amount_zar)}</TableCell>
                    </TableRow>
                  ))}
                  <TableRow>
                    <TableCell colSpan={2}>
                      <strong>Total expenses</strong>
                    </TableCell>
                    <TableCell>
                      <strong>{formatZarAmount(profitLoss.total_expenses_zar)}</strong>
                    </TableCell>
                  </TableRow>
                </TableBody>
              </Table>
            </TableContainer>
          </Stack>
        ) : loading && !error ? (
          <ReportLoading title="Profit and loss" columns={["Code", "Account", "Amount"]} sections={["Income", "Expenses"]} />
        ) : null}
      </>
    ),
    "balance-sheet": (
      <>
        {balanceSheet ? (
          <Stack gap={4}>
            <p className="cds--type-body-01">
              As of {formatDate(balanceSheet.as_of)} — Equity: {formatZarAmount(balanceSheet.equity_zar)}
            </p>
            <TableContainer title="Assets">
              <Table>
                <TableHead>
                  <TableRow>
                    <TableHeader>Code</TableHeader>
                    <TableHeader>Account</TableHeader>
                    <TableHeader>Balance</TableHeader>
                  </TableRow>
                </TableHead>
                <TableBody>
                  {balanceSheet.assets.map((line) => (
                    <TableRow key={line.code}>
                      <TableCell>{line.code}</TableCell>
                      <TableCell>{line.name}</TableCell>
                      <TableCell>{formatZarAmount(line.balance_zar)}</TableCell>
                    </TableRow>
                  ))}
                  <TableRow>
                    <TableCell colSpan={2}>
                      <strong>Total assets</strong>
                    </TableCell>
                    <TableCell>
                      <strong>{formatZarAmount(balanceSheet.total_assets_zar)}</strong>
                    </TableCell>
                  </TableRow>
                </TableBody>
              </Table>
            </TableContainer>
            <TableContainer title="Liabilities">
              <Table>
                <TableHead>
                  <TableRow>
                    <TableHeader>Code</TableHeader>
                    <TableHeader>Account</TableHeader>
                    <TableHeader>Balance</TableHeader>
                  </TableRow>
                </TableHead>
                <TableBody>
                  {balanceSheet.liabilities.map((line) => (
                    <TableRow key={line.code}>
                      <TableCell>{line.code}</TableCell>
                      <TableCell>{line.name}</TableCell>
                      <TableCell>{formatZarAmount(line.balance_zar)}</TableCell>
                    </TableRow>
                  ))}
                  <TableRow>
                    <TableCell colSpan={2}>
                      <strong>Total liabilities</strong>
                    </TableCell>
                    <TableCell>
                      <strong>{formatZarAmount(balanceSheet.total_liabilities_zar)}</strong>
                    </TableCell>
                  </TableRow>
                </TableBody>
              </Table>
            </TableContainer>
          </Stack>
        ) : loading && !error ? (
          <ReportLoading title="Balance sheet" columns={["Code", "Account", "Balance"]} sections={["Assets", "Liabilities"]} />
        ) : null}
      </>
    ),
    "trial-balance": (
      <>
        {trialBalance ? (
          <Stack gap={4}>
            <Stack gap={4} orientation="horizontal">
              <p className="cds--type-body-01">
                As of {formatDate(trialBalance.as_of)} — Debits {formatZarAmount(trialBalance.total_debit_zar)}{" "}
                / Credits {formatZarAmount(trialBalance.total_credit_zar)}
              </p>
              <Button
                kind="tertiary"
                onClick={() => void handleCsvDownload(() => downloadTrialBalanceCsv(asOf))}
              >
                Download CSV
              </Button>
            </Stack>
            <DataTable rows={trialBalanceRows(trialBalance)} headers={[...TRIAL_BALANCE_HEADERS]}>
              {({ rows, headers, getTableProps, getHeaderProps, getRowProps }) => (
                <TableContainer title="Trial balance">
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
                      {rows.map((row) => (
                        <TableRow {...getRowProps({ row })} key={row.id}>
                          {row.cells.map((cell) => (
                            <TableCell key={cell.id}>{cell.value}</TableCell>
                          ))}
                        </TableRow>
                      ))}
                    </TableBody>
                  </Table>
                </TableContainer>
              )}
            </DataTable>
          </Stack>
        ) : loading && !error ? (
          <ReportLoading title="Trial balance" columns={TRIAL_BALANCE_HEADERS.map(({ header }) => header)} />
        ) : null}
      </>
    ),
    "journals": (
      <Stack gap={4}>
        {journalsReport && (
          <>
            <TextInput
              id="journal-source"
              labelText="Source (optional)"
              placeholder="e.g. manual"
              helperText="Leave blank for all sources. Click Refresh to apply."
              value={journalSource}
              onChange={(event) => setJournalSource(event.target.value)}
            />
            <Stack gap={4} orientation="horizontal">
              <p className="cds--type-body-01">
                {formatDate(journalsReport.from_date)} to {formatDate(journalsReport.to_date)}
                {journalsReport.source ? ` — source ${journalsReport.source}` : ""}
              </p>
              <Button
                kind="tertiary"
                onClick={() =>
                  void handleCsvDownload(() =>
                    downloadJournalsCsv(fromDate, toDate, journalSource),
                  )
                }
              >
                Download CSV
              </Button>
            </Stack>
          </>
        )}
        <JournalsReportTable context={journalLines} rows={journalLines} {...table} />
      </Stack>
    ),
    "cash-summary": (
      <>
        {cashSummary ? (
          <Stack gap={4}>
            <Stack gap={4} orientation="horizontal">
              <p className="cds--type-body-01">
                {formatDate(cashSummary.from_date)} to {formatDate(cashSummary.to_date)} — In{" "}
                {formatZarAmount(cashSummary.total_cash_in_zar)} / Out{" "}
                {formatZarAmount(cashSummary.total_cash_out_zar)} / Net{" "}
                {formatZarAmount(cashSummary.total_net_zar)}
              </p>
              <Button
                kind="tertiary"
                onClick={() =>
                  void handleCsvDownload(() => downloadCashSummaryCsv(fromDate, toDate))
                }
              >
                Download CSV
              </Button>
            </Stack>
            <DataTable rows={cashSummaryRows(cashSummary)} headers={[...CASH_SUMMARY_HEADERS]}>
              {({ rows, headers, getTableProps, getHeaderProps, getRowProps }) => (
                <TableContainer title="Cash summary">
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
                      {rows.map((row) => (
                        <TableRow {...getRowProps({ row })} key={row.id}>
                          {row.cells.map((cell) => (
                            <TableCell key={cell.id}>{cell.value}</TableCell>
                          ))}
                        </TableRow>
                      ))}
                    </TableBody>
                  </Table>
                </TableContainer>
              )}
            </DataTable>
          </Stack>
        ) : loading && !error ? (
          <ReportLoading title="Cash summary" columns={CASH_SUMMARY_HEADERS.map(({ header }) => header)} />
        ) : null}
      </>
    ),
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
        {view.asOfLabel && (
          <ReportDatePicker id="as-of" labelText={view.asOfLabel} value={asOf} fallback={localIsoDate()} onChange={setAsOf} />
        )}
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
