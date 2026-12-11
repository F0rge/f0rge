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
import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { Suspense, useState, type ReactNode } from "react";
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
  type AgedReport,
  type AgedStockReport,
  type CashSummaryReport,
  type JournalReport,
  type SalesBySkuReport,
  type StockValuationReport,
  type TrialBalanceReport,
} from "@/lib/api";
import { usePageError } from "@/hooks/use-page-error";
import { useAuth } from "@/lib/auth";
import { localIsoDate } from "@/lib/dates";
import { formatInvoiceBalance, invoiceBalance } from "@/lib/payment-status";
import { reportsView, type ReportTabId } from "@/lib/reports-sections";

function monthStartIso(): string {
  const now = new Date();
  return `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, "0")}-01`;
}

const AGED_HEADERS = [
  { key: "document_number", header: "Document" },
  { key: "contact_name", header: "Contact" },
  { key: "issue_date", header: "Issue date" },
  { key: "days_outstanding", header: "Days" },
  { key: "bucket", header: "Bucket" },
  { key: "balance_zar", header: "Balance" },
] as const;

const STOCK_VALUATION_HEADERS = [
  { key: "location_name", header: "Location" },
  { key: "our_ref", header: "Our ref" },
  { key: "name", header: "Name" },
  { key: "on_hand", header: "On hand" },
  { key: "unit_cost_zar", header: "Unit cost" },
  { key: "value_zar", header: "Value" },
] as const;

const AGED_STOCK_HEADERS = [
  { key: "our_ref", header: "Our ref" },
  { key: "location_name", header: "Location" },
  { key: "on_hand", header: "On hand" },
  { key: "days", header: "Days" },
  { key: "bucket", header: "Bucket" },
  { key: "value_zar", header: "Value" },
] as const;

const SALES_BY_SKU_HEADERS = [
  { key: "our_ref", header: "Our ref" },
  { key: "name", header: "Name" },
  { key: "qty", header: "Qty" },
  { key: "ex_vat_zar", header: "Ex VAT" },
  { key: "inc_vat_zar", header: "Inc VAT" },
] as const;

const TRIAL_BALANCE_HEADERS = [
  { key: "code", header: "Code" },
  { key: "name", header: "Account" },
  { key: "debit_zar", header: "Debit" },
  { key: "credit_zar", header: "Credit" },
] as const;

