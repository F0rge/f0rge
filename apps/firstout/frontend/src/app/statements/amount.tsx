import { ArrowDown, ArrowUp } from "@carbon/icons-react";
import { formatZarCents as money } from "@/lib/money";
import { change } from "@/lib/books-maths";
import type { Period } from "../books/period-bar";

export function Amount({
  p,
  code,
  value,
  prior = false,
  hint,
}: {
  p: Period;
  code?: string;
  value: string | number | null;
  prior?: boolean;
  hint?: "Cr" | "Dr";
}) {
  if (value === null) return <>—</>;
  const range = prior ? (p.comparison ?? undefined) : undefined;
  return (
    <a className="book-amount" href={code ? p.account(code, range) : p.href("/ledger", range)}>
      {money(value)}
      {hint && Number(value) < 0 && (
        <small title={hint === "Cr" ? "Credit balance" : "Debit balance"}> {hint}</small>
      )}
    </a>
  );
}
export function Change({ now, before }: { now: number; before: number }) {
  const c = change(now, before);
  return (
    <span className="book-change">
      {c.diff !== 0 && (c.diff > 0 ? <ArrowUp aria-label="Up" /> : <ArrowDown aria-label="Down" />)}{" "}
      {money(Math.abs(c.diff))} <small>{c.percent}</small>
    </span>
  );
}
