import { defaults, factors, linkedRange, metrics, toTemp } from './model.js';

// All chart rows use [temperature, humidity, epoch milliseconds]. A null pair
// marks one interruption, not an invented number of missed sensor samples.
export function reading(item, unit) {
  const at = Date.parse(item?.timestamp ?? item?.last_update);
  if (![item?.temperature, item?.humidity, at].every(Number.isFinite)) return null;
  return [toTemp(item.temperature, unit), item.humidity, at];
}
export function stale(item, now = Date.now()) {
  const time = Date.parse(item?.last_update);
  return (
    !Number.isFinite(time) ||
    now - time >= 60000 ||
    String(item.status).startsWith('error') ||
    item.status === 'sensor not available'
  );
}

export function timeline(rows, unit, tip = null) {
  const points = [];
  for (const row of rows) {
    const point = reading(row, unit);
    if (!point || point[2] < points.at(-1)?.[2]) continue;
    if (point[2] === points.at(-1)?.[2]) points.pop();
    points.push(point);
  }
  // The 5 minute view shows the most recent reading before its batch is written.
  if (tip && tip[2] > (points.at(-1)?.[2] ?? 0)) points.push(tip);
  if (points.length < 2) return points;
  const intervals = points
    .slice(1)
    .map((p, i) => p[2] - points[i][2])
    .sort((a, b) => a - b);
  const cadence = intervals[Math.floor((intervals.length - 1) / 2)];
  const gap = Math.max(30000, 2.5 * cadence);
  const result = [points[0]];
  for (const point of points.slice(1)) {
    const prev = result.at(-1)[2];
    if (point[2] - prev > gap) result.push([null, null, Math.floor((prev + point[2]) / 2)]);
    result.push(point);
  }
  return result;
}

export function nearest(data, time) {
  let l = 0,
    r = data.length - 1;
  while (l < r) {
    const mid = (l + r) >>> 1;
    if (data[mid][2] < time) l = mid + 1;
    else r = mid;
  }
  return l > 0 && time - data[l - 1][2] < data[l][2] - time ? l - 1 : l;
}

// The device, including its UTC offset on January 1, owns calendar dates.
// Resolve on every poll so a pinned YTD tab crosses New Year automatically.
export function apiInterval(id, now = Date.now()) {
  if (id !== 'ytd') return id;
  const start = new Date(new Date(now).getFullYear(), 0, 1).getTime();
  return 'saved-' + start + '-' + Math.max(start + 1, now);
}

// Keep each chart and its statistics together. An hourly point is a mean,
// never a safe substitute for a missing period boundary. Saved windows
// include the end millisecond, unlike rolling windows.
export function historySnapshot(id, rows, aggregate) {
  if (!Array.isArray(rows)) throw new Error('Invalid history');
  const range = linkedRange(id);
  const hourly = id.startsWith('saved-')
    ? Number(id.split('-')[2]) - Number(id.split('-')[1]) > 7 * 86400000
    : range?.type !== 'rolling' || range.amount * factors[range.unit] > 7 * 1440;
  if (
    hourly &&
    rows.length &&
    (!reading(aggregate?.first_reading, 'C') || !reading(aggregate?.last_reading, 'C'))
  ) {
    throw new Error('Waiting for exact reading times');
  }
  return { rows, aggregate };
}

// The x coordinate of an hourly mean represents the start of a bucket.
// Use actual sample boundaries for the period card and the extent of zoom.
export function endpoints(data, summary, unit) {
  return {
    first: reading(summary?.first_reading, unit) ?? data[0],
    last: reading(summary?.last_reading, unit) ?? data.at(-1),
    hourly: Boolean(summary?.last_reading),
  };
}

export function details(data, limits, preferences, aggregate) {
  const stats = metrics(data, limits, preferences.unit);
  if (!stats) return null;
  if (!aggregate?.data_points) return { ...stats, chartOnly: true };
  if (aggregate.last_reading) {
    Object.assign(stats, endpoints(data, aggregate, preferences.unit));
  }
  // A live tip is sometimes newer than the last persisted batch. Use the
  // plotted values directly on full-resolution ranges that include this tip.
  if (aggregate.data_points <= stats.n) return stats;
  const fields = ['average', 'min', 'max', 'std_dev'];
  if (
    !Number.isFinite(aggregate.time_in_optimal_range) ||
    !['temperature', 'humidity'].every((name) =>
      fields.every((field) => Number.isFinite(aggregate[name + '_' + field])),
    )
  )
    return { ...stats, chartOnly: true };
  const custom = preferences.limits.some((pair, k) => pair.some((v, i) => defaults[k][i] !== v));
  const by = stats.by.map((entry, i) => {
    const name = i ? 'humidity' : 'temperature';
    const value = (key) =>
      i ? aggregate[name + '_' + key] : toTemp(aggregate[name + '_' + key], preferences.unit);
    return {
      ...entry,
      minimum: value('min'),
      maximum: value('max'),
      avg: value('average'),
      dev: aggregate[name + '_std_dev'] * (!i && preferences.unit === 'F' ? 1.8 : 1),
    };
  });
  return {
    ...stats,
    n: aggregate.data_points,
    by,
    sampled: true,
    estimated: custom,
    both: custom ? stats.both : aggregate.time_in_optimal_range,
  };
}

// Preserve actual timestamps in shared links and across background polls.
export function zoomWindow(bounds, start, end) {
  const [first, last] = bounds;
  const span = Math.min(last - first, Math.max(10000, Math.round(end - start)));
  if (span >= last - first) return null;
  const left = Math.max(first, Math.min(last - span, Math.round(start)));
  return [left, left + span];
}
export function parseWindow(value) {
  if (!/^\d{13}-\d{13}$/.test(value)) return null;
  const [start, end] = value.split('-').map(Number);
  return start < end && end <= Date.now() ? [start, end] : null;
}
