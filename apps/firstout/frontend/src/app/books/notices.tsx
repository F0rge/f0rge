import { Button } from "@carbon/react";
import { useState } from "react";
import { formatDate } from "@/lib/dates";
import { formatZarCents as money } from "@/lib/money";
import { monthLabel, monthRange, comparisonRange } from "@/lib/books-period";
import { categoryMargins, percent } from "@/lib/books-maths";
import { usePendingVat, vatNotices } from "@/lib/vat-late";
import { useCategoryMaps } from "../statements/profit-loss";
import { useLedger, usePreLock, type Ledger, type Period } from "./period-bar";
export function Notices({ p, data }: { p: Period; data: Ledger }) {
  const [hidden, setHidden] = useState<string[]>([]);
  const previousMonth = monthRange(p.range.to, -1);
  const late = usePreLock(p, previousMonth);
  const current = { from: monthRange(p.range.to).from, to: p.range.to };
  const prev = comparisonRange(current, "month", "previous")!;
  const maps = useCategoryMaps(p);
  const thisMonth = useLedger(p, current, data.profit.net_profit !== null);
  const lastMonth = useLedger(p, prev, data.profit.net_profit !== null);
  const pending = usePendingVat(p.identity);
  const notices = vatNotices(pending.data ?? []);
  for (const a of data.accounts) {
    if (a.clearing_since)
      notices.push({
        text: `${a.code} ${a.name} has been non-zero since ${formatDate(a.clearing_since)}. Current balance ${money(a.closing)}.`,
        href: p.account(a.code),
      });
  }
  if (thisMonth.data && lastMonth.data && maps.data) {
    const prior = categoryMargins(lastMonth.data.profit, maps.data);
    for (const c of categoryMargins(thisMonth.data.profit, maps.data)) {
      const b = prior.find((m) => m.id === c.id);
      if (c.margin !== null && b?.margin != null && Math.abs(c.margin - b.margin) >= 0.1)
        notices.push({
          text: `${c.category} margin is ${percent(c.gross, c.sales)} in ${monthLabel(current.from)} against ${percent(b.gross, b.sales)} in the previous period.`,
          href: p.account(c.sales_code, current),
        });
    }
  }
  if (late.data?.late_count)
    notices.push({
      text: `${late.data.late_count} journal entries were posted into ${monthLabel(previousMonth.from)} after the month ended.`,
      href: p.href("/ledger?record=" + late.data.late_journals[0], previousMonth),
    });
  const fallback = data.profit.income.find((l) => l.code === "4000");
  if (fallback && Number(fallback.amount_zar) !== 0)
    notices.push({
      text: money(fallback.amount_zar) + " went to 4000 Sales (unmapped).",
      href: p.account("4000"),
    });
  const visible = notices.filter((n) => !hidden.includes(n.text));
  if (!visible.length && !pending.error) return null;
  return (
    <section className="book-card">
      <h2>Worth a look</h2>
      {pending.error && <p role="alert">Could not check for late VAT items. {pending.error.message}</p>}
      {visible.map((n) => (
        <div key={n.text} className="book-between balance-line">
          <a href={n.href}>{n.text}</a>
          <Button kind="ghost" size="sm" onClick={() => setHidden([...hidden, n.text])}>
            Dismiss
          </Button>
        </div>
      ))}
    </section>
  );
}
