"use client";
import { Select, SelectItem, TextInput, Tag, InlineNotification } from "@carbon/react";
import { Locked, Unlocked } from "@carbon/icons-react";
import { useQuery } from "@tanstack/react-query";
import { usePathname, useRouter, useSearchParams } from "next/navigation";
import { apiFetch, listBooksPeriods, listVat201Periods } from "@/lib/api";
import { currentForWrite } from "@/lib/query-client";
import { referenceQueries } from "@/lib/queries";
import { localIsoDate } from "@/lib/dates";
import {
  booksPeriod,
  booksHref,
  comparisons,
  lockState,
  presets,
  rangeLabel,
  type Range,
} from "@/lib/books-period";
import { useAuth } from "@/lib/auth";
import { workspaceIdentity } from "@/lib/record-workspace";
import type { components } from "@/lib/generated/api-schema";
import "./books.css";

export type Ledger = components["schemas"]["BooksLedger"];
export type LedgerAccount = Ledger["accounts"][number];
export type PreLock = components["schemas"]["PreLockSummary"];
export type Sources = components["schemas"]["VatSources"];

export function useBooksPeriod() {
  const router = useRouter(),
    path = usePathname(),
    params = useSearchParams();
  const { user } = useAuth();
  const identity = workspaceIdentity(user);
  const settings = useQuery({ ...referenceQueries.settings, enabled: !!user });
  const books = useQuery({ queryKey: ["books-periods"], queryFn: listBooksPeriods, enabled: !!user });
  const vat = useQuery({ queryKey: ["vat201-periods"], queryFn: listVat201Periods, enabled: !!user });
  const search = new URLSearchParams(params.toString());
  const today = localIsoDate();
  const start = settings.data?.financial_year_start_month ?? 3;
  const state = booksPeriod(search, today, start, vat.data ?? []);
  const error = settings.error ?? books.error ?? vat.error;
  const ready =
    !!user &&
    state.valid &&
    (state.period !== "year" || !!settings.data) &&
    (state.period !== "vat" || !!vat.data);
  function set(changes: Record<string, string | null>, push = false) {
    const next = new URLSearchParams(search);
    for (const [key, value] of Object.entries(changes))
      if (value === null) next.delete(key);
      else next.set(key, value);
    const href = path + (next.size ? "?" + next : "");
    if (push) router.push(href, { scroll: false });
    else router.replace(href, { scroll: false });
  }
  function href(href: string, range?: Range) {
    return booksHref(href, search, range);
  }
  return {
    ...state,
    today,
    start,
    books: books.data ?? [],
    vat: vat.data ?? [],
    settings: settings.data,
    identity,
    ready,
    error,
    search,
    set,
    href,
    booksCurrent: currentForWrite(books),
    vatCurrent: currentForWrite(vat),
    account: (code: string, range?: Range) => href("/ledger?account=" + encodeURIComponent(code), range),
    lock: books.data ? lockState(state.range, books.data) : null,
  };
}
export type Period = ReturnType<typeof useBooksPeriod>;
export function useLedger(period: Period, range: Range | null = period.range, enabled = true) {
  return useQuery({
    queryKey: ["books-ledger", period.identity, range],
    queryFn: () => apiFetch<Ledger>("/reports/ledger?" + new URLSearchParams(range!)),
    enabled: period.ready && !!range && enabled,
  });
}
export function usePreLock(p: Period, range: Range) {
  return useQuery({
    queryKey: ["books-pre-lock", p.identity, range],
    queryFn: () => apiFetch<PreLock>("/reports/pre-lock?" + new URLSearchParams(range)),
    enabled: !!p.identity && range.from <= range.to,
  });
}
export function PeriodBar({ p }: { p: Period }) {
  return (
    <>
      <div className="book-period book-row">
        <Select
          id="books-period"
          labelText="Period"
          value={p.period}
          onChange={(e) =>
            p.set({
              period: e.target.value,
              from: e.target.value === "custom" ? p.range.from : null,
              to: e.target.value === "custom" ? p.range.to : null,
              "journals.page": null,
            })
          }
        >
          {Object.entries(presets).map(([v, label]) => (
            <SelectItem key={v} value={v} text={label} />
          ))}
        </Select>
        {p.period === "custom" &&
          (["from", "to"] as const).map((key) => (
            <TextInput
              key={key}
              type="date"
              id={"period-" + key}
              labelText={key === "from" ? "From" : "To"}
              value={p.range[key]}
              onChange={(e) => p.set({ [key]: e.target.value, "journals.page": null })}
            />
          ))}
        <Select
          id="books-compare"
          labelText="Compare with"
          value={p.compare}
          onChange={(e) => p.set({ compare: e.target.value })}
        >
          {Object.entries(comparisons).map(([v, label]) => (
            <SelectItem key={v} value={v} text={label} />
          ))}
        </Select>
        {p.valid ? (
          <>
            <span>{rangeLabel(p.range)}</span>
            {p.comparison && <span className="book-muted">against {rangeLabel(p.comparison)}</span>}
            {p.lock && (
              <Tag
                type={p.lock === "Open" ? "green" : "gray"}
                renderIcon={p.lock === "Open" ? Unlocked : Locked}
              >
                {p.lock}
              </Tag>
            )}
          </>
        ) : (
          <span role="alert">Choose a valid start and end date.</span>
        )}
      </div>
      {p.error && (
        <InlineNotification
          kind="error"
          title="Could not load period settings"
          subtitle={p.error.message}
          hideCloseButton
        />
      )}
    </>
  );
}
