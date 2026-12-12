import { Button, InlineNotification, Modal, Tag } from "@carbon/react";
import { useQuery } from "@tanstack/react-query";
import {
  apiFetch,
  canMutateBooks,
  getJournal,
  getBill,
  getInvoice,
  listBooksEvents,
  type CreditNote,
  type Journal,
  type JournalListItem,
} from "@/lib/api";
import { useAuth } from "@/lib/auth";
import { formatDate, formatDateTime } from "@/lib/dates";
import { formatZarCents as money } from "@/lib/money";
import { CreditNotesTable } from "../credit-notes/table";
import type { Period } from "../books/period-bar";

function Source({ p, entry }: { p: Period; entry: Journal }) {
  const id = entry.document_id;
  const source = useQuery({
    queryKey: ["journal-source", p.identity, entry.document_type, id],
    queryFn: async () => {
      switch (entry.document_type) {
        case "invoice": {
          const item = await getInvoice(id);
          return {
            label: "invoice",
            href: "/invoices/" + id,
            details: item.invoice_number + " · " + item.customer_name,
          };
        }
        case "bill": {
          const item = await getBill(id);
          return {
            label: "bill",
            href: "/bills/" + id,
            details: item.bill_number + " · " + item.supplier_name,
          };
        }
        case "credit_note": {
          const item = await apiFetch<CreditNote>("/credit-notes/" + id);
          return {
            label: "credit note",
            href: "/credit-notes?" + CreditNotesTable.search("", { q: item.credit_note_number }),
            details: item.credit_note_number + " · " + item.invoice_number,
          };
        }
        case "payment":
          return {
            label: "payment",
            href: p.href(
              "/payments?record=" +
                id +
                "&lifecycle=all&q=" +
                encodeURIComponent(entry.memo?.match(/PAY-\d+/)?.[0] ?? ""),
            ),
            details: entry.memo,
          };
        case "stock_adjustment":
          return { label: "stock adjustments", href: "/adjustments", details: entry.memo };
        default:
          return null;
      }
    },
  });
  return (
    <section>
      <h3>Source document</h3>
      {source.data ? (
        <>
          <p>{source.data.details}</p>
          <Button size="sm" kind="ghost" href={source.data.href}>
            Open {source.data.label}
          </Button>
        </>
      ) : source.error ? (
        <p>{source.error.message}</p>
      ) : (
        <p>{source.isPending ? "Loading source…" : "No linked document."}</p>
      )}
    </section>
  );
}
function Entry({
  p,
  entry: e,
  post,
  reverse,
}: {
  p: Period;
  entry: Journal;
  post: Props["post"];
  reverse: Props["reverse"];
}) {
  const { user } = useAuth();
  const type = e.document_type === "manual" ? "journal" : e.document_type;
  const manual = type === "journal";
  const documentId = manual ? e.id : e.document_id;
  const events = useQuery({
    queryKey: ["books-events", { documentType: type, documentId }],
    queryFn: () => listBooksEvents(type as "journal" | "bill" | "invoice" | "payment", documentId),
    enabled: ["journal", "invoice", "bill", "payment"].includes(type),
  });
  const event =
    events.data?.find((item) => item.action === "posted") ??
    (!manual ? events.data?.find((item) => item.action === "created") : undefined);
  return (
    <div className="book-stack">
      {p.search.get("success") === e.id && (
        <InlineNotification
          kind="success"
          title={e.status === "draft" ? "Draft saved" : e.journal_number + " posted"}
          hideCloseButton
          lowContrast
        />
      )}
      <div>
        {formatDate(e.entry_date)}{" "}
        <Tag type={e.status === "posted" ? "green" : e.status === "draft" ? "blue" : "gray"}>
          {e.status[0].toUpperCase() + e.status.slice(1)}
        </Tag>
      </div>
      <p>{e.memo}</p>
      <p>Source · {e.source ?? e.document_type.replaceAll("_", " ")}</p>
      {e.reverses_id && (
        <p>
          Reverses{" "}
          <a href={p.href("/ledger?view=journals&record=" + e.reverses_id)}>
            {e.reverses_number ?? "the voided journal"}
          </a>
          . A reversal cannot itself be reversed; to bring that journal back, copy it to a new journal.
        </p>
      )}
      {e.status !== "draft" && (
        <p>
          {event
            ? "Posted by " + (event.actor_email ?? "system") + ", " + formatDateTime(event.created_at)
            : "Recorded " + formatDateTime(e.created_at) + " · Poster not recorded"}
        </p>
      )}
      <div className="book-scroll">
        <table className="book-sheet">
          <thead>
            <tr>
              <th>Account</th>
              <th>Debit</th>
              <th>Credit</th>
            </tr>
          </thead>
          <tbody>
            {e.lines.map((l) => (
              <tr key={l.id}>
                <td>
                  <a href={p.account(l.account_code) + "&entry=" + e.id}>
                    {l.account_code} {l.account_name}
                  </a>
                </td>
                <td>{Number(l.debit_zar) ? money(l.debit_zar) : "—"}</td>
                <td>{Number(l.credit_zar) ? money(l.credit_zar) : "—"}</td>
              </tr>
            ))}
            <tr className="book-total">
              <th>Total</th>
              <td>{money(e.debit_total_zar)}</td>
              <td>{money(e.credit_total_zar)}</td>
            </tr>
          </tbody>
        </table>
      </div>
      {!manual && <Source p={p} entry={e} />}
      <section>
        <h3>History</h3>
        {events.error ? (
          <p>{events.error.message}</p>
        ) : events.data?.length ? (
          events.data.map((item) => (
            <p key={item.id}>
              {formatDateTime(item.created_at)} · {item.actor_email ?? "System"} {item.action} the {type}.{" "}
              {item.note}
            </p>
          ))
        ) : (
          <p>Created {formatDateTime(e.created_at)}</p>
        )}
      </section>
      {manual && canMutateBooks(user) && (
        <div className="book-row">
          {e.status === "draft" && <Button onClick={(ev) => post(e, ev.currentTarget)}>Post journal</Button>}
          {e.status === "draft" && (
            <Button kind="tertiary" href={p.href("/ledger/journals/" + e.id)}>
              Edit draft
            </Button>
          )}
          {e.status === "posted" && !e.reverses_id && (
            <Button kind="danger--tertiary" onClick={() => reverse(e)}>
              Reverse…
            </Button>
          )}
          <Button kind="secondary" href={p.href("/ledger/journals/new?copy=" + e.id)}>
            Copy to a new journal
          </Button>
        </div>
      )}
    </div>
  );
}
type Props = {
  p: Period;
  id: string;
  post: (entry: JournalListItem, launcher: HTMLElement) => void;
  reverse: (entry: JournalListItem) => void;
  close: () => void;
};
export function EntryPanel({ p, id, post, reverse, close }: Props) {
  const query = useQuery({ queryKey: ["journal", p.identity, id], queryFn: () => getJournal(id) });
  const entry = query.data;
  return (
    <Modal
      open
      passiveModal
      className="book-entry"
      modalHeading={entry?.journal_number ?? entry?.memo ?? "Journal details"}
      onRequestClose={close}
    >
      {entry ? (
        <Entry p={p} entry={entry} post={post} reverse={reverse} />
      ) : (
        <p>{query.error?.message ?? "Loading entry…"}</p>
      )}
    </Modal>
  );
}
