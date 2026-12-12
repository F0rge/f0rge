import { Fragment, useMemo, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { Button } from "@carbon/react";
import { ChevronRight, ChevronDown } from "@carbon/icons-react";
import { getAgedAr, getAgedAp, type AgedLine } from "@/lib/api";
import { sum } from "@/lib/books-maths";
import { formatZarCents as money } from "@/lib/money";
import { formatDate } from "@/lib/dates";
import { AgedReceivablesTable, AgedPayablesTable } from "../reports/report-tables";
import type { Period } from "../books/period-bar";
import { Amount } from "./amount";

const keys = ["current", "1-30", "31-60", "61-90", "90+"];
export function useAged(p: Period, receivable: boolean) {
  return useQuery({
    queryKey: ["reports", receivable ? "aged-ar" : "aged-ap", { onDate: p.range.to }, p.identity],
    queryFn: () => (receivable ? getAgedAr(p.range.to) : getAgedAp(p.range.to)),
    enabled: p.ready,
  });
}
function Contact({ lines, p, ar }: { lines: AgedLine[]; p: Period; ar: boolean }) {
  const [open, setOpen] = useState(false),
    [notice, setNotice] = useState("");
  const name = lines[0].contact_name,
    code = ar ? "1200" : "2100";
  const total = sum(lines.map((l) => l.balance_zar));
  async function copy() {
    const text = [
      name,
      ...lines.map((l) => [l.document_number, formatDate(l.issue_date), money(l.balance_zar)].join(" · ")),
      "Total " + money(total),
    ].join("\n");
    try {
      await navigator.clipboard.writeText(text);
      setNotice("Copied");
    } catch {
      setNotice("Could not copy");
    }
  }
  return (
    <Fragment>
      <tr>
        <th>
          <button className="book-toggle" aria-expanded={open} onClick={() => setOpen(!open)}>
            {open ? <ChevronDown /> : <ChevronRight />}
            {name}
          </button>
        </th>
        {keys.map((k) => (
          <td key={k}>
            <Amount
              p={p}
              code={code}
              value={sum(lines.filter((l) => l.bucket === k).map((l) => l.balance_zar))}
            />
          </td>
        ))}
        <td>
          {total < 0 ? "In credit " : ""}
          <Amount p={p} code={code} value={Math.abs(total)} />
        </td>
      </tr>
      {open && (
        <tr>
          <td colSpan={7}>
            <div className="book-stack">
              {lines.map((l) => (
                <div key={l.document_id} className="book-between">
                  <a href={(ar ? "/invoices/" : "/bills/") + l.document_id}>
                    {l.document_number} · {formatDate(l.issue_date)}
                  </a>
                  <span>
                    {l.days_outstanding} days · <Amount p={p} code={code} value={l.balance_zar} />
                  </span>
                </div>
              ))}
              <div>
                <Button kind="ghost" size="sm" onClick={() => void copy()}>
                  Copy statement
                </Button>{" "}
                <span role="status">{notice}</span>
              </div>
            </div>
          </td>
        </tr>
      )}
    </Fragment>
  );
}
export function Aged({ p, ar }: { p: Period; ar: boolean }) {
  const query = useAged(p, ar),
    r = query.data;
  const Table = ar ? AgedReceivablesTable : AgedPayablesTable;
  const accountHref = p.account(ar ? "1200" : "2100");
  const rows = useMemo(() => r?.lines.map((l) => ({ ...l, accountHref })), [r, accountHref]);
  const groups = new Map<string, AgedLine[]>();
  for (const line of r?.lines ?? []) {
    const group = groups.get(line.contact_id) ?? [];
    group.push(line);
    groups.set(line.contact_id, group);
  }
  return (
    <div className="book-stack">
      <p>Ages today&apos;s balances. It is not a picture of a past date.</p>
      {r && (
        <>
          <strong>
            {Number(r.total_zar) < 0 ? "Customers in credit" : "Total outstanding"}:{" "}
            <Amount p={p} code={ar ? "1200" : "2100"} value={Math.abs(Number(r.total_zar))} />
          </strong>
          <div className="book-figures">
            {r.buckets.map((b) => (
              <div key={b.label}>
                {b.label}
                <strong>
                  <Amount p={p} code={ar ? "1200" : "2100"} value={b.amount_zar} />
                </strong>
              </div>
            ))}
          </div>
          <div className="book-scroll">
            <table className="book-sheet">
              <thead>
                <tr>
                  <th>{ar ? "Customer" : "Supplier"}</th>
                  {["Current", "1–30", "31–60", "61–90", "90+", "Total"].map((k) => (
                    <th key={k}>{k}</th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {[...groups].map(([key, lines]) => (
                  <Contact key={key} lines={lines} ar={ar} p={p} />
                ))}
              </tbody>
            </table>
          </div>
        </>
      )}
      <Table
        context={r?.lines}
        rows={rows}
        loading={query.isFetching}
        error={query.error}
        onRetry={() => void query.refetch()}
      />
    </div>
  );
}
