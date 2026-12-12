import { isClearing, sum } from "@/lib/books-maths";
import { useLedger, type Period, type LedgerAccount } from "../books/period-bar";
import { Amount } from "./amount";
const columns = ["opening", "debit", "credit", "movement", "closing"] as const;
function CashTable({ p, rows }: { p: Period; rows: LedgerAccount[] }) {
  return (
    <div className="book-scroll">
      <table className="book-sheet">
        <thead>
          <tr>
            <th>Account</th>
            {["Opening", "In", "Out", "Net", "Closing"].map((t) => (
              <th key={t}>{t}</th>
            ))}
          </tr>
        </thead>
        <tbody>
          {rows.map((a) => (
            <tr key={a.id}>
              <th>
                <a href={p.account(a.code)}>
                  {a.code} {a.name}
                </a>
              </th>
              {columns.map((k) => (
                <td key={k}>
                  <Amount p={p} code={a.code} value={a[k]} />
                </td>
              ))}
            </tr>
          ))}
          <tr className="book-total">
            <th>Total</th>
            {columns.map((k) => (
              <td key={k}>
                <Amount p={p} value={sum(rows.map((a) => a[k]))} />
              </td>
            ))}
          </tr>
        </tbody>
      </table>
    </div>
  );
}
export function Cash({ p }: { p: Period }) {
  const q = useLedger(p);
  if (!q.data) return <p>{q.error?.message ?? "Loading cash balances…"}</p>;
  const rows = q.data.accounts.filter(
    (a) => a.closing !== null && (!a.is_archived || a.active || Number(a.closing)),
  );
  return (
    <div className="book-stack">
      <CashTable p={p} rows={rows.filter((a) => a.is_bank && !isClearing(a.code))} />
      <h3>Clearing accounts (not cash)</h3>
      <CashTable p={p} rows={rows.filter((a) => isClearing(a.code))} />
    </div>
  );
}
