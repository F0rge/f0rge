import { formatDate } from "@/lib/dates";
import { formatZarCents as money } from "@/lib/money";
import { monthAt, monthLabel } from "@/lib/books-period";
import type { Ledger } from "./period-bar";

export function SalesChart({ months, end }: { months: Ledger["months"]; end: string }) {
  const profit = months[0]?.net_profit !== null;
  const values = months.flatMap((m) => [Number(m.sales), Number(m.net_profit)]);
  const max = Math.max(1, ...values),
    min = Math.min(0, ...values);
  const step = 10 ** Math.floor(Math.log10((max - min) / 4));
  const unit = Math.ceil((max - min) / (4 * step)) * step;
  const low = Math.floor(min / unit),
    high = Math.ceil(max / unit);
  const label = (n: number) =>
    "R " +
    (Math.abs(n) >= 1000000
      ? Number((n / 1000000).toFixed(2)) + "m"
      : Math.abs(n) >= 1000
        ? n / 1000 + "k"
        : n);
  const y = (n: number) => 30 + ((high - n / unit) * 165) / (high - low);
  const partial = end !== monthAt(end, 1, 0);
  const legend = profit ? "Sales and net profit" : "Sales";
  return (
    <section className="book-card book-stack">
      <div className="book-between">
        <h2>{legend} by month</h2>
        <div className="book-row">
          <span>
            <i style={{ background: "#6929c4" }} /> Sales
          </span>
          {profit && (
            <span>
              <i style={{ background: "#1192e8" }} /> Net profit
            </span>
          )}
        </div>
      </div>
      <div className="book-scroll">
        <svg
          className="sales-chart"
          viewBox="0 0 640 225"
          role="img"
          aria-label={
            legend +
            " through " +
            formatDate(end) +
            ". " +
            months
              .map(
                (m) =>
                  monthLabel(m.month, true) +
                  ": " +
                  money(m.sales) +
                  (profit ? ", " + money(m.net_profit) : ""),
              )
              .join(". ")
          }
        >
          {Array.from({ length: high - low + 1 }, (_, i) => (i + low) * unit).map((n) => (
            <g key={n}>
              <text x="74" textAnchor="end" y={y(n) + 4}>
                {label(n)}
              </text>
              <line x1="80" x2="635" y1={y(n)} y2={y(n)} stroke={n === 0 ? "#8d8d8d" : "#e0e0e0"} />
            </g>
          ))}
          {months.map((m, i) => {
            const x = 102 + i * 46;
            return (
              <g key={m.month}>
                <text x={x} y="216" textAnchor="middle">
                  {monthLabel(m.month, true).slice(0, 3)}
                </text>
                {i === 11 && partial && (
                  <text x="636" y="16" textAnchor="end">
                    to {formatDate(end).slice(0, -5)}
                  </text>
                )}
                {[m.sales, m.net_profit].map(
                  (n, j) =>
                    n !== null && (
                      <rect
                        key={j}
                        x={x + (j ? 1 : profit ? -16 : -8)}
                        width="15"
                        y={Math.min(y(0), y(Number(n)))}
                        height={Math.abs(y(Number(n)) - y(0))}
                        fill={j ? "#1192e8" : "#6929c4"}
                        opacity={i === 11 && partial ? 0.65 : 1}
                      >
                        <title>
                          {monthLabel(m.month)} · {j ? "Net profit" : "Sales"} {money(n)}
                        </title>
                      </rect>
                    ),
                )}
              </g>
            );
          })}
        </svg>
      </div>
    </section>
  );
}
