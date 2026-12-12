import { useQuery } from "@tanstack/react-query";
import { Tag } from "@carbon/react";
import { getTrialBalance } from "@/lib/api";
import { cents } from "@/lib/books-maths";
import type { Period } from "../books/period-bar";
import { Amount } from "./amount";
export function TrialBalance({ p }: { p: Period }) {
  const query = useQuery({
    queryKey: ["reports", "trial-balance", p.identity, p.range.to],
    queryFn: () => getTrialBalance(p.range.to),
  });
  const r = query.data;
  if (!r) return <p>{query.error?.message ?? "Loading trial balance…"}</p>;
  return (
    <div className="book-scroll">
      <table className="book-sheet">
        <thead>
          <tr>
            <th>Code</th>
            <th>Account</th>
            <th>Debit</th>
            <th>Credit</th>
          </tr>
        </thead>
        <tbody>
          {r.lines.map((l) => (
            <tr key={l.code}>
              <th>{l.code}</th>
              <td>
                <a href={p.account(l.code)}>{l.name}</a>
              </td>
              <td>
                <Amount p={p} code={l.code} value={l.debit_zar} />
              </td>
              <td>
                <Amount p={p} code={l.code} value={l.credit_zar} />
              </td>
            </tr>
          ))}
          <tr className="book-total">
            <th colSpan={2}>
              Total{" "}
              {cents(r.total_debit_zar) === cents(r.total_credit_zar) && <Tag type="green">Balanced</Tag>}
            </th>
            <td>
              <Amount p={p} value={r.total_debit_zar} />
            </td>
            <td>
              <Amount p={p} value={r.total_credit_zar} />
            </td>
          </tr>
        </tbody>
      </table>
    </div>
  );
}
