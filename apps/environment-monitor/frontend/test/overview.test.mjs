import test from 'node:test';
import assert from 'node:assert/strict';
import {
  initial,
  defaults,
  linkedRange,
  parsePreferences,
  bounds,
  rangeLabel,
  localInput,
  parseLocal,
  description,
  percent,
  digits,
  extra,
  buckets,
} from '../src/model.js';
import {
  reading,
  timeline,
  nearest,
  details,
  stale,
  zoomWindow,
  parseWindow,
  endpoints,
  apiInterval,
  historySnapshot,
} from '../src/readings.js';

const base = Date.UTC(2025, 9, 13, 9);
const point = (seconds, temperature = 22, humidity = 51) => ({
  temperature,
  humidity,
  timestamp: new Date(base + seconds * 1000).toISOString(),
});
const saved = 'saved-' + base + '-' + (base + 86400000);

test('Only supported ranges can be restored from a URL', () => {
  for (const id of ['all', 'ytd', '1m', '90m', '1h', '6h', '365d', '52w', saved])
    assert.equal(linkedRange(id).id, id);
  for (const id of [
    null,
    '',
    '2.3d',
    '53w',
    '366d',
    '00m',
    '6000000h',
    'ytd&range=1w',
    'saved-' + base + '-' + base,
  ])
    assert.equal(linkedRange(id), null);
  assert.equal(rangeLabel(linkedRange('3h')), '3 hours');
  assert.equal(rangeLabel(linkedRange(saved)), 'Shared dates');
});

test('Local date inputs round-trip in the current time zone', () => {
  for (const t of [base, Date.UTC(2025, 0, 15, 12), Date.UTC(2025, 6, 9, 1)])
    assert.equal(parseLocal(localInput(t)), t);
  assert.ok(Number.isNaN(parseLocal('2025-02-31T12:00')));
  assert.ok(Number.isNaN(parseLocal('')));
});

test('Preferences validate and reconstruct ranges from IDs, keeping local names off shared links', () => {
  const p = {
    ...initial,
    home: saved,
    unit: 'F',
    ranges: [{ ...linkedRange(saved), name: 'Trip' }, linkedRange('3h')],
  };
  assert.deepEqual(parsePreferences(JSON.stringify(p)), p);
  for (const invalid of [
    '{',
    'null',
    JSON.stringify({ ...initial, limits: [null, []] }),
    JSON.stringify({ ...initial, ranges: [null] }),
    JSON.stringify({ ...p, home: '3w' }),
    JSON.stringify({ ...p, unit: 'kelvin' }),
  ]) {
    assert.deepEqual(parsePreferences(invalid), initial);
  }
});

test('Invalid and expired sensor readings never masquerade as fresh measurements', () => {
  assert.equal(reading({ temperature: 0, humidity: 0, last_update: '' }, 'C'), null);
  assert.equal(reading({ ...point(0), humidity: null }, 'C'), null);
  const item = { last_update: point(0).timestamp, status: 'connected', temperature: 0, humidity: 0 };
  assert.equal(stale(item, base + 59999), false);
  assert.equal(stale(item, base + 60000), true);
  assert.equal(stale({ ...item, status: 'error: disconnected' }, base), true);
  assert.deepEqual(reading(item, 'F'), [32, 0, base]);
});

test('Timeline preserves a single point and a single break for each outage', () => {
  const at = (t) => base + t * 1000;
  const rows = [point(0), point(5), point(5, 23), point(10), point(160), point(165)];
  const data = timeline(rows, 'C', [21, 48, at(170)]);
  assert.deepEqual(
    data.map((x) => x[2]),
    [0, 5, 10, 85, 160, 165, 170].map(at),
  );
  assert.equal(data[1][0], 23);
  assert.deepEqual(data[3], [null, null, at(85)]);
  assert.equal(nearest(data, at(54)), 3);
  assert.equal(nearest(data, at(161)), 4);
  assert.equal(timeline([point(1)], 'C').length, 1);
  assert.equal(timeline([point(1)], 'C', [21, 48, at(1)]).length, 1);
  assert.equal(buckets(data, 16, defaults).length, 7);
  assert.equal(details(data, defaults, initial).n, 6);
  assert.equal(details([], defaults, initial), null);
});

