import {
  COMFORT_TEMP_MAX,
  COMFORT_TEMP_MIN,
  COMFORT_HUMIDITY_MAX,
  COMFORT_HUMIDITY_MIN,
} from './comfort.js';

export const names = ['Temperature', 'Humidity'],
  defaults = [
    [COMFORT_TEMP_MIN, COMFORT_TEMP_MAX],
    [COMFORT_HUMIDITY_MIN, COMFORT_HUMIDITY_MAX],
  ];
export const earliest = 1_000_000_000_000; // Fixed ranges use 13-digit epoch milliseconds.
export const factors = { minutes: 1, hours: 60, days: 1440, weeks: 10080 };
export const rolling = (amount, unit) => ({ id: amount + unit[0], type: 'rolling', amount, unit });
export const factory = [
  rolling(5, 'minutes'),
  rolling(1, 'hours'),
  rolling(6, 'hours'),
  rolling(1, 'days'),
  rolling(1, 'weeks'),
  { type: 'ytd', id: 'ytd' },
  { type: 'all', id: 'all' },
];
export const initial = {
  ranges: factory,
  home: '6h',
  limits: defaults,
  unit: 'C',
  clock: '24',
  theme: 'Auto',
  art: true,
  motion: true,
  bands: false,
};
export function rangeLabel(r, short = false) {
  if (r.type === 'fixed') return r.name;
  if (r.type === 'all') return short ? 'All' : 'All readings';
  if (r.type === 'ytd') return short ? 'YTD' : 'Year to date';
  if (short) return r.amount + { minutes: 'm', hours: 'h', days: 'd', weeks: 'w' }[r.unit];
  return r.amount + ' ' + (r.amount === 1 ? r.unit.slice(0, -1) : r.unit);
}
// A saved link can reproduce the exact interval without sharing its local name.
export function linkedRange(id) {
  if (typeof id !== 'string') return null;
  if (id === 'all' || id === 'ytd') return { type: id, id };
  const rollingMatch = id.match(/^([1-9][0-9]{0,5})([mhdw])$/);
  if (rollingMatch) {
    const n = +rollingMatch[1],
      unit = Object.keys(factors).find((k) => k[0] === rollingMatch[2]);
    if (n * factors[unit] <= 525600) return rolling(n, unit);
  }
  const fixedMatch = id.match(/^saved-([0-9]{13})-([0-9]{13})$/);
  if (!fixedMatch) return null;
  const a = +fixedMatch[1],
    b = +fixedMatch[2];
  if (a < earliest || b > Date.now() || b - a < 60000 || a % 60000 || b % 60000) return null;
  return { type: 'fixed', name: 'Shared dates', start: a, end: b, id };
}
export const toTemp = (n, unit) => (unit === 'F' ? +(n * 1.8 + 32).toFixed(5) : n);
export const toC = (n, unit) => (unit === 'F' ? (n - 32) / 1.8 : n);
export const neat = (n) => +n.toFixed(2);
export const bounds = (p) => [p.limits[0].map((n) => toTemp(n, p.unit)), p.limits[1]];
export const units = (p) => ['°' + p.unit, '%'];
export const rangeText = (k, p) => bounds(p)[k].map(neat).join('–') + units(p)[k];
export const storageKey = 'envmon.preferences.v2';
// A corrupted or obsolete preferences record must never stop the live view.
export function parsePreferences(raw) {
  if (!raw) return initial;
  try {
    const p = JSON.parse(raw);
    if (!Array.isArray(p?.ranges) || !p.ranges.length || !p.ranges.some((r) => r.id === p.home))
      return initial;
    const ranges = p.ranges.map((r) => {
      const range = linkedRange(r.id);
      if (!range) throw new Error('Invalid shortcut');
      if (range.type === 'fixed') {
        if (typeof r.name !== 'string' || !r.name.trim() || r.name.length > 36)
          throw new Error('Invalid shortcut name');
        range.name = r.name;
      }
      return range;
    });
    if (new Set(ranges.map((r) => r.id)).size !== ranges.length) return initial;
    if (
      !Array.isArray(p.limits) ||
      p.limits.length !== 2 ||
      !p.limits.every(
        (pair, k) =>
          Array.isArray(pair) &&
          pair.length === 2 &&
          pair.every(Number.isFinite) &&
          pair[0] < pair[1] &&
          pair[0] >= (k ? 0 : -100) &&
          pair[1] <= (k ? 100 : 150),
      )
    )
      return initial;
    const { home, limits, unit, clock, theme, art, motion, bands } = p;
    if (
      !['C', 'F'].includes(unit) ||
      !['12', '24'].includes(clock) ||
      !['Auto', 'Light', 'Dark'].includes(theme) ||
      ![art, motion, bands].every((v) => typeof v === 'boolean')
    )
      return initial;
    return { ranges, home, limits, unit, clock, theme, art, motion, bands };
  } catch {
    return initial;
  }
}
export function preferences() {
  try {
    return parsePreferences(localStorage.getItem(storageKey));
  } catch {
    return initial;
  }
}
export function localInput(time) {
  const date = new Date(time);
  return new Date(time - date.getTimezoneOffset() * 60000).toISOString().slice(0, 16);
}
export function parseLocal(text) {
  const n = Date.parse(text);
  return Number.isFinite(n) && localInput(n) === text ? n : NaN;
}
export function digits(x, k, p, places = 1) {
  const [a, b] = bounds(p)[k];
  let n = places;
  const classify = (v) => (v < a ? -1 : v > b ? 1 : 0);
  while (n < 5 && classify(x) !== classify(+x.toFixed(n))) n++;
  return x.toFixed(n);
}
export const fmt = (x, k, p, places = 1) => digits(x, k, p, places) + units(p)[k];
const two = (n) => String(n).padStart(2, '0');
const months = 'Jan Feb Mar Apr May Jun Jul Aug Sep Oct Nov Dec'.split(' ');
export function stamp(t, kind = 'time', clock = '24') {
  const d = new Date(t),
    h = d.getHours();
  const time = (clock === '12' ? h % 12 || 12 : two(h)) + ':' + two(d.getMinutes()),
    day = d.getDate() + ' ' + months[d.getMonth()];
  const suffix = clock === '12' ? (h >= 12 ? ' pm' : ' am') : '';
  const detail = time + (d.getSeconds() ? ':' + two(d.getSeconds()) : '') + suffix;
  const year = d.getFullYear() !== new Date().getFullYear() ? ' ' + d.getFullYear() : '';
  return kind === 'time'
    ? time + suffix
    : kind === 'seconds'
      ? detail
      : kind === 'date'
        ? day
        : kind === 'short'
          ? day + year + '  ' + time + suffix
          : day + year + '  ' + detail;
}
export const tone = (p, limits) =>
  p[0] == null
    ? 'missing'
    : p[0] < limits[0][0] || p[0] > limits[0][1]
      ? 'temp'
      : p[1] < limits[1][0] || p[1] > limits[1][1]
        ? 'hum'
        : 'ok';
