import { Fragment } from "react";
import { useQuery } from "@tanstack/react-query";
import { Checkmark } from "@carbon/icons-react";
import { getBalanceSheet } from "@/lib/api";
import { formatDate } from "@/lib/dates";
import { formatZarCents as money } from "@/lib/money";
import { cents } from "@/lib/books-maths";
import type { Period } from "../books/period-bar";
import { Amount, Change } from "./amount";

export function BalanceSheet({ p }: { p: Period }) {
  const current = useQuery({
    queryKey: ["reports", "balance-sheet", p.identity, p.range.to],
    queryFn: () => getBalanceSheet(p.range.to),
  });
  const prior = useQuery({
    queryKey: ["reports", "balance-sheet", p.identity, p.comparison?.to],
    queryFn: () => getBalanceSheet(p.comparison!.to),
    enabled: !!p.comparison,
  });
  if (current.error || prior.error) return <p role="alert">{(current.error ?? prior.error)?.message}</p>;
  const a = current.data,
    b = prior.data;
  if (!a || (p.comparison && !b)) return <p>Loading balance sheet…</p>;
  function row(label: string, value: string, before?: string, code?: string, hint?: "Dr" | "Cr") {
    return (
      <tr key={code ?? label} className={code ? "" : "book-total"}>
        <th>
          {code ? (
            <a href={p.account(code)}>
              {code} {label}
            </a>
          ) : (
            label
          )}
        </th>
        <td>
          <Amount p={p} value={value} code={code} hint={hint} />
        </td>
        {b && (
          <>
            <td>
              <Amount p={p} value={before ?? "0"} code={code} prior hint={hint} />
            </td>
            <td>
              <Change now={Number(value)} before={Number(before ?? 0)} />
            </td>
          </>
        )}
      </tr>
    );
  }
  // Income less expenses: never closed into an equity account, so worked out to the date.
  function profit(
    label: string,
    key: "profit_this_year_zar" | "profit_earlier_years_zar",
    href?: string | null,
  ) {
    const now = a![key],
      before = b?.[key];
    return (
      <tr key={key}>
        <th>{href ? <a href={href}>{label}</a> : label}</th>
        <td>{money(now)}</td>
        {b && (
          <>
            <td>{money(before ?? "0")}</td>
            <td>
              <Change now={Number(now)} before={Number(before ?? 0)} />
            </td>
          </>
        )}
      </tr>
    );
  }
  return (
    <div className="book-stack">
      <div className="book-scroll">
        <table className="book-sheet">
          <thead>
            <tr>
              <th>Account</th>
              <th>{formatDate(a.as_of)}</th>
              {b && (
                <>
                  <th>{formatDate(b.as_of)}</th>
                  <th>Change</th>
                </>
              )}
            </tr>
          </thead>
          <tbody>
            {(["assets", "liabilities"] as const).map((k) => (
              <Fragment key={k}>
                <tr className="book-group">
                  <th colSpan={b ? 4 : 2}>{k === "assets" ? "Assets" : "Liabilities"}</th>
                </tr>
                {[...new Set([...a[k], ...(b?.[k] ?? [])].map((l) => l.code))].sort().map((code) => {
                  const now = a[k].find((l) => l.code === code),
                    prior = b?.[k].find((l) => l.code === code);
                  return row(
                    (now ?? prior)!.name,
                    now?.balance_zar ?? "0",
                    prior?.balance_zar,
                    code,
                    k === "assets" ? "Cr" : "Dr",
                  );
                })}
                {row("Total " + k, a[`total_${k}_zar`], b?.[`total_${k}_zar`])}
              </Fragment>
            ))}
            <tr className="book-group">
              <th colSpan={b ? 4 : 2}>Equity</th>
            </tr>
            {[...new Set([...a.equity, ...(b?.equity ?? [])].map((l) => l.code))].sort().map((code) => {
              const now = a.equity.find((l) => l.code === code),
                prior = b?.equity.find((l) => l.code === code);
              return row((now ?? prior)!.name, now?.balance_zar ?? "0", prior?.balance_zar, code, "Dr");
            })}
            {profit(
              "Profit this financial year",
              "profit_this_year_zar",
              a.financial_year_start &&
                p.href("/statements?tab=profit-loss", { from: a.financial_year_start, to: a.as_of }),
            )}
            {profit("Profit from earlier years", "profit_earlier_years_zar")}
            {row("Total equity", a.equity_zar, b?.equity_zar)}
          </tbody>
        </table>
      </div>
      {a.financial_year_start && (
        <p className="book-muted">
          Financial year from {formatDate(a.financial_year_start)}. Profit is worked out from income and
          expenses; no year-end close moves it into an equity account.
        </p>
      )}
      <strong>
        {cents(a.total_assets_zar) === cents(a.total_liabilities_zar) + cents(a.equity_zar) && (
          <Checkmark aria-label="Balanced" />
        )}{" "}
        Assets {money(a.total_assets_zar)} = Liabilities {money(a.total_liabilities_zar)} + Equity{" "}
        {money(a.equity_zar)}
      </strong>
    </div>
  );
}