const JOURNAL_REPORT_HEADERS = [
  { key: "entry_date", header: "Date" },
  { key: "journal_number", header: "Number" },
  { key: "document_type", header: "Type" },
  { key: "source", header: "Source" },
  { key: "memo", header: "Memo" },
  { key: "status", header: "Status" },
  { key: "account_code", header: "Account" },
  { key: "account_name", header: "Name" },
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
      onChange={([date]) => change(date ? localIsoDate(date) : "")}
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
  const section = view.section;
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

  const reportsQuery = useQuery({
    queryKey: ["reports", "section", section, { onDate, from, to, source: appliedSource }],
    queryFn: async () => {
      // Only the visible section's reports are fetched, so a failing books report never shows on Stock.
      const fetchIf = <T,>(id: ReportTabId, load: () => Promise<T>): Promise<T | null> => (view.shows(id) ? load() : Promise.resolve(null));
      const [agedAr, agedAp, profitLoss, balanceSheet, trialBalance, journalsReport, cashSummary, stockValuation, agedStock, salesBySku, salesVat] =
        await Promise.all([
          fetchIf("aged-ar", () => getAgedAr(onDate)),
          fetchIf("aged-ap", () => getAgedAp(onDate)),
          fetchIf("profit-loss", () => getProfitLoss(from, to)),
          fetchIf("balance-sheet", () => getBalanceSheet(onDate)),
          fetchIf("trial-balance", () => getTrialBalance(onDate)),
          fetchIf("journals", () => getJournalsReport(from, to, appliedSource)),
          fetchIf("cash-summary", () => getCashSummary(from, to)),
          fetchIf("stock-valuation", () => getStockValuation()),
          fetchIf("aged-stock", () => getAgedStock()),
          fetchIf("sales-by-sku", () => getSalesBySku(from, to)),
          fetchIf("sales-vat", () => getSalesVat(from, to)),
        ]);
      return { agedAr, agedAp, profitLoss, balanceSheet, trialBalance, journalsReport, cashSummary, stockValuation, agedStock, salesBySku, salesVat };
    },
    enabled: Boolean(user),
    placeholderData: keepPreviousData,
  });
  const {
    agedAr, agedAp, profitLoss, balanceSheet, trialBalance, journalsReport, cashSummary, stockValuation, agedStock, salesBySku, salesVat,
  } = reportsQuery.data ?? {};
  const { error, setError } = usePageError(reportsQuery.error, "Failed to load reports.");

  const leadTimesQuery = useQuery({
    queryKey: ["reports", "lead-times"],
    queryFn: async () => {
      const [suppliers, skus] = await Promise.all([getSupplierLeadTimes(), getSkuLeadTimes()]);
      return { suppliers: suppliers.rows, skus: skus.rows };
    },
    enabled: Boolean(user) && view.shows("lead-times"),
  });
  const leadTimesError = leadTimesQuery.error ? leadTimesQuery.error.message || "Failed to load lead times." : null;
  const leadTimes = leadTimesQuery.data ?? (leadTimesError ? { suppliers: [], skus: [] } : null);

  const criticalityQuery = useQuery({
    queryKey: ["reports", "criticality", { from, to }],
    queryFn: () => getSkuCriticality(from, to),
    enabled: Boolean(user) && view.shows("criticality"),
    placeholderData: keepPreviousData,
  });
  const skuCriticality = criticalityQuery.data;
  const criticalityError = criticalityQuery.error ? criticalityQuery.error.message || "Failed to load criticality." : null;

  const loading = reportsQuery.isFetching || leadTimesQuery.isFetching || criticalityQuery.isFetching;
  function refresh() {
    setError(null);
    if (journalSource !== appliedSource) setAppliedSource(journalSource);
    else void reportsQuery.refetch();
    if (view.shows("lead-times")) void leadTimesQuery.refetch();
    if (view.shows("criticality")) void criticalityQuery.refetch();
  }

  // Receivables can be negative (a customer in credit after a credit note); show those as credit.
  function agedRows(report: AgedReport | null, formatBalance: (amount: string) => string = formatZarAmount) {
    return (
      report?.lines.map((line) => ({
        id: line.document_number,
        document_number: line.document_number,
        contact_name: line.contact_name,
        issue_date: line.issue_date,
        days_outstanding: String(line.days_outstanding),
        bucket: line.bucket,
        balance_zar: formatBalance(line.balance_zar),
      })) ?? []
    );
  }

  async function handleCsvDownload(download: () => Promise<void>) {
    try {
      await download();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to download CSV.");
    }
  }

  function stockValuationRows(report: StockValuationReport | null) {
    return (
      report?.lines.map((line) => ({
        id: `${line.location_id}-${line.sku_id}`,
        location_name: line.location_name,
        our_ref: line.our_ref,
        name: line.name,
        on_hand: String(line.on_hand),
        unit_cost_zar: formatZarAmount(line.unit_cost_zar),
        value_zar: formatZarAmount(line.value_zar),
      })) ?? []
    );
  }

  function agedStockRows(report: AgedStockReport | null) {
    const lines = report?.buckets.flatMap((bucket) => bucket.lines) ?? [];
    return lines.map((line) => ({
      id: `${line.sku_id}-${line.location_id}`,
      our_ref: line.our_ref,
      location_name: line.location_name,
      on_hand: String(line.on_hand),
      days: String(line.days),
      bucket: line.bucket,
      value_zar: formatZarAmount(line.value_zar),
    }));
  }

  function salesBySkuRows(report: SalesBySkuReport | null) {
    return (
      report?.lines.map((line) => ({
        id: line.sku_id,
        our_ref: line.our_ref,
        name: line.name,
        qty: String(line.qty),
        ex_vat_zar: formatZarAmount(line.ex_vat_zar),
        inc_vat_zar: formatZarAmount(line.inc_vat_zar),
      })) ?? []
    );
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

  function journalReportRows(report: JournalReport | null) {
    return (
      report?.entries.flatMap((entry, entryIndex) =>
        entry.lines.map((line, lineIndex) => ({
          id: `${entry.journal_number ?? "journal"}-${entryIndex}-${lineIndex}`,
          entry_date: entry.entry_date,
          journal_number: entry.journal_number ?? "",
          document_type: entry.document_type,
          source: entry.source ?? "",
          memo: entry.memo ?? "",
          status: entry.status,
          account_code: line.account_code,
          account_name: line.account_name,
          debit_zar: formatZarAmount(line.debit_zar),
          credit_zar: formatZarAmount(line.credit_zar),
        })),
      ) ?? []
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
      <>
        {agedAr ? (
          <Stack gap={4}>
            <p className="cds--type-body-01">
              {invoiceBalance(agedAr.total_zar).label === "In credit" ? "Customers in credit" : "Total outstanding"}:{" "}
              {invoiceBalance(agedAr.total_zar).amount}
            </p>
            <DataTable rows={agedRows(agedAr, formatInvoiceBalance)} headers={[...AGED_HEADERS]}>
              {({ rows, headers, getTableProps, getHeaderProps, getRowProps }) => (
                <TableContainer title="Aged accounts receivable">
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
          <ReportLoading title="Aged accounts receivable" columns={AGED_HEADERS.map(({ header }) => header)} />
        ) : null}
      </>
    ),
    "aged-ap": (
      <>
        {agedAp ? (
          <Stack gap={4}>
            <p className="cds--type-body-01">
              Total outstanding: {formatZarAmount(agedAp.total_zar)}
            </p>
            <DataTable rows={agedRows(agedAp)} headers={[...AGED_HEADERS]}>
              {({ rows, headers, getTableProps, getHeaderProps, getRowProps }) => (
                <TableContainer title="Aged accounts payable">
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
          <ReportLoading title="Aged accounts payable" columns={AGED_HEADERS.map(({ header }) => header)} />
        ) : null}
      </>
    ),
    "profit-loss": (
      <>
        {profitLoss ? (
          <Stack gap={4}>
            <p className="cds--type-body-01">
              Net profit: {formatZarAmount(profitLoss.net_profit_zar)} (
              {profitLoss.from_date} to {profitLoss.to_date})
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
              As of {balanceSheet.as_of} — Equity: {formatZarAmount(balanceSheet.equity_zar)}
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
                As of {trialBalance.as_of} — Debits {formatZarAmount(trialBalance.total_debit_zar)}{" "}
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
      <>
        {journalsReport ? (
          <Stack gap={4}>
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
                {journalsReport.from_date} to {journalsReport.to_date}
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
            <DataTable
              rows={journalReportRows(journalsReport)}
              headers={[...JOURNAL_REPORT_HEADERS]}
            >
              {({ rows, headers, getTableProps, getHeaderProps, getRowProps }) => (
                <TableContainer title="Journals">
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
          <ReportLoading title="Journals" columns={JOURNAL_REPORT_HEADERS.map(({ header }) => header)} />
        ) : null}
      </>
    ),
    "cash-summary": (
      <>
        {cashSummary ? (
          <Stack gap={4}>
            <Stack gap={4} orientation="horizontal">
              <p className="cds--type-body-01">
                {cashSummary.from_date} to {cashSummary.to_date} — In{" "}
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
      <>
        {stockValuation ? (
          <Stack gap={4}>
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
            <DataTable
              rows={stockValuationRows(stockValuation)}
              headers={[...STOCK_VALUATION_HEADERS]}
            >
              {({ rows, headers, getTableProps, getHeaderProps, getRowProps }) => (
                <TableContainer title="Stock valuation">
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
          <ReportLoading title="Stock valuation" columns={STOCK_VALUATION_HEADERS.map(({ header }) => header)} />
        ) : null}
      </>
    ),
    "aged-stock": (
      <>
        {agedStock ? (
          <Stack gap={4}>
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
            <DataTable rows={agedStockRows(agedStock)} headers={[...AGED_STOCK_HEADERS]}>
              {({ rows, headers, getTableProps, getHeaderProps, getRowProps }) => (
                <TableContainer title="Aged stock detail">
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
          <ReportLoading title="Aged stock detail" columns={AGED_STOCK_HEADERS.map(({ header }) => header)} />
        ) : null}
      </>
    ),
    "sales-by-sku": (
      <>
        {salesBySku ? (
          <Stack gap={4}>
            <Stack gap={4} orientation="horizontal">
              <p className="cds--type-body-01">
                {salesBySku.from_date} to {salesBySku.to_date}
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
            <DataTable rows={salesBySkuRows(salesBySku)} headers={[...SALES_BY_SKU_HEADERS]}>
              {({ rows, headers, getTableProps, getHeaderProps, getRowProps }) => (
                <TableContainer title="Sales by SKU">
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
          <ReportLoading title="Sales by SKU" columns={SALES_BY_SKU_HEADERS.map(({ header }) => header)} />
        ) : null}
      </>
    ),
    "lead-times": (
      <>
        {leadTimes ? (
          <LeadTimesReport
            suppliers={leadTimes.suppliers}
            skus={leadTimes.skus}
            error={leadTimesError}
            onCsvError={setError}
          />
        ) : loading && !leadTimesError ? (
          <ReportLoading title="Supplier lead times" columns={["Supplier", "n", "Median PO→receive", "Last 3", "Water median", "P90"]} />
        ) : null}
      </>
    ),
    "criticality": (
      <>
        {skuCriticality ? (
          <CriticalityReport
            report={skuCriticality}
            fromDate={fromDate}
            toDate={toDate}
            error={criticalityError}
            onCsvError={setError}
          />
        ) : criticalityError ? (
          <InlineNotification
            kind="error"
            title="Criticality"
            subtitle={criticalityError}
            hideCloseButton
            lowContrast
          />
        ) : loading && !criticalityError ? (
          <ReportLoading title="SKU criticality" columns={["Our ref", "Name", "Category", "Qty", "Value", "Share %", "Cumulative %", "ABC", "50% band"]} />
        ) : null}
      </>
    ),
    "sales-vat": (
      <>
        {salesVat ? (
          <Stack gap={4}>
            <Stack gap={4} orientation="horizontal">
              <p className="cds--type-body-01">
                {salesVat.from_date} to {salesVat.to_date}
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
    <Stack gap={6}>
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

      <Stack gap={4} orientation="horizontal">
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
      </Stack>

      <Tabs
        key={view.section ?? "all"}
        selectedIndex={view.selected}
        onChange={({ selectedIndex }) => selectTab(view.tabs[selectedIndex]?.id)}
      >
        <TabList aria-label={view.title}>
          {view.tabs.map((tab) => <Tab key={tab.id}>{tab.label}</Tab>)}
        </TabList>
        <TabPanels>
          {view.tabs.map((tab) => <TabPanel key={tab.id}>{panels[tab.id]}</TabPanel>)}
        </TabPanels>
      </Tabs>
    </Stack>
  );
}
