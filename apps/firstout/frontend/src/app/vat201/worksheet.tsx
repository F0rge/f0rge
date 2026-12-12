import { Fragment, useState, type ClipboardEvent } from "react";
import { Button, Checkbox, InlineNotification, Tag, TextInput } from "@carbon/react";
import { ChevronRight, ChevronDown } from "@carbon/icons-react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useActionConfirmation } from "@/hooks/use-action-confirmation";
import { currentForWrite, getCurrentQueryData } from "@/lib/query-client";
import { useAuth } from "@/lib/auth";
import {
  can,
  canMutateBooks,
  apiFetch,
  downloadVat201PeriodCsv,
  downloadVat201PeriodPdf,
  getVat201Period,
  lockVat201Period,
  formatZarAmount,
  type Vat201Period,
  type Vat201Draft,
} from "@/lib/api";
import { monthLabel, rangeLabel } from "@/lib/books-period";
import { sourceLabel, usePendingVat, type LateItemsList } from "@/lib/vat-late";
import { formatDate } from "@/lib/dates";
import { formatZarCents } from "@/lib/money";
import type { Sources, Period } from "../books/period-bar";
import { Reopen, usePeriodChange } from "./controls";
import { CreditNotesTable } from "../credit-notes/table";
import { History } from "./history";
import { Entries, Purchases, Reconciliation } from "./reconciliation";
const SALES_FIELDS = new Set(["1", "2", "4", "12", "18"]);
const TOTAL_FIELDS = new Set(["13", "19", "20"]);

function belongsToField(document: Sources["documents"][number], field: string) {
  return document.supply_field === field || document.tax_field === field;
}

function copyFigures(draft: Vat201Draft) {
  return [
    ...(draft.field_note ? [draft.field_note] : []),
    "SARS field\tDescription\tAmount (ZAR)\tNote",
    ...draft.fields.map(({ number, label, amount, note }) =>
      [number, label, amount, note].join("\t"),
    ),
  ].join("\n");
}

