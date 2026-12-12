import { formatDateTime } from "@/lib/dates";
import type { Sources } from "../books/period-bar";
export function History({ events }: { events: Sources["events"] }) {
  return (
    <section>
      <h3>History</h3>
      {events.length ? (
        <div className="book-scroll">
          <table className="book-sheet">
            <thead>
              <tr>
                <th>When</th>
                <th>Action</th>
                <th>Who</th>
                <th>Reason</th>
              </tr>
            </thead>
            <tbody>
              {events.map((e) => (
                <tr key={e.id}>
                  <td>{formatDateTime(e.created_at)}</td>
                  <td>{e.action === "lock" ? "Locked" : "Reopened"}</td>
                  <td>{e.actor}</td>
                  <td>{e.reason ?? "—"}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      ) : (
        <p>No VAT period events yet.</p>
      )}
    </section>
  );
}
