import { useMemo, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { Button, Tag } from "@carbon/react";
import { Copy } from "@carbon/icons-react";
import { createWorkspaceTable, type WorkspaceField } from "@/components/record-workspace";
import { apiFetch } from "@/lib/api";
import { csvText } from "@/lib/csv";
import { formatDate } from "@/lib/dates";
import { formatZarCents as money } from "@/lib/money";
import { applyWorkspaceQuery, readWorkspaceQuery } from "@/lib/record-workspace";
import type { components } from "@/lib/generated/api-schema";
import type { Period, LedgerAccount } from "../books/period-bar";
import { DOCUMENT_TYPES } from "./journals-table";
import { Natural } from "./natural";

type AccountLedger = components["schemas"]["AccountLedger"];
/** A posting with its place in posting order: the endpoint's order, which the balance follows. */
export type TransactionRow = AccountLedger["items"][number] & { seq: number };
type Context = { type: string };

const PREFIX = "transactions";
const amount = (n: string) => (Number(n) ? money(n) : "");
export const sourceLabel = (r: TransactionRow) =>
  r.source === "void"
    ? "Reversal"
    : r.source === "import:simplepay"
      ? "Payroll"
      : DOCUMENT_TYPES[r.document_type];

const FIELDS: WorkspaceField[] = [
  // Posting order. Sorting by date alone would tie same-day postings in id order.
  { key: "seq", label: "Posting order", type: "number" },
  { key: "entry_date", label: "Date", type: "date" },
  {
    key: "document_type",
    label: "Source",
    type: "enum",
    quick: true,
    allLabel: "All sources",
    options: Object.entries(DOCUMENT_TYPES).map(([value, label]) => ({ value, label })),
  },
  { key: "document_number", label: "Number", type: "text", nullable: true },
  { key: "journal_number", label: "Journal", type: "text", nullable: true },
  { key: "party", label: "Party", type: "text", nullable: true },
  { key: "memo", label: "Narration", type: "text", nullable: true },
  {
    key: "status",
    label: "Status",
    type: "enum",
    options: [
      { value: "posted", label: "Posted" },
      { value: "voided", label: "Voided" },
    ],
  },
  { key: "debit_zar", label: "Debit", type: "number" },
  { key: "credit_zar", label: "Credit", type: "number" },
];
const BANK_FIELDS: WorkspaceField[] = [
  ...FIELDS,
  { key: "reconciled", label: "Reconciled", type: "boolean" },
];

function transactionsTable(bank: boolean) {
  return createWorkspaceTable<TransactionRow, Context>({
    id: PREFIX,
    title: "Transactions",
    plural: "entries",
    singular: "entry",
    source: { kind: "rows" },
    defaultSort: "seq",
    getRowId: (row) => row.line_id,
    getRowLabel: (row) => (row.document_number ?? row.journal_number ?? "Entry") + " " + row.entry_date,
    searchPlaceholder: "Search number, party or narration",
    empty: { title: "No entries", description: "No postings on this account in this period." },
    fields: bank ? BANK_FIELDS : FIELDS,
    columns: [
      // The first cell is the row's open button, so it stays plain text.
      { key: "seq", label: "Date", sortable: true, render: (row) => formatDate(row.entry_date) },
      {
        key: "document_type",
        label: "Source",
        sortable: true,
        render: (row) => (
          <>
            <span className="book-muted tx-kind">{sourceLabel(row)}</span>{" "}
            {row.document_number ?? row.journal_number}
          </>
        ),
      },
      {
        key: "memo",
        label: "Description",
        render: (row) => (
          <>
            {row.party && <strong>{row.party} </strong>}
            {row.memo}
            {row.status === "voided" && (
              <>
                {" "}
                <Tag size="sm" type="gray">
                  Voided
                </Tag>
              </>
            )}
          </>
        ),
      },
      {
        key: "debit_zar",
        label: "Debit",
        numeric: true,
        sortable: true,
        render: (row) => amount(row.debit_zar),
      },
      {
        key: "credit_zar",
        label: "Credit",
        numeric: true,
        sortable: true,
        render: (row) => amount(row.credit_zar),
      },
      {
        // The account's balance after the posting: only meaningful in posting order, so not sortable.
        key: "balance_zar",
        label: "Balance",
        numeric: true,
        render: (row, { type }) => <Natural value={row.balance_zar} type={type} />,
      },
      ...(bank
        ? [
            {
              key: "reconciled",
              label: "Reconciled",
              sortable: true,
              render: (row: TransactionRow) => (row.reconciled ? "Yes" : "No"),
            },
          ]
        : []),
    ],
  });
}
export const TransactionsTable = transactionsTable(false);
export const BankTransactionsTable = transactionsTable(true);

/** The rows the table shows for this URL, in its order: what Copy as CSV copies. */
export function matchingTransactions(
  rows: readonly TransactionRow[],
  search: URLSearchParams,
  bank: boolean,
) {
  const query = readWorkspaceQuery(search, "seq", PREFIX);
  return applyWorkspaceQuery(rows, bank ? BANK_FIELDS : FIELDS, query, (row) => row.line_id).matching;
}

export function transactionsCsv(rows: readonly TransactionRow[], bank: boolean) {
  const head = [
    "Date",
    "Number",
    "Source",
    "Party",
    "Narration",
    "Debit",
    "Credit",
    "Balance (debit minus credit)",
  ];
  const body = rows.map((r) => [
    r.entry_date,
    r.document_number ?? r.journal_number ?? "",
    sourceLabel(r),
    r.party ?? "",
    r.memo ?? "",
    r.debit_zar,
    r.credit_zar,
    r.balance_zar,
    ...(bank ? [r.reconciled ? "Yes" : "No"] : []),
  ]);
  return csvText(bank ? [...head, "Reconciled"] : head, body);
}

export function AccountTransactions({
  p,
  account: a,
  activeId,
  view,
}: {
  p: Period;
  account: LedgerAccount;
  activeId: string | null;
  view: (entryId: string) => void;
}) {
  const [copied, setCopied] = useState<string | null>(null);
  const ledger = useQuery({
    queryKey: ["account-ledger", p.identity, a.id, p.range],
    queryFn: () => apiFetch<AccountLedger>("/accounts/" + a.id + "/ledger?" + new URLSearchParams(p.range)),
    enabled: p.valid,
  });
  const data = ledger.data;
  const rows = useMemo(() => data?.items.map((r, seq) => ({ ...r, seq })), [data]);
  const bank = a.is_bank;
  const Table = bank ? BankTransactionsTable : TransactionsTable;

  async function copy() {
    const shown = matchingTransactions(rows ?? [], p.search, bank);
    await navigator.clipboard.writeText(transactionsCsv(shown, bank));
    setCopied(shown.length + (shown.length === 1 ? " entry" : " entries") + " copied as CSV.");
  }
  return (
    <div className="book-stack tx-grid">
      <Table
        context={{ type: a.type }}
        rows={rows}
        loading={ledger.isFetching}
        error={ledger.error}
        onRetry={() => void ledger.refetch()}
        activeId={rows?.find((r) => r.entry_id === activeId)?.line_id ?? null}
        rowOpensDialog
        onRowOpen={(row) => view(row.entry_id)}
        summary={
          data && (
            <dl className="tx-edges">
              <div>
                <dt>Opening balance, {formatDate(data.from_date)}</dt>
                <dd>
                  <Natural value={data.opening_zar} type={a.type} />
                </dd>
              </div>
              <div>
                <dt>Debits</dt>
                <dd>{money(data.debit_zar)}</dd>
              </div>
              <div>
                <dt>Credits</dt>
                <dd>{money(data.credit_zar)}</dd>
              </div>
              <div>
                <dt>Closing balance, {formatDate(data.to_date)}</dt>
                <dd>
                  <Natural value={data.closing_zar} type={a.type} />
                </dd>
              </div>
            </dl>
          )
        }
        headerActions={
          <Button
            kind="ghost"
            size="sm"
            renderIcon={Copy}
            disabled={!rows?.length}
            onClick={() => copy().catch((e) => setCopied(e.message))}
          >
            Copy as CSV
          </Button>
        }
      />
      {copied && <p role="status">{copied}</p>}
      <p className="book-muted">
        Balance is the account&apos;s balance after each entry, counting every entry in the period, so search
        and filters do not change it.
      </p>
    </div>
  );
}