test('Raw extrema, sample counts and standard deviation survive chart decimation and °F display', () => {
  const prefs = { ...initial, unit: 'F' };
  const data = timeline([point(0, 20), point(5, 22)], 'F');
  const agg = {
    temperature_min: 18,
    temperature_max: 26,
    temperature_average: 21,
    temperature_std_dev: 2,
    humidity_min: 42,
    humidity_max: 64,
    humidity_average: 47,
    humidity_std_dev: 5,
    data_points: 1900,
    time_in_optimal_range: 55,
  };
  const full = details(data, bounds(prefs), prefs, agg);
  assert.equal(full.by[0].minimum, 64.4);
  assert.equal(full.by[0].maximum, 78.8);
  assert.equal(full.by[0].avg, 69.8);
  assert.equal(full.by[0].dev, 3.6);
  assert.equal(full.by[1].dev, 5);
  assert.equal(full.both, 55);
  assert.equal(full.n, 1900);
  const custom = {
    ...initial,
    limits: [
      [21, 23],
      [30, 70],
    ],
  };
  const estimate = details(timeline([point(0, 20), point(5, 22)], 'C'), bounds(custom), custom, agg);
  assert.equal(estimate.both, 50);
  assert.ok(estimate.estimated);
});

test('A final hourly mean cannot replace the last reading or truncate the zoom extent', () => {
  const chart = timeline([point(0), point(3600, 25)], 'C');
  const aggregate = { first_reading: point(2), last_reading: point(7019, 30), data_points: 80 };
  const { first, last, hourly } = endpoints(chart, aggregate, 'C');
  assert.ok(hourly);
  assert.equal(last[0], 30);
  assert.equal(last[2], base + 7019000);
  assert.equal(details(chart, defaults, initial, aggregate).last[0], 30);
  const zoom = zoomWindow([first[2], last[2]], base + 3600000, last[2]);
  assert.deepEqual(zoom, [base + 3600000, base + 7019000]);
  assert.deepEqual(parseWindow(zoom.join('-')), zoom);
});

test('Panning stays inside the parent window and resetting restores the full range', () => {
  assert.deepEqual(zoomWindow([0, 300000], -10000, 50000), [0, 60000]);
  assert.deepEqual(zoomWindow([0, 300000], 280000, 340000), [240000, 300000]);
  assert.equal(zoomWindow([0, 300000], 0, 400000), null);
  assert.equal(parseWindow(base + '-' + base), null);
  assert.equal(parseWindow('1-2'), null);
});

test('Rounding respects comfort boundaries and zero humidity hides unavailable dew point', () => {
  assert.equal(digits(24.01, 0, initial), '24.01');
  assert.equal(percent(99.8), '>99%');
  assert.equal(description([24.01, 50], initial), 'Temperature above 24°C');
  assert.equal(extra([22, 0], initial).dew, null);
  assert.equal(description([20, 60], initial), 'Comfortable');
});

test('Hourly history waits for exact endpoints during delayed or failed metrics requests', () => {
  const mean = [point(3600, 25)];
  for (const range of ['all', 'ytd', '8d', 'saved-' + base + '-' + (base + 86400000 * 7 + 1)]) {
    assert.throws(() => historySnapshot(range, mean, null), /exact/);
    assert.throws(() => historySnapshot(range, mean, {}), /exact/);
    const snapshot = historySnapshot(range, mean, {
      first_reading: point(3602),
      last_reading: point(7019, 30),
    });
    assert.equal(snapshot.aggregate.last_reading.temperature, 30);
    assert.deepEqual(historySnapshot(range, [], null).rows, []);
  }
  assert.deepEqual(historySnapshot('1w', mean, null).rows, mean);
  assert.deepEqual(
    historySnapshot('saved-' + base + '-' + (base + 86400000 * 7), mean, null).rows,
    mean,
  );
});

test('Year to date starts at local New Year and advances on every poll', () => {
  const clock = new Date(2026, 1, 7, 10, 20).getTime();
  const start = new Date(2026, 0, 1).getTime();
  assert.equal(apiInterval('ytd', clock), 'saved-' + start + '-' + clock);
  assert.equal(apiInterval('ytd', clock + 1000), 'saved-' + start + '-' + (clock + 1000));
  assert.equal(apiInterval('all', clock), 'all');
});
