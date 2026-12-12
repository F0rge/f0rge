"use client";
import { Suspense, useState, useRef } from "react";
import { useParams, useRouter } from "next/navigation";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Button, ComboBox, InlineNotification, Select, SelectItem, Tag, TextInput } from "@carbon/react";
import { Add, TrashCan } from "@carbon/icons-react";
import { useAuth } from "@/lib/auth";
import { useBooksDraftNavigation } from "@/hooks/use-books-draft-navigation";
import { useActionConfirmation } from "@/hooks/use-action-confirmation";
import {
  canMutateBooks,
  createJournal,
  deleteJournal,
  getJournal,
  postJournal,
  updateJournal,
  listAccountOptions,
  type AccountOption,
  type Journal,
  type JournalListItem,
} from "@/lib/api";
import { queryWorkspace } from "@/lib/record-workspace-api";
import { readWorkspaceQuery } from "@/lib/record-workspace";
import { formatDate } from "@/lib/dates";
import { formatZarCents as money, vatPercentLabel } from "@/lib/money";
import {
  type Line,
  blankLine,
  copiedLines,
  selectJournalAccount,
  journalCents,
  journalDraftLinesChanged,
  journalPayload,
  lineAmounts,
} from "@/lib/journal-lines";
import { monthLabel } from "@/lib/books-period";
import { useBooksPeriod, type Period } from "@/app/books/period-bar";
import "./editor.css";

