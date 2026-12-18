// Words, numbers and geometry the widgets share. Pure, so tests cover them without a browser.
import { formatQuantity } from "@/lib/quantity";

// ---------- words and numbers ----------
const whole = new Intl.NumberFormat("en-ZA", { maximumFractionDigits: 0 });
const NB = "\u00a0";
/** Whole numbers with a non-breaking thousands space: counts of orders, invoices, days. */
export const count = (n: number) => whole.format(Math.round(n)).replace(/\s/g, NB);
/** Stock quantities: grouped when whole, exact (up to four places) otherwise. */
export const qty = (n: number) => (Number.isInteger(n) ? count(n) : formatQuantity(n));
/** "R 1 234": figures round to the rand; Detail tables use the same so they agree with the chart. */
export const rand = (n: number) => `${n < 0 ? "−" : ""}R${NB}${count(Math.abs(n))}`;
export const signed = (n: number) => (n > 0 ? `+${rand(n)}` : rand(n));
const sig = (v: number) => String(Number(v.toFixed(v >= 100 ? 0 : v >= 10 ? 1 : 2)));
/** "R 200k", "R 2.88m": axes and tight spots. */
export function randShort(n: number) {
  const a = Math.abs(n);
  const sign = n < 0 ? "−" : "";
  if (a >= 999_500) return `${sign}R${NB}${sig(a / 1e6)}m`;
  if (a >= 1000) return `${sign}R${NB}${sig(a / 1e3)}k`;
  return `${sign}R${NB}${Math.round(a)}`;
}
const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
/** "4 Dec" from "2026-12-04". Home's shortDate gives "04 Dec". */
export const dayMonth = (iso: string) => `${Number(iso.slice(8, 10))} ${MONTHS[Number(iso.slice(5, 7)) - 1]}`;
export const plural = (n: number, one: string, many = `${one}s`) => `${qty(n)} ${n === 1 ? one : many}`;
/** Money arrives as decimal strings. */
export const num = (v: string | number | null | undefined) => (v === null || v === undefined ? 0 : Number(v));
export const sum = (values: number[]) => values.reduce((n, v) => n + v, 0);
export const share = (part: number, total: number) => (total ? `${Math.round((100 * part) / total)}%` : "–");
/** "+12.5%" for a change from the Home `change` helper; "–" when there is nothing to compare. */
export const changeText = (c: number | null, points = false) => (c === null ? "–" : `${c > 0 ? "+" : ""}${c}${points ? " pts" : "%"}`);

// ---------- scales and geometry ----------
export interface Scale { lo: number; hi: number; ticks: number[]; at: (v: number) => number }
/**
 * Clean ticks that always include zero; `n` ticks so short charts are not crowded. `at` maps a value to 0 (bottom)
 * .. 1 (top). Home's scaleFor always draws four, which is too many below 150px.
 */
export function nice(values: number[], n = 4, integer = false): Scale {
  let lo = Math.min(0, ...values);
  let hi = Math.max(0, ...values);
  if (lo === hi) hi = integer ? 4 : 1;
  const raw = (hi - lo) / n;
  const mag = 10 ** Math.floor(Math.log10(raw));
  let step = [1, 2, 2.5, 5, 10].map((f) => f * mag).find((v) => v >= raw * 0.999) ?? 10 * mag;
  if (integer) step = Math.max(1, Math.round(step));
  lo = Math.floor(lo / step) * step;
  hi = Math.ceil(hi / step) * step;
  const ticks: number[] = [];
  for (let v = lo; v <= hi + step / 2; v += step) ticks.push(Number(v.toPrecision(12)));
  return { lo, hi, ticks, at: (v) => (v - lo) / (hi - lo) };
}

/** A bar with a 4px rounded data end and a square baseline. Vertical: y0 = baseline, y1 = data end. */
export function colPath(x: number, w: number, y0: number, y1: number) {
  const h = Math.abs(y1 - y0);
  if (h < 0.5) return "";
  const r = Math.min(4, h, w / 2);
  const d = y1 < y0 ? 1 : -1; // 1: grows up
  return `M${x} ${y0}V${y1 + d * r}Q${x} ${y1} ${x + r} ${y1}H${x + w - r}Q${x + w} ${y1} ${x + w} ${y1 + d * r}V${y0}Z`;
}

/** How many rows of `rowPx` fit in `height` after `reserve`; six before the box is measured. */
export const rowsThatFit = (height: number, rowPx: number, reserve = 0) => (height ? Math.max(1, Math.floor((height - reserve) / rowPx)) : 6);

/** Rows that fit, the rest folded into one "N more" row made by `fold`. */
export function foldRows<T>(rows: T[], fit: number, fold: (rest: T[]) => T): T[] {
  if (rows.length <= fit) return rows;
  const shown = rows.slice(0, Math.max(0, fit - 1));
  return [...shown, fold(rows.slice(shown.length))];
}

export interface AxisCol { label: string; short?: string; sub?: string; keep?: boolean; mark?: boolean }
const CHAR = 6.2;
/** Which column labels a chart can show in bands `band` px wide, and in which form (short when the long one does not fit). */
export function axisLabels(cols: AxisCol[], band: number) {
  const textOf = (c: AxisCol) => (c.short && c.label.length * CHAR + 6 > band ? c.short : c.label);
  const widest = Math.max(0, ...cols.map((c) => Math.max(textOf(c).length, c.sub?.length ?? 0))) * CHAR;
  const every = Math.max(1, Math.ceil((widest + 6) / Math.max(1, band)));
  // Count from the marked column (this week), else the first, so it always keeps its label.
  const pin = Math.max(0, cols.findIndex((c) => c.mark));
  const base = (i: number) => i >= 0 && i < cols.length && (i - pin) % every === 0;
  // A kept label (Late, Overdue) shows only when it clears the labels beside it.
  const clears = (i: number, j: number) => !base(j) || band >= ((textOf(cols[i]).length + textOf(cols[j]).length) * CHAR) / 2 + 8;
  return { text: cols.map(textOf), shown: cols.map((c, i) => base(i) || (!!c.keep && clears(i, i - 1) && clears(i, i + 1))), every, widest };
}
