import { useState } from "react";
import { ChevronRight, ChevronDown } from "@carbon/icons-react";
import { formatDate } from "@/lib/dates";
import { formatZarCents as money } from "@/lib/money";
import { isClearing, sum } from "@/lib/books-maths";
import { useAged } from "../statements/aged";
import type { Ledger, Period } from "./period-bar";
const colours = ["#a6c8ff", "#4589ff", "#ff8389", "#da1e28", "#750e13"];
function Age({ p, ar }: { p: Period; ar: boolean }) {
  const q = useAged(p, ar);
  if (!q.data) return <p>{q.error?.message ?? "Loading ageing…"}</p>;
  const buckets = q.data.buckets;
  const over = sum(buckets.slice(2).map((b) => b.amount_zar));
  return (
    <div className="book-age">
      <div className="age-bar">
        {buckets.map((b, i) => (
          <span
            key={b.label}
            title={b.label + " · " + money(b.amount_zar)}
            style={{ background: colours[i], flexGrow: Math.max(Number(b.amount_zar), 0) }}
          />
        ))}
      </div>
      {buckets.map((b, i) => (
        <div className="book-between" key={b.label}>
          <span>
            <i style={{ background: colours[i] }} /> {b.label}
          </span>
          <a href={p.account(ar ? "1200" : "2100")}>{money(b.amount_zar)}</a>
        </div>
      ))}
      <a href={p.href("/statements?tab=" + (ar ? "aged-ar" : "aged-ap"))}>{money(over)} over 30 days</a>
    </div>
  );
}
export function Balances({ p, accounts }: { p: Period; accounts: Ledger["accounts"] }) {
  const [open, setOpen] = useState(false);
  const cash = accounts.filter(
    (a) => a.is_bank && !isClearing(a.code) && a.closing !== null && (!a.is_archived || Number(a.closing)),
  );
  function row(code: string, label: string, ar?: boolean) {
    const a = accounts.find((a) => a.code === code);
    if (!a || a.closing === null) return null;
    const n = Number(a.closing) * (a.type === "liability" ? -1 : 1);
    return (
      <div className="balance-line">
        <a className="book-between" href={p.account(code)}>
          <span>{label}</span>
          <strong>
            {money(n)}
            {n < 0 ? (a.type === "liability" ? " Dr" : " Cr") : ""}
          </strong>
        </a>
        {ar !== undefined && <Age p={p} ar={ar} />}
      </div>
    );
  }
  return (
    <aside className="book-card money-panel">
      <h2>Where the money is</h2>
      <p className="book-muted">Balances at {formatDate(p.range.to)}</p>
      <div className="balance-line">
        <div className="book-between">
          <button className="book-toggle" aria-expanded={open} onClick={() => setOpen(!open)}>
            {open ? <ChevronDown /> : <ChevronRight />}Bank and cash
          </button>
          <a href={p.href("/statements?tab=cash-summary")}>
            <strong>{money(sum(cash.map((a) => a.closing)))}</strong>
          </a>
        </div>
        {open &&
          cash.map((a) => (
            <a className="book-between" key={a.id} href={p.account(a.code)}>
              <span>
                {a.code} {a.name}
              </span>
              {money(a.closing)}
            </a>
          ))}
      </div>
      {row("1200", "Customers owe", true)}
      {row("1300", "Stock at cost")}
      {row("2100", "We owe suppliers", false)}
      {row("2200", "VAT owing")}
      {row("2300", "Customer deposits held")}
    </aside>
  );
}
