import { useState } from "react";
import { Button, Tag, Select, SelectItem } from "@carbon/react";
import { can, canMutateBooks, getBooksPeriod, lockBooksPeriod, type BooksPeriod } from "@/lib/api";
import { skipToken, useQuery, useQueryClient } from "@tanstack/react-query";
import { getCurrentQueryData } from "@/lib/query-client";
import { useAuth } from "@/lib/auth";
import { useActionConfirmation } from "@/hooks/use-action-confirmation";
import { monthLabel, monthAt, rangeLabel, type Range } from "@/lib/books-period";
import { formatDate, formatDateTime } from "@/lib/dates";
import { usePreLock, type Period } from "../books/period-bar";
import { Reopen, lockThrough, usePeriodChange } from "./controls";
import { History } from "./history";
const blocks =
  "Locking blocks invoices, credit notes, bills, payments, journals, till sales and layby completion. It also blocks purchase order receipts and transfer dispatches and receipts.";
export function BooksPeriodPanel({ p, range, period }: { p: Period; range: Range; period?: BooksPeriod }) {
  const { user } = useAuth();
  const client = useQueryClient();
  const { confirm, confirmation } = useActionConfirmation();
  const changed = usePeriodChange();
  const pre = usePreLock(p, range);
  const history = useQuery({
    queryKey: ["books-periods", "detail", period?.id],
    queryFn: period ? () => getBooksPeriod(period.id) : skipToken,
  });
  const events = history.data?.events ?? [];
  const locked = period?.status === "locked";
  const actor = events.find((e) => e.action === "lock" && e.created_at === period?.locked_at)?.actor;
  const label =
    range.from === monthAt(range.from) && range.to === monthAt(range.from, 1, 0)
      ? monthLabel(range.from)
      : rangeLabel(range);
  return (
    <section className="book-card book-stack">
      {confirmation}
      <h2>
        Books period · {label} <Tag type={locked ? "gray" : "green"}>{locked ? "Locked" : "Open"}</Tag>
      </h2>
      <p>{blocks}</p>
      {locked && period?.locked_at && (
        <p>
          Locked {actor ? "by " + actor + ", " : ""}
          {formatDateTime(period.locked_at)}
        </p>
      )}
      {!locked && period?.reopen_reason && history.isSuccess && !events.some((e) => e.action === "reopen") && (
        <p>Reason for reopening · {period.reopen_reason}</p>
      )}
      <h3>Before locking</h3>
      {pre.data ? (
        <>
          <p>{pre.data.late_count} journal entries were posted after their month ended.</p>
          {pre.data.late_journals.length > 0 && (
            <div className="book-row">
              {pre.data.late_journals.map((id, i) => (
                <a key={id} href={p.href("/ledger?record=" + id, range)}>
                  Journal {i + 1}
                </a>
              ))}
            </div>
          )}
          <p>
            Imported bank lines up to {formatDate(range.to)}. Matching does not confirm the bank statement
            balance.
          </p>
          {pre.data.banks.map((b) => (
            <div key={b.code} className="book-between">
              <a href={p.account(b.code, range)}>
                {b.code} {b.name}
              </a>
              <span>
                {b.last_imported
                  ? b.matched_through
                    ? "Matched through " + formatDate(b.matched_through)
                    : "Not reconciled"
                  : "No imported lines"}
                {b.first_unmatched && " · Unmatched from " + formatDate(b.first_unmatched)}
              </span>
            </div>
          ))}
        </>
      ) : (
        <p>{pre.error?.message ?? "Loading posting and bank checks…"}</p>
      )}
      <div>
        {locked && period
          ? can(user, "users.manage") && <Reopen period={period} current={p.booksCurrent} range={range} />
          : canMutateBooks(user) && (
              <Button
                disabled={!p.booksCurrent || !pre.data}
                onClick={(e) =>
                  confirm(e.currentTarget, {
                    heading: "Lock books period?",
                    description: rangeLabel(range) + ". " + blocks + " Only an administrator can reopen it.",
                    primaryText: "Lock period",
                    onSubmit: async () => {
                      const latest = getCurrentQueryData<BooksPeriod[]>(client, ["books-periods"]);
                      if (!latest || latest !== p.books)
                        throw new Error(
                          "Wait for the books periods to reload and review them before locking.",
                        );
                      if (period) await lockBooksPeriod(period.id);
                      else await lockThrough(range);
                      await changed();
                    },
                  })
                }
              >
                Lock {label}
              </Button>
            )}
      </div>
      {period && history.isPending ? (
        <p>Loading period history…</p>
      ) : period && history.isError ? (
        <p role="alert">Could not load period history. {history.error.message}</p>
      ) : (
        <History events={events} emptyText="No books period events yet." />
      )}
    </section>
  );
}
export function CatchUp({ months, p }: { months: string[]; p: Period }) {
  const client = useQueryClient();
  const today = p.today;
  const [last, setLast] = useState(months.filter((m) => m < monthAt(today)).at(-1) ?? months[0]);
  const { confirm, confirmation } = useActionConfirmation(),
    changed = usePeriodChange();
  const range = { from: months[0], to: monthAt(last, 1, 0) };
  return (
    <div className="book-stack">
      {confirmation}
      <h3>Lock everything up to…</h3>
      <p>From {monthLabel(months[0])}. Months already locked stay as they are.</p>
      <Select
        id="lock-through"
        labelText="Last month to lock"
        value={last}
        onChange={(e) => setLast(e.target.value)}
      >
        {months.map((m) => (
          <SelectItem key={m} value={m} text={monthLabel(m)} />
        ))}
      </Select>
      <Button
        kind="secondary"
        disabled={!p.booksCurrent}
        onClick={(e) =>
          confirm(e.currentTarget, {
            heading: "Lock books through " + monthLabel(last) + "?",
            description:
              rangeLabel(range) + ". " + blocks + " Only an administrator can reopen these periods.",
            primaryText: "Lock periods",
            onSubmit: async () => {
              if (getCurrentQueryData(client, ["books-periods"]) !== p.books)
                throw new Error("The books periods changed. Review them before locking.");
              await lockThrough(range);
              await changed();
            },
          })
        }
      >
        Lock up to this month
      </Button>
    </div>
  );
}