export default function NewJournal() {
  return (
    <Suspense>
      <NewJournalContent />
    </Suspense>
  );
}
function NewJournalContent() {
  const p = useBooksPeriod();
  const { user } = useAuth();
  // /ledger/journals/<id> edits a draft; /ledger/journals/new starts one.
  const id = useParams<{ id?: string }>().id;
  const copy = id ?? p.search.get("copy");
  const allowed = canMutateBooks(user);
  const accounts = useQuery({
    queryKey: ["accounts", "options", p.identity],
    queryFn: listAccountOptions,
    enabled: allowed,
  });
  const recent = useQuery({
    queryKey: ["recent-journals", p.identity],
    enabled: allowed,
    queryFn: () =>
      queryWorkspace<JournalListItem>("journals", {
        ...readWorkspaceQuery(new URLSearchParams(), "-entry_date"),
        filters: [{ field: "document_type", operator: "eq", value: "manual" }],
        limit: 10,
      }),
  });
  const original = useQuery({
    queryKey: ["journal", p.identity, copy],
    enabled: allowed && !!copy,
    queryFn: () => getJournal(copy!),
  });
  if (!allowed) return <p>You need Books access to {id ? "edit" : "create"} a journal.</p>;
  const failed = p.error ?? accounts.error ?? original.error ?? recent.error;
  if (failed)
    return (
      <InlineNotification
        kind="error"
        title="Could not load journal"
        subtitle={failed.message}
        hideCloseButton
      />
    );
  if (!accounts.data || !p.settings || (copy && !original.data)) return <p>Loading journal…</p>;
  if (original.data && original.data.document_type !== "manual")
    return <p>Only manual journals can be {id ? "edited" : "copied"}.</p>;
  if (id && original.data?.status !== "draft")
    return (
      <p>
        {original.data?.journal_number} is {original.data?.status} and can no longer be edited.{" "}
        <a href={p.href("/ledger?view=journals&record=" + id)}>Open it in the ledger</a>
      </p>
    );
  return (
    <Editor
      p={p}
      accounts={accounts.data.filter((a) => !a.is_archived)}
      rate={p.settings.vat_rate}
      source={original.data}
      draft={id ? original.data : undefined}
      recent={recent.data?.items ?? []}
      key={p.identity + copy}
    />
  );
}
function Editor({
  p,
  accounts,
  rate,
  source,
  draft,
  recent,
}: {
  p: Period;
  accounts: AccountOption[];
  rate: string;
  source?: Journal;
  /** The draft being edited, rather than a journal to copy. */
  draft?: Journal;
  recent: JournalListItem[];
}) {
  const router = useRouter(),
    client = useQueryClient();
  const { confirm, confirmation } = useActionConfirmation();
  const [initial, setInitial] = useState(() => ({
    date: draft?.entry_date ?? p.today,
    memo: source?.memo ?? "",
    lines: source ? copiedLines(source) : [blankLine(0), blankLine(1)],
  }));
  const [date, setDate] = useState(initial.date),
    [memo, setMemo] = useState(initial.memo);
  const [lines, setLines] = useState(initial.lines);
  const next = useRef(lines.length);
  const [saving, setSaving] = useState(false),
    [error, setError] = useState("");
  const guard = useBooksDraftNavigation(
    date !== initial.date || memo !== initial.memo || journalDraftLinesChanged(lines, initial.lines),
    saving,
  );
  const locked = p.books.find((b) => b.status === "locked" && b.period_from <= date && b.period_to >= date);
  const vat = accounts.find((a) => a.code === "2200");
  const totals = journalPayload(lines, rate, vat?.id),
    diff = totals.debit - totals.credit;
  const disabled =
    !p.booksCurrent ||
    !date ||
    !!locked ||
    saving ||
    !totals.valid ||
    !totals.balanced ||
    lines.some((l) => !accounts.some((a) => a.id === l.account));
  function refresh() {
    for (const key of [
      "books-ledger",
      "account-ledger",
      "books-pre-lock",
      "vat201-detail",
      "recent-journals",
      "record-workspace",
      "journal",
      "reports",
    ])
      void client.invalidateQueries({ queryKey: [key] });
  }
  async function discard() {
    await deleteJournal(draft!.id);
    refresh();
    guard.leave(() => router.push(p.href("/ledger")));
  }
  function patch(key: number, change: Partial<Line>) {
    setLines((current) => current.map((l) => (l.key === key ? { ...l, ...change } : l)));
  }
  function add(difference = 0) {
    const unused = difference ? lines.find((l) => !l.account && !l.debit && !l.credit && !l.vat) : undefined;
    const line = blankLine(unused?.key ?? next.current++);
    if (difference) line[difference > 0 ? "credit" : "debit"] = money(Math.abs(difference) / 100);
    if (unused) patch(unused.key, line);
    else setLines([...lines, line]);
    requestAnimationFrame(() => document.getElementById("account-" + line.key)?.focus());
  }
  async function save(status: "draft" | "posted") {
    if (disabled) return;
    setSaving(true);
    setError("");
    try {
      let created: Journal;
      if (draft) {
        created = await updateJournal(draft.id, { entry_date: date, memo, lines: totals.lines });
        setInitial({ date, memo, lines });
        if (status === "posted") created = await postJournal(draft.id);
      } else {
        created = await createJournal({
          entry_date: date,
          memo,
          source: "manual",
          status,
          lines: totals.lines,
        });
      }
      refresh();
      guard.leave(() => router.push(p.href("/ledger?record=" + created.id + "&success=" + created.id)));
    } catch (err) {
      setSaving(false);
      if (status === "posted") throw err;
      setError(err instanceof Error ? err.message : "Could not save draft.");
    }
  }
  return (
    <div className="book-page journal-new">
      {confirmation}
      {guard.confirmation}
      <header>
        <h1 className="cds--type-productive-heading-04">
          {draft ? "Edit " + (draft.journal_number ?? "draft journal") : "New journal"}{" "}
          <Tag type="blue">Draft</Tag>
        </h1>
        <p>
          {draft ? "Correct this draft or delete it. " : "Record an entry by hand. "}
          Nothing reaches the ledger until you post it.
        </p>
      </header>
      {error && (
        <InlineNotification
          kind="error"
          title="Could not save draft"
          subtitle={error}
          onCloseButtonClick={() => setError("")}
        />
      )}
      <section className="book-card book-stack">
        <div className="journal-fields">
          <TextInput
            id="journal-entry-date"
            labelText="Date"
            type="date"
            value={date}
            onChange={(e) => setDate(e.target.value)}
            invalid={!!locked || !date}
            invalidText={
              locked
                ? monthLabel(date) +
                  " is locked. Choose an open date after " +
                  formatDate(locked.period_to) +
                  " or before " +
                  formatDate(locked.period_from) +
                  "."
                : "Choose a date."
            }
          />
          <TextInput
            id="journal-memo"
            labelText="Narration"
            value={memo}
            maxLength={512}
            onChange={(e) => setMemo(e.target.value)}
          />
          {!draft && (
            <Select
              id="journal-start"
              labelText="Start from"
              value={source?.id ?? ""}
              onChange={(event) => {
                const copy = event.target.value || null;
                guard.requestLeave(() => p.set({ copy }), event.currentTarget);
              }}
            >
              <SelectItem value="" text="Blank" />
              {source && !recent.some((r) => r.id === source.id) && (
                <SelectItem value={source.id} text={source.journal_number ?? "Copied journal"} />
              )}
              {recent.map((row) => (
                <SelectItem
                  key={row.id}
                  value={row.id}
                  text={[row.journal_number, row.memo, formatDate(row.entry_date)]
                    .filter(Boolean)
                    .join(" · ")}
                />
              ))}
            </Select>
          )}
        </div>
        <div>
          <div className="journal-grid journal-head" aria-hidden="true">
            <span>#</span>
            <span>Account</span>
            <span>Debit</span>
            <span>Credit</span>
            <span>VAT</span>
          </div>
          {lines.map((l, i) => {
            const split = lineAmounts(l, rate),
              account = accounts.find((a) => a.id === l.account);
            return (
              <div key={l.key} className="journal-grid">
                <span>{i + 1}</span>
                <ComboBox
                  id={"account-" + l.key}
                  titleText={"Account " + (i + 1)}
                  placeholder="Code or name"
                  items={accounts}
                  selectedItem={account ?? null}
                  itemToString={(a) => (a ? a.code + " " + a.name : "")}
                  shouldFilterItem={({ item, inputValue }) =>
                    (item.code + " " + item.name).toLowerCase().includes((inputValue ?? "").toLowerCase())
                  }
                  invalid={!!l.account && !account}
                  invalidText="Choose an active account."
                  onChange={({ selectedItem }) => patch(l.key, selectJournalAccount(selectedItem))}
                />
                {(["debit", "credit"] as const).map((side) => {
                  const amount = journalCents(l[side]);
                  return (
                    <TextInput
                      key={side}
                      id={side + "-" + l.key}
                      labelText={(side === "debit" ? "Debit " : "Credit ") + (i + 1)}
                      value={l[side]}
                      inputMode="decimal"
                      invalid={amount === null}
                      invalidText="Enter an amount like 1 200.50"
                      onChange={(e) =>
                        patch(l.key, {
                          [side]: e.target.value,
                          ...(e.target.value.trim() ? { [side === "debit" ? "credit" : "debit"]: "" } : {}),
                        })
                      }
                      onBlur={() => {
                        if (amount !== null && l[side]) patch(l.key, { [side]: money(amount / 100) });
                      }}
                    />
                  );
                })}
                <Select
                  id={"vat-" + l.key}
                  labelText={"VAT " + (i + 1)}
                  value={l.vat ? "yes" : "no"}
                  onChange={(e) => patch(l.key, { vat: e.target.value === "yes" })}
                  onKeyDownCapture={(e) => {
                    if (i === lines.length - 1 && e.key === "Enter") {
                      e.preventDefault();
                      add();
                    }
                  }}
                >
                  <SelectItem value="no" text="No VAT" />
                  <SelectItem value="yes" text={vatPercentLabel(rate) + " included"} disabled={!vat} />
                </Select>
                <Button
                  kind="ghost"
                  hasIconOnly
                  renderIcon={TrashCan}
                  iconDescription={"Remove line " + (i + 1)}
                  disabled={lines.length <= 2}
                  onClick={() => setLines(lines.filter((row) => row.key !== l.key))}
                />
                {l.vat && split && (
                  <p className="book-muted">
                    Of which VAT <strong>{money(split.tax / 100)}</strong> to 2200 VAT control,{" "}
                    {money(split.net / 100)} to {account?.name ?? "the selected account"}.
                  </p>
                )}
              </div>
            );
          })}
        </div>
        <div className="book-row">
          <Button size="sm" renderIcon={Add} kind="ghost" onClick={() => add()}>
            Add line
          </Button>
          <span className="book-muted">
            Press Enter in the last VAT field to add a line. Amounts like 1 200,50, 1,200.50 or R1200 are
            fine.
          </span>
        </div>
      </section>
      <footer className="journal-foot book-stack">
        <div className="book-row" aria-live="polite">
          <div>
            Total debit<strong>{money(totals.debit / 100)}</strong>
          </div>
          <div>
            Total credit<strong>{money(totals.credit / 100)}</strong>
          </div>
          {diff !== 0 ? (
            <>
              <strong className="journal-diff">Out by {money(Math.abs(diff) / 100)}</strong>
              <Button size="sm" kind="ghost" onClick={() => add(diff)}>
                Put the difference on a new line
              </Button>
            </>
          ) : totals.balanced ? (
            <Tag type="green">Balanced</Tag>
          ) : (
            <span>Enter a debit and a credit.</span>
          )}
        </div>
        <div className="book-row">
          <Button kind="secondary" href={p.href("/ledger")}>
            Cancel
          </Button>
          {draft && (
            <Button
              kind="danger--ghost"
              disabled={saving}
              onClick={(e) =>
                confirm(e.currentTarget, {
                  heading: "Delete draft " + (draft.journal_number ?? "journal") + "?",
                  description:
                    "The draft is removed for good. It was never posted, so the ledger does not change. Its number is not reused.",
                  primaryText: "Delete draft",
                  danger: true,
                  onSubmit: discard,
                })
              }
            >
              Delete draft
            </Button>
          )}
          <Button kind="tertiary" disabled={disabled} onClick={() => void save("draft")}>
            Save draft
          </Button>
          <Button
            disabled={disabled}
            onClick={(e) =>
              confirm(e.currentTarget, {
                heading: "Post journal?",
                description:
                  "Post this journal to the ledger. A posted manual journal requires a reversal to undo it.",
                primaryText: "Post journal",
                onSubmit: () => save("posted"),
              })
            }
          >
            Post journal
          </Button>
        </div>
      </footer>
    </div>
  );
}
