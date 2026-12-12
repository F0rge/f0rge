import { formatDateTime } from "@/lib/dates";
import type { BooksPeriodDetail } from "@/lib/api";
import type { Sources } from "../books/period-bar";

export function History({
  events,
  emptyText = "No VAT period events yet.",
}: {
  events: Sources["events"] | BooksPeriodDetail["events"];
  emptyText?: string;
}) {
  return (
    <section>
      <h3>History</h3>
      {events.length ? (
        <div className="book-scroll">
          <table className="book-sheet">
            <thead>
              <tr>
                <th scope="col">When</th>
                <th scope="col">What</th>
                <th scope="col">Who</th>
                <th scope="col">Reason</th>
              </tr>
            </thead>
            <tbody>
              {events.map((e) => (
                <tr key={e.id}>
                  <td>{formatDateTime(e.created_at)}</td>
                  <td>{e.action === "lock" ? "Locked" : "Reopened"}</td>
                  <td>{e.actor ?? "—"}</td>
                  <td>{e.reason ?? "—"}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      ) : (
        <p>{emptyText}</p>
      )}
    </section>
  );
}
