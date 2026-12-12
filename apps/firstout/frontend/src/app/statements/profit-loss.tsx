import { formatZarCents as money } from "@/lib/money";
import { Fragment, useState } from "react";
import { ChevronDown, ChevronRight } from "@carbon/icons-react";
import { useQuery } from "@tanstack/react-query";
import { listCategoryMaps } from "@/lib/api";
import { categoryMargins, percent, sum } from "@/lib/books-maths";
import { rangeLabel } from "@/lib/books-period";
import { useLedger, type Period, type Ledger } from "../books/period-bar";
import { Amount, Change } from "./amount";

type Profit = Ledger["profit"];
type Lines = Profit["income"];
export function useCategoryMaps(p: Period) {
  return useQuery({
    queryKey: ["ledger", "categories", p.identity],
    queryFn: listCategoryMaps,
    enabled: p.ready,
  });
}
export function ProfitLoss({ p, compact = false }: { p: Period; compact?: boolean }) {
  const current = useLedger(p),
    comparison = useLedger(p, p.comparison);
  const maps = useCategoryMaps(p);
  const [closed, setClosed] = useState<string[]>(compact ? ["Sales"] : []);
  const error = current.error ?? comparison.error;
  if (error) return <p role="alert">{error.message}</p>;
  if (!current.data || (p.comparison && !comparison.data)) return <p>Loading statement…</p>;
  const now = current.data.profit,
    prev = comparison.data?.profit,
    show = !!prev;
  const sales = Number(now.sales),
    span = show ? 5 : compact ? 3 : 2;
  function row(
    label: string,
    n: number,
    b: number,
    code?: string,
    total = false,
    expand = false,
    margin = false,
  ) {
    const isClosed = closed.includes(label);
    return (
      <tr key={code ?? label} className={total ? "book-total" : expand && !compact ? "book-group" : ""}>
        <th scope="row">
          {expand ? (
            <button
              className="book-toggle"
              aria-expanded={!isClosed}
              onClick={() => setClosed(isClosed ? closed.filter((g) => g !== label) : [...closed, label])}
            >
              {isClosed ? <ChevronRight /> : <ChevronDown />}
              {label}
            </button>
          ) : code ? (
            <a href={p.account(code)}>
              {code} {label}
            </a>
          ) : (
            label
          )}
          {margin && <small className="book-muted"> {percent(n, sales)} margin</small>}
        </th>
        {!expand || compact ? (
          <>
            {compact && (
              <td>
                <div className="book-bar">
                  <i style={{ width: Math.min(100, Math.abs(n / (sales || 1)) * 100) + "%" }} />
                </div>
              </td>
            )}
            <td>
              {!code && compact ? (
                <a className="book-amount" href={p.href("/statements")}>
                  {money(n)}
                </a>
              ) : (
                <Amount p={p} code={code} value={n} />
              )}
            </td>
            {show && (
              <>
                <td>
                  <Amount p={p} code={code} value={b} prior />
                </td>
                <td>
                  <Change now={n} before={b} />
                </td>
                {!compact && <td>{percent(n, sales)}</td>}
              </>
            )}
          </>
        ) : (
          <td colSpan={span - 1} />
        )}
      </tr>
    );
  }
  function group(label: string, list: Lines, before: Lines = []) {
    const all = [...new Set([...list, ...before].map((l) => l.code))].sort();
    const total = sum(list.map((l) => l.amount_zar)),
      prior = sum(before.map((l) => l.amount_zar));
    if (compact && label !== "Sales") return row(label, total, prior);
    return (
      <Fragment key={label}>
        {row(label, total, prior, undefined, false, true)}
        {!closed.includes(label) &&
          all.map((code) => {
            const a = list.find((l) => l.code === code),
              b = before.find((l) => l.code === code);
            return row((a ?? b)!.name, Number(a?.amount_zar ?? 0), Number(b?.amount_zar ?? 0), code);
          })}
        {!compact && row("Total " + label.toLowerCase(), total, prior, undefined, true)}
      </Fragment>
    );
  }
  const categories = categoryMargins(now, maps.data ?? []);
  return (
    <div className="book-scroll">
      <table className="book-sheet">
        <thead>
          <tr>
            <th colSpan={compact ? 2 : 1}>{compact ? "" : "Account"}</th>
            <th>{rangeLabel(p.range)}</th>
            {show && (
              <>
                <th>{rangeLabel(p.comparison!)}</th>
                <th>Change</th>
                {!compact && <th>% of sales</th>}
              </>
            )}
          </tr>
        </thead>
        <tbody>
          {group(compact ? "Sales" : "Income", now.income, prev?.income)}
          {now.cost_of_sales && now.operating_expenses && (
            <>
              {group("Cost of sales", now.cost_of_sales, prev?.cost_of_sales ?? [])}
              {row(
                "Gross profit",
                Number(now.gross_profit),
                Number(prev?.gross_profit),
                undefined,
                true,
                false,
                true,
              )}
              {!compact && (
                <tr>
                  <td colSpan={span}>
                    <h3>Gross profit by category</h3>
                    {maps.error ? (
                      <p role="alert">{maps.error.message}</p>
                    ) : (
                      <table className="book-sheet">
                        <thead>
                          <tr>
                            <th>Category</th>
                            <th>Sales</th>
                            <th>Cost</th>
                            <th>Gross profit</th>
                            <th>Margin</th>
                          </tr>
                        </thead>
                        <tbody>
                          {categories.map((c) => (
                            <tr key={c.id}>
                              <th>{c.category}</th>
                              <td>
                                <Amount p={p} code={c.sales_code} value={c.sales} />
                              </td>
                              <td>
                                <Amount p={p} code={c.cogs_code} value={c.cost} />
                              </td>
                              <td>
                                <Amount p={p} code={c.sales_code} value={c.gross} />
                              </td>
                              <td>{percent(c.gross, c.sales)}</td>
                            </tr>
                          ))}
                        </tbody>
                      </table>
                    )}
                    {categories.length !== (maps.data?.length ?? 0) && (
                      <p>Categories sharing posting accounts cannot be separated.</p>
                    )}
                  </td>
                </tr>
              )}
              {group("Operating expenses", now.operating_expenses, prev?.operating_expenses ?? [])}
              {row("Net profit", Number(now.net_profit), Number(prev?.net_profit), undefined, true)}
            </>
          )}
        </tbody>
      </table>
      {now.net_profit === null && <p>Only sales are shown with your stock cost permissions.</p>}
    </div>
  );
}
