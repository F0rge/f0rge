import type { HomePerformance } from "@/lib/api";
import { formatDate } from "@/lib/dates";
import { formatZarCents } from "@/lib/money";

export const metricLabels = {
  net_sales_zar: "Net sales",
  orders: "Invoices",
  average_order_zar: "Net per invoice",
  gross_margin_percent: "Gross margin",
} as const;

export type Metric = keyof typeof metricLabels;
export type Amount = string | number | null;
export type Period = HomePerformance["current"];

export function shortDate(date: string) {
  return formatDate(date).replace(/ \d{4}$/, "");
}

export function dateRange(period: Period, year = false) {
  const first = period.daily[0]?.date;
  const last = period.daily.at(-1)?.date;
  if (!first || !last) return "—";
  const acrossYears = first.slice(0, 4) !== last.slice(0, 4);
  return `${year && acrossYears ? formatDate(first) : shortDate(first)} – ${year ? formatDate(last) : shortDate(last)}`;
}

const whole = new Intl.NumberFormat("en-ZA", { maximumFractionDigits: 0 });
const compact = new Intl.NumberFormat("en-GB", { notation: "compact", maximumSignificantDigits: 3 });

/** Figure cards round for scanning. Tooltips and CSV retain the underlying values. */
export function figure(amount: Amount, metric: Metric, size: "card" | "detail" | "axis" = "card") {
  if (amount === null) return "—";
  const n = Number(amount);
  if (metric === "gross_margin_percent") return `${Number(n.toFixed(size === "card" ? 1 : 2))}%`;
  if (metric === "orders") return size === "axis" ? compact.format(n) : whole.format(n);
  if (size === "detail" || (Math.abs(n) < 1 && n !== 0)) return formatZarCents(amount);
  const condensed = size === "axis" || Math.abs(n) >= 1_000_000;
  return `R ${condensed ? compact.format(n) : whole.format(n)}`;
}

/** Percentage change is undefined against zero. Margin changes in percentage points. */
export function change(current: Amount, prior: Amount, margin = false) {
  if (current === null || prior === null) return null;
  const difference = Number(current) - Number(prior);
  if (!margin && !Number(prior)) return null;
  const value = margin ? difference : 100 * difference / Math.abs(Number(prior));
  return Number(value.toFixed(1));
}

export function scaleFor(values: Amount[], metric: Metric) {
  const numbers = values.flatMap((v) => v === null ? [] : [Number(v)]);
  const low = Math.min(0, ...numbers);
  const high = Math.max(0, ...numbers);
  const roughStep = (high - low) / 4 || 1;
  const magnitude = 10 ** Math.floor(Math.log10(roughStep));
  const factor = [1, 2, 2.5, 5].find((s) => s * magnitude >= roughStep) ?? 10;
  const step = metric === "orders" ? Math.ceil(factor * magnitude) : Math.max(0.01, factor * magnitude);
  const start = Math.floor(low / step);
  const end = Math.max(start + 1, Math.ceil(high / step));
  const count = end - start;
  const y = (v: number) => 100 * (end - v / step) / count;
  return { y, ticks: Array.from({ length: count + 1 }, (_, i) => (end - i) * step) };
}

export function plot(values: Amount[], y: (v: number) => number) {
  const x = (i: number) => 100 * i / Math.max(1, values.length - 1);
  // Missing daily costs and undefined averages must leave a gap rather than suggesting a zero.
  const path = values.map((value, i) => {
    if (value === null) return "";
    return `${i === 0 || values[i - 1] === null ? "M" : "L"}${x(i)} ${y(Number(value))}`;
  }).join(" ");
  return { path, x };
}

export function performanceCsv(data: HomePerformance, locationId: string, canViewCost: boolean) {
  const location = locationId ? data.locations.find((l) => l.location_id === locationId)?.name ?? "Selected location" : "All locations";
  // downloadCsv escapes CSV syntax. Neutralise formulas in the only free-text column too.
  const safeName = /^[\s\u0000-\u001f]*[=+\-@＝＋－＠]|^[\t\r\n]/u.test(location) ? "'" + location : location;
  const margin = canViewCost && data.can_view_margin;
  return {
    headers: [locationId ? "Order or layby location (online fulfilment, excludes unassigned sales)" : "Location", "Date", "Net sales excl. VAT (ZAR)", "Invoices", "Net per invoice (ZAR)", ...(margin ? ["Gross margin (%)"] : [])],
    rows: [...data.previous.daily, ...data.current.daily].map((d) => [
      safeName, d.date, d.net_sales_zar, String(d.orders), d.average_order_zar ?? "",
      ...(margin ? [d.gross_margin_percent ?? ""] : []),
    ]),
  };
}