/** Copy the full field as a plain decimal without display formatting. */
function draftAmount(value: string) {
  return {
    value: formatZarAmount(value),
    onCopy(event: ClipboardEvent<HTMLInputElement>) {
      const field = event.currentTarget;
      if (field.selectionStart !== 0 || field.selectionEnd !== field.value.length) return;
      event.clipboardData.setData("text/plain", value);
      event.preventDefault();
    },
  };
}
function Documents({ documents, legacy = false }: { documents: Sources["documents"]; legacy?: boolean }) {
  return (
    <div className="book-stack">
      {legacy && (
        <p>
          These are the live documents for these dates. The locked worksheet stores totals only. Documents may
          have changed since locking.
        </p>
      )}
      {documents.length === 0 ? (
        <p>No documents for these dates.</p>
      ) : (
        documents.map((d) => (
          <div key={d.id} className="book-between vat-entry">
            <a
              href={
                d.credit
                  ? "/credit-notes?" + CreditNotesTable.search("", { q: d.number })
                  : "/invoices/" + d.id
              }
            >
              {d.number} · {d.party} · {formatDate(d.date)}
            </a>
            <span>
              {formatZarCents(d.amount_ex)} excl. VAT · VAT {formatZarCents(d.vat)}
            </span>
          </div>
        ))
      )}
    </div>
  );
}
function LateItems({ items, waiting = false }: { items: LateItemsList; waiting?: boolean }) {
  const groups = new Map<string, LateItemsList>();
  for (const item of items) {
    if (!groups.has(item.source_id)) groups.set(item.source_id, []);
    groups.get(item.source_id)!.push(item);
  }
  return Array.from(groups, ([id, rows]) => {
    const purchases = rows.filter((item) => "amount" in item);
    const sales = rows.filter((item) => "vat" in item);
    return (
      <section key={id} className="book-stack">
        <h3>
          {sales.length ? "Late items" : "Late purchase VAT"} from {sourceLabel(rows[0].source_from, rows[0].source_to)}
        </h3>
        <p>
          {waiting
            ? "These items were posted after locking. They will be included when a later VAT period opens."
            : "These items were posted after that period was locked. Their amounts are included in this worksheet."}
        </p>
        {sales.length > 0 && <Documents documents={sales} />}
        {purchases.length > 0 && <Entries entries={purchases} />}
      </section>
    );
  });
}
export function Worksheet({ p, period }: { p: Period; period: Vat201Period }) {
  const { user } = useAuth();
  const client = useQueryClient();
  const { confirm, confirmation } = useActionConfirmation();
  const changed = usePeriodChange();
  const [includeBooks, setIncludeBooks] = useState(false),
    [expanded, setExpanded] = useState(""),
    [notice, setNotice] = useState("");
  const { id } = period;
  const details = useQuery({
    queryKey: ["vat201-detail", p.identity, id],
    queryFn: () => getVat201Period(id),
  });
  const sources = useQuery({
    queryKey: ["vat-sources", p.identity, id],
    queryFn: () => apiFetch<Sources>("/reports/vat-sources/" + id),
  });
  const current = details.data;
  const pending = usePendingVat(p.identity, current?.status === "locked");
  if (!current) return <p>{details.error?.message ?? "Loading worksheet…"}</p>;
  const { draft } = current,
    locked = current.status === "locked";
  const range = { from: current.period_from, to: current.period_to };
  const months = monthLabel(range.from) + " and " + monthLabel(range.to);
  async function doAction(action: () => Promise<void>, message = "") {
    setNotice("");
    try {
      await action();
      setNotice(message);
    } catch (e) {
      setNotice(e instanceof Error ? e.message : "Could not complete the action.");
    }
  }
  return (
    <section className="book-card book-stack">
      {confirmation}
      <h2>
        VAT201 worksheet · {rangeLabel(range)}{" "}
        <Tag type={locked ? "gray" : current.status === "due" ? "red" : "blue"}>
          {locked ? "Locked" : current.status === "due" ? "Due" : "Draft"}
        </Tag>
      </h2>
      <InlineNotification
        kind="warning"
        lowContrast
        title="Worksheet only"
        subtitle="Reconcile these totals before completing your return in SARS eFiling."
        hideCloseButton
      />
      <div className="book-between">
        <span>
          {draft.vendor_name} · VAT number {draft.vendor_vat_number}
        </span>
        <span>
          {draft.invoice_count} {draft.invoice_count === 1 ? "invoice" : "invoices"} ·{" "}
          {draft.credit_note_count} {draft.credit_note_count === 1 ? "credit note" : "credit notes"}
        </span>
      </div>
      {draft.field_note && <p>{draft.field_note}</p>}
      <table className="book-sheet vat-worksheet">
        <thead>
          <tr>
            <th scope="col">SARS field</th>
            <th scope="col">Description</th>
            <th scope="col">Amount (ZAR)</th>
          </tr>
        </thead>
        <tbody>
          {draft.fields.map(({ number, label, amount, note }, index) => {
            const field = number ?? "";
            const key = number ?? `as-filed-${index}`;
            const asFiled = Boolean(draft.field_note);
            const sales = asFiled ? index < 2 || field === "20" : SALES_FIELDS.has(field);
            const purchases = asFiled ? index === 2 || field === "20" : field === "15";
            const late = asFiled ? [] : field === "15"
              ? draft.control?.late_purchases ?? []
              : draft.late_items.filter((item) => belongsToField(item, field));
            const section = !asFiled && (
              index === 0 ? "Output tax" : draft.fields[index - 1].number === "13" ? "Input tax" : null
            );
            return (
              <Fragment key={key}>
                {section && (
                  <tr className="book-group">
                    <th colSpan={3}>{section}</th>
                  </tr>
                )}
                <tr className={TOTAL_FIELDS.has(field) ? "book-total" : ""}>
                  <td>{number ?? "—"}</td>
                  <th scope="row">
                    {sales || purchases ? (
                      <button
                        type="button"
                        className="book-toggle"
                        aria-expanded={expanded === key}
                        onClick={() => setExpanded(expanded === key ? "" : key)}
                      >
                        {expanded === key ? <ChevronDown /> : <ChevronRight />}
                        {label}
                      </button>
                    ) : label}
                    {note && <span className="vat-field-note">{note}</span>}
                    {late.length > 0 && (
                      <span className="vat-field-note">
                        {late.length} late {late.length === 1 ? "item" : "items"} included
                      </span>
                    )}
                  </th>
                  <td>
                    <TextInput id={`vat-field-${key}`} labelText={label} hideLabel {...draftAmount(amount)} readOnly />
                  </td>
                </tr>
                {expanded === key && (
                  <tr>
                    <td colSpan={3}>
                      <div className="book-stack">
                        {sales &&
                          (sources.data ? (
                            <Documents
                              documents={asFiled ? sources.data.documents : sources.data.documents.filter(
                                (item) => !late.some((lateItem) => lateItem.id === item.id) && belongsToField(item, field),
                              )}
                              legacy={locked && !draft.document_ids}
                            />
                          ) : (
                            (sources.error?.message ?? "Loading documents…")
                          ))}
                        <LateItems items={late} />
                        {purchases && <Purchases draft={draft} />}
                      </div>
                    </td>
                  </tr>
                )}
              </Fragment>
            );
          })}
        </tbody>
      </table>
      {draft.field_note && <LateItems items={draft.late_items} />}
      {locked && (
        <LateItems
          waiting
          items={(pending.data ?? []).filter((item) => item.source_id === id && !item.target_id)}
        />
      )}
      {locked && pending.error && (
        <p role="alert">Could not check for late VAT items. {pending.error.message}</p>
      )}
      <Reconciliation draft={draft} href={p.account("2200", range)} />
      <div className="book-row">
        <Button
          size="sm"
          kind="tertiary"
          onClick={() =>
            void doAction(
              () => navigator.clipboard.writeText(copyFigures(draft)),
              "Figures copied",
            )
          }
        >
          Copy figures
        </Button>
        <Button size="sm" kind="secondary" onClick={() => void doAction(() => downloadVat201PeriodCsv(id))}>
          Download CSV
        </Button>
        <Button size="sm" kind="secondary" onClick={() => void doAction(() => downloadVat201PeriodPdf(id))}>
          Download PDF
        </Button>
      </div>
      {notice && <p role="status">{notice}</p>}
      {locked
        ? can(user, "users.manage") && (
            <div>
              <Reopen period={period} current={p.vatCurrent && currentForWrite(details)} range={range} vat />
            </div>
          )
        : canMutateBooks(user) && (
            <>
              <Checkbox
                id="lock-books"
                labelText={"Also lock books for " + months}
                checked={includeBooks}
                onChange={(_, data) => setIncludeBooks(data.checked)}
              />
              <div>
                <Button
                  disabled={
                    !p.vatCurrent || !currentForWrite(details) || period.updated_at !== current.updated_at
                  }
                  onClick={(e) =>
                    confirm(e.currentTarget, {
                      heading: "Lock VAT201 period?",
                      description:
                        "Save the VAT201 figures for " +
                        rangeLabel(range) +
                        " as a locked snapshot. " +
                        (includeBooks ? "This also locks the matching books period. " : "") +
                        "Only an administrator can reopen it.",
                      primaryText: "Lock period",
                      onSubmit: async () => {
                        const latest = getCurrentQueryData<Vat201Period[]>(client, ["vat201-periods"])?.find(
                          (v) => v.id === id,
                        );
                        if (
                          !latest ||
                          latest.status !== current.status ||
                          latest.updated_at !== current.updated_at
                        )
                          throw new Error(
                            "The VAT201 period is no longer current. Wait for it to reload and review it before locking.",
                          );
                        await lockVat201Period(id, { lock_books: includeBooks });
                        await changed();
                      },
                    })
                  }
                >
                  Lock VAT period
                </Button>
              </div>
            </>
          )}
      {sources.data ? (
        <History events={sources.data.events} />
      ) : (
        sources.error && <p role="alert">{sources.error.message}</p>
      )}
    </section>
  );
}
