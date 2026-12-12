import { addIsoDays, calendarIsoDate, formatDate } from "./dates";
import type { BooksPeriod, Vat201Period } from "./api";

export type Range = { from: string; to: string };
export const presets = {
  month: "This month",
  last: "Last month",
  vat: "This VAT period",
  year: "This financial year",
  custom: "Custom",
};
type Preset = keyof typeof presets;
export const comparisons = { none: "Nothing", previous: "Previous period", year: "Same period last year" };
type Compare = keyof typeof comparisons;
export const rangeLabel = (r: Range) => formatDate(r.from) + " to " + formatDate(r.to);
export const monthLabel = (iso: string, short = false) =>
  new Date(iso)
    .toLocaleDateString("en-GB", { month: short ? "short" : "long", year: "numeric", timeZone: "UTC" })
    .replace("Sept ", "Sep ");
export function monthAt(date: string, by = 0, day = 1) {
  const [year, month] = date.split("-").map(Number);
  return calendarIsoDate(year, month - 1 + by, day);
}
export function monthRange(date: string, by = 0, count = 1) {
  return { from: monthAt(date, by), to: monthAt(date, by + count, 0) };
}
export function financialYear(date: string, start: number) {
  const month = Number(date.slice(5, 7));
  return monthRange(date, start - month - (start > month ? 12 : 0), 12);
}
export function vatRange(date: string, periods: Vat201Period[]) {
  const match = periods.find((p) => p.period_from <= date && p.period_to >= date);
  if (match) return { from: match.period_from, to: match.period_to };
  // Keep the team's existing two-month cadence, including Jan/Feb year boundaries.
  const anchor = Number(periods[0]?.period_from.slice(5, 7) ?? 1);
  return monthRange(date, -Math.abs((Number(date.slice(5, 7)) - anchor) % 2), 2);
}
export function lockState({ from, to }: Range, periods: BooksPeriod[]) {
  const overlaps = periods
    .filter((p) => p.status === "locked" && p.period_from <= to && p.period_to >= from)
    .sort((a, b) => a.period_from.localeCompare(b.period_from));
  if (!overlaps.length) return "Open";
  let cursor = from;
  for (const p of overlaps) {
    if (p.period_from > cursor) break;
    if (p.period_to >= to) return "Locked";
    cursor = addIsoDays(p.period_to, 1);
  }
  return "Partly locked";
}
function shiftYear(iso: string) {
  const day = Math.min(Number(iso.slice(8)), Number(monthAt(iso, -11, 0).slice(8)));
  return monthAt(iso, -12, day);
}
export function comparisonRange(range: Range, period: Preset, compare: Compare): Range | null {
  if (compare === "none") return null;
  const { from, to } = range;
  if (compare === "year" || period === "year")
    return {
      from: shiftYear(from),
      to: period !== "custom" && to === monthAt(to, 1, 0) ? monthAt(to, -11, 0) : shiftYear(to),
    };
  if (period === "custom")
    return {
      from: addIsoDays(from, -((Date.parse(to) - Date.parse(from)) / 86400000 + 1)),
      to: addIsoDays(from, -1),
    };
  const prev = monthRange(from, period === "vat" ? -2 : -1, period === "vat" ? 2 : 1);
  if (period === "month" && to !== monthAt(from, 1, 0))
    prev.to = monthAt(from, -1, Math.min(Number(to.slice(8)), Number(prev.to.slice(8))));
  return prev;
}
export function booksPeriod(search: URLSearchParams, today: string, start: number, vat: Vat201Period[]) {
  const preset = search.get("period") as Preset;
  const period = Object.hasOwn(presets, preset) ? preset : "month";
  const by = search.get("compare") as Compare;
  const compare = Object.hasOwn(comparisons, by) ? by : "previous";
  const ranges = {
    month: { from: monthAt(today), to: today },
    last: monthRange(today, -1),
    year: financialYear(today, start),
    vat: vatRange(today, vat),
    custom: { from: search.get("from") ?? monthAt(today), to: search.get("to") ?? today },
  };
  const range = ranges[period];
  const valid =
    [range.from, range.to].every(
      (d) =>
        /^\d{4}-\d\d-\d\d$/.test(d) &&
        Number.isFinite(Date.parse(d)) &&
        addIsoDays(d, 0) === d &&
        d >= "0100-01-01" &&
        d < "9999-01-01",
    ) && range.from <= range.to;
  return {
    period,
    compare,
    range,
    ranges,
    valid,
    comparison: valid ? comparisonRange(range, period, compare) : null,
  };
}
export function booksHref(href: string, search: Pick<URLSearchParams, "get">, override?: Range) {
  const [path, query] = href.split("?");
  const next = new URLSearchParams(query);
  for (const key of ["period", "compare", "from", "to"]) {
    const value = search.get(key);
    if (value !== null && !next.has(key)) next.set(key, value);
  }
  if (override) {
    next.set("period", "custom");
    next.set("from", override.from);
    next.set("to", override.to);
  }
  return path + (next.size ? "?" + next : "");
}
export const statementTabs = {
  "profit-loss": "Profit and loss",
  "balance-sheet": "Balance sheet",
  "trial-balance": "Trial balance",
  "aged-ar": "Money owed to us",
  "aged-ap": "Money we owe",
  "cash-summary": "Cash",
  journals: "Journals",
};
export function legacyBooksUrl(path: string, params: URLSearchParams) {
  const next = new URLSearchParams(params);
  let target: string;
  if (path === "/journals") {
    target = "/ledger";
    next.set("view", "journals");
  } else if (path === "/books-periods") {
    target = "/vat201";
    next.set("view", "books");
  } else if (
    path === "/reports" &&
    (next.get("section") === "books" || Object.hasOwn(statementTabs, next.get("tab") ?? ""))
  ) {
    target = "/statements";
    next.delete("section");
    if (!next.has("period") && (next.has("from") || next.has("to") || next.has("as_of"))) {
      next.set("period", "custom");
      if (next.has("as_of")) {
        next.set("to", next.get("as_of")!);
        if (!next.has("from")) next.set("from", next.get("as_of")!.slice(0, 7) + "-01");
      }
    }
  } else return null;
  return target + (next.size ? "?" + next : "");
}
