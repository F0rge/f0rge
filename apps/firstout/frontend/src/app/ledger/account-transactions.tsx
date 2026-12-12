import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { Button, InlineNotification, MultiSelect, Pagination, Search, Tag } from "@carbon/react";
import { Copy } from "@carbon/icons-react";
import { apiFetch, type JournalDocumentType } from "@/lib/api";
import { cents } from "@/lib/books-maths";
import { csvText } from "@/lib/csv";
import { formatDate } from "@/lib/dates";
import { formatZarCents as money } from "@/lib/money";
import type { components } from "@/lib/generated/api-schema";
import type { Period, LedgerAccount } from "../books/period-bar";
import { DOCUMENT_TYPES } from "./journals-table";
import { Natural } from "./natural";

type AccountLedger = components["schemas"]["AccountLedger"];
type Row = AccountLedger["items"][number];
const SOURCES = Object.keys(DOCUMENT_TYPES) as JournalDocumentType[];

function ledgerPath(
  id: string,
  range: Period["range"],
  q: string,
  sources: string[],
  limit: number,
  offset: number,
) {
  const params = new URLSearchParams({
    ...range,
    limit: String(limit),
    offset: String(offset),
  });
  if (q.trim()) params.set("q", q.trim());
  sources.forEach((s) => params.append("source", s));
  return "/accounts/" + id + "/ledger?" + params;
}
const amount = (n: string) => (Number(n) ? money(n) : "");
const sourceLabel = (r: Row) =>
  r.source === "void"
    ? "Reversal"
    : r.source === "import:simplepay"
      ? "Payroll"
      : DOCUMENT_TYPES[r.document_type];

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
  const [q, setQ] = useState("");
  const [sources, setSources] = useState<JournalDocumentType[]>(SOURCES);
  const [page, setPage] = useState(1);
  const [size, setSize] = useState(25);
  const [copied, setCopied] = useState<string | null>(null);
  const filter = sources.length === SOURCES.length ? [] : sources;
  const ledger = useQuery({
    queryKey: ["account-ledger", p.identity, a.id, p.range, q.trim(), filter, page, size],
    queryFn: () => apiFetch<AccountLedger>(ledgerPath(a.id, p.range, q, filter, size, (page - 1) * size)),
    enabled: p.valid && sources.length > 0,
    placeholderData: (previous) => previous,
  });
  const data = ledger.data;
  const filtered = !!q.trim() || filter.length > 0;
  const rows = sources.length ? (data?.items ?? []) : [];
  const total = sources.length ? (data?.total ?? 0) : 0;
  const last = page * size >= total;
  const bank = a.is_bank;

  async function copy() {
    const all: Row[] = [];
    for (let offset = 0; offset < total; offset += 100)
      all.push(...(await apiFetch<AccountLedger>(ledgerPath(a.id, p.range, q, filter, 100, offset))).items);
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
    const body = all.map((r) => [
      r.entry_date,
      r.document_number ?? r.journal_number ?? "",
      sourceLabel(r),
      r.party ?? "",
      r.memo ?? "",
      r.debit_zar,
      r.credit_zar,
      r.balance_zar,
    ]);
    if (bank) {
      head.push("Reconciled");
      all.forEach((r, i) => body[i].push(r.reconciled ? "Yes" : "No"));
    }
    await navigator.clipboard.writeText(csvText(head, body));
    setCopied(all.length + (all.length === 1 ? " entry" : " entries") + " copied as CSV.");
  }

  const edge = (date: string, label: string, balance: string | undefined, debit = "", credit = "") => (
    <tr className="tx-edge">
      <td>{formatDate(date)}</td>
      <td />
      <td>{label}</td>
      <td>{debit}</td>
      <td>{credit}</td>
      <td>{balance === undefined ? "" : <Natural value={balance} type={a.type} />}</td>
      {bank && <td />}
    </tr>
  );
  // The balance column is the account's own balance, so the row before the first one shown is exact.
  const first = rows[0];
  const before =
    page > 1 && first
      ? String((cents(first.balance_zar) - cents(first.debit_zar) + cents(first.credit_zar)) / 100)
      : data?.opening_zar;
  return (
    <div className="book-stack">
      <div className="book-row tx-toolbar">
        <Search
          size="md"
          labelText="Search entries"
          placeholder="Search number, party or narration"
          value={q}
          onChange={(e) => {
            setQ(e.target.value);
            setPage(1);
          }}
          onClear={() => setQ("")}
        />
        <MultiSelect<JournalDocumentType>
          id={"tx-sources-" + a.id}
          titleText="Source"
          label={
            sources.length === SOURCES.length
              ? "All sources"
              : sources.length === 1
                ? DOCUMENT_TYPES[sources[0]]
                : sources.length + " sources"
          }
          items={SOURCES}
          itemToString={(s) => (s ? DOCUMENT_TYPES[s] : "")}
          selectedItems={sources}
          onChange={({ selectedItems }) => {
            setSources(selectedItems ?? []);
            setPage(1);
          }}
        />
        <Button
          kind="ghost"
          renderIcon={Copy}
          disabled={!total}
          onClick={() => copy().catch((e) => setCopied(e.message))}
        >
          Copy as CSV
        </Button>
      </div>
      {copied && <p role="status">{copied}</p>}
      {filtered && (
        <p className="book-muted">
          Showing {total} matching {total === 1 ? "entry" : "entries"}. Balances are the account&apos;s
          balance after each entry, counting every entry in the period.
        </p>
      )}
      {ledger.error && (
        <InlineNotification
          kind="error"
          title="Could not load transactions"
          subtitle={ledger.error.message}
          hideCloseButton
        />
      )}
      <div className="book-scroll" tabIndex={0} aria-label={"Transactions on " + a.code + " " + a.name}>
        <table className="book-sheet tx">
          <thead>
            <tr>
              <th scope="col">Date</th>
              <th scope="col">Source</th>
              <th scope="col">Description</th>
              <th scope="col">Debit</th>
              <th scope="col">Credit</th>
              <th scope="col">Balance</th>
              {bank && <th scope="col">Reconciled</th>}
            </tr>
          </thead>
          <tbody>
            {data && edge(data.from_date, page > 1 ? "Brought forward" : "Opening balance", before)}
            {rows.map((r) => (
              <tr key={r.line_id} className={r.entry_id === activeId ? "is-active" : undefined}>
                <td>{formatDate(r.entry_date)}</td>
                <td>
                  <button
                    type="button"
                    className="tx-source"
                    id={"tx-entry-" + r.line_id}
                    onClick={() => view(r.entry_id)}
                    aria-label={
                      "Open " + sourceLabel(r) + " " + (r.document_number ?? r.journal_number ?? "")
                    }
                  >
                    <span className="book-muted">{sourceLabel(r)}</span>{" "}
                    {r.document_number ?? r.journal_number}
                  </button>
                </td>
                <td>
                  {r.party && <strong>{r.party} </strong>}
                  {r.memo}
                  {r.status === "voided" && (
                    <>
                      {" "}
                      <Tag size="sm" type="gray">
                        Voided
                      </Tag>
                    </>
                  )}
                </td>
                <td>{amount(r.debit_zar)}</td>
                <td>{amount(r.credit_zar)}</td>
                <td>
                  <Natural value={r.balance_zar} type={a.type} />
                </td>
                {bank && <td>{r.reconciled ? "Reconciled" : "Not yet"}</td>}
              </tr>
            ))}
            {data && !rows.length && (
              <tr>
                <td colSpan={bank ? 7 : 6}>
                  {filtered || !sources.length
                    ? "No entries match these filters."
                    : "No entries in this period."}
                </td>
              </tr>
            )}
            {data &&
              (last && !filtered
                ? edge(
                    data.to_date,
                    "Closing balance",
                    data.closing_zar,
                    money(data.debit_zar),
                    money(data.credit_zar),
                  )
                : edge(
                    data.to_date,
                    last ? "Balance after the last entry shown" : "Carried forward",
                    rows.at(-1)?.balance_zar,
                  ))}
          </tbody>
        </table>
      </div>
      <Pagination
        page={page}
        pageSize={size}
        pageSizes={[10, 25, 50, 100]}
        totalItems={total}
        itemsPerPageText="Entries per page:"
        onChange={({ page: next, pageSize }) => {
          setPage(pageSize !== size ? 1 : next);
          setSize(pageSize);
        }}
      />
    </div>
  );
}