export function description(point, p) {
  const limits = bounds(p);
  if (point[0] == null) return 'No reading';
  return (
    [0, 1]
      .map((k) =>
        point[k] < limits[k][0]
          ? names[k] + ' below ' + neat(limits[k][0]) + units(p)[k]
          : point[k] > limits[k][1]
            ? names[k] + ' above ' + neat(limits[k][1]) + units(p)[k]
            : '',
      )
      .filter(Boolean)
      .join(', ') || 'Comfortable'
  );
}
export function metrics(all, limits, unit) {
  const data = all.filter((p) => p[0] !== null),
    n = data.length;
  if (!n) return null;
  const pct = (q) => (100 * q) / n;
  const both = pct(data.filter((row) => tone(row, limits) === 'ok').length);
  return {
    n,
    both,
    last: data.at(-1),
    missing: all.length - n,
    by: [0, 1].map((k) => {
      const vals = data.map((p) => p[k]),
        mean = (arr) => arr.reduce((a, b) => a + b, 0) / arr.length;
      const avg = mean(vals),
        dev = Math.sqrt(vals.reduce((a, x) => a + (x - avg) ** 2, 0) / Math.max(n - 1, 1));
      const low = data.reduce((a, b) => (b[k] < a[k] ? b : a)),
        high = data.reduce((a, b) => (b[k] > a[k] ? b : a));
      const span = Math.max(1, Math.floor(n / 5)),
        l = mean(vals.slice(0, span)),
        r = mean(vals.slice(-span));
      const first = k ? l : toC(l, unit),
        last = k ? r : toC(r, unit);
      return {
        avg,
        low,
        high,
        dev,
        pct: pct(vals.filter((v) => v >= limits[k][0] && v <= limits[k][1]).length),
        trend:
          Math.abs(last - first) < (Math.abs(first) < 0.001 ? (k ? 2 : 0.5) : Math.abs(first) * 0.005)
            ? 'Stable'
            : last > first
              ? 'Rising'
              : 'Falling',
      };
    }),
  };
}
export function extra([value, h], p) {
  const t = toC(value, p.unit);
  const w = (17.27 * t) / (237.7 + t) + Math.log(h / 100);
  const feels =
    t > 26.6
      ? -8.784695 +
        1.61139411 * t +
        2.338549 * h -
        0.14611605 * t * h -
        0.012308094 * t * t -
        0.016424828 * h * h +
        0.002211732 * t * t * h +
        0.00072546 * t * h * h -
        0.000003582 * t * t * h * h
      : null;
  return {
    dew: h > 0 ? toTemp((237.7 * w) / (17.27 - w), p.unit) : null,
    feels: feels == null ? null : toTemp(feels, p.unit),
  };
}
export const percent = (n) =>
  n >= 99.5 && n < 100 ? '>99%' : n > 0 && n < 0.5 ? '<1%' : Math.round(n) + '%';
export function buckets(data, count, limits) {
  const size = Math.min(count, data.length);
  return Array.from({ length: size }, (_, i) => {
    const from = Math.floor((i * data.length) / size),
      to = Math.floor(((i + 1) * data.length) / size);
    const counts = { missing: 0, temp: 0, hum: 0, ok: 0 };
    let heat = 0;
    for (let j = from; j < to; j++) {
      const row = data[j];
      counts[tone(row, limits)]++;
      if (row[0] != null) heat += row[0];
    }
    const n = to - from - counts.missing;
    const [a, b] = limits[0];
    return {
      counts,
      offset: n ? Math.min(1, Math.max(-1, (0.5 - (heat / n - a) / (b - a)) * 1.6)) : 0,
    };
  });
}
