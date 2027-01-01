import { useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { useReadings } from './useReadings';
import { details, parseWindow, zoomWindow } from './readings';
import {
  ChevronLeft,
  ChevronRight,
  ZoomIn,
  ZoomOut,
  RotateCcw,
  Info,
  AlignVerticalSpaceAround,
} from 'lucide-react';
import { fmt, names, bounds, linkedRange, preferences, storageKey } from './model.js';
import { Icon, Header, Plate, Details, Ranges, Help } from './Overview';
import Plot from './Plot.jsx';
import Settings from './Settings.jsx';

const narrow = matchMedia('(max-width:760px)');
const darkSystem = matchMedia('(prefers-color-scheme:dark)');
function useMediaQuery(query) {
  const [match, update] = useState(query.matches);
  useEffect(() => {
    const listen = () => update(query.matches);
    query.addEventListener('change', listen);
    return () => query.removeEventListener('change', listen);
  }, [query]);
  return match;
}
function readRoute(prefs) {
  const args = new URLSearchParams(location.hash.slice(1));
  const view = args.get('settings');
  const requested = args.get('range');
  const range = prefs.ranges.find((r) => r.id === requested) ?? linkedRange(requested);

  return {
    page: ['ranges', 'comfort', 'display'].includes(view) ? view : '',
    id: range?.id ?? prefs.home,
    win: range ? parseWindow(args.get('zoom')) : null,
  };
}
function saveRoute(route, method = 'replaceState') {
  const args = new URLSearchParams({ range: route.id });

  if (route.win) args.set('zoom', route.win.join('-'));
  if (route.page) args.set('settings', route.page);
  try {
    history[method](null, '', '#' + args);
  } catch {}
}

function Feedback({ restricted, error, loading, zoomed, reset, retry }) {
  if (restricted)
    return (
      <section className="empty" role="alert">
        <h3>Access denied</h3>
        <p>You don’t have access to these readings.</p>
      </section>
    );
  if (loading)
    return (
      <section aria-busy="true" role="status" className="loading">
        <span className="sr">Loading readings</span>
        <div />
      </section>
    );
  return (
    <section className="empty" role={error ? 'alert' : 'status'}>
      <h3>{error ? 'Couldn’t load readings' : 'No readings in this period'}</h3>
      <p>{error ? 'Check the connection and try again.' : 'Try a different time range.'}</p>
      {error && (
        <button className="primary" onClick={retry}>
          Try again
        </button>
      )}
      {zoomed && <button onClick={reset}>Show full range</button>}
    </section>
  );
}

export default function App() {
  const [prefs, setPrefs] = useState(preferences);
  const [route, setRoute] = useState(() => readRoute(prefs));
  const mobile = useMediaQuery(narrow),
    dark = useMediaQuery(darkSystem);
  const [selection, select] = useState(null);
  const [help, setHelp] = useState(false),
    [toast, setToast] = useState('');
  const [conflict, setConflict] = useState(false);
  const timeout = useRef();
  const saved = prefs.ranges.find((r) => r.id === route.id);
  const range = saved ?? linkedRange(route.id) ?? prefs.ranges[0];
  const chartPrefs = saved ? prefs : { ...prefs, ranges: [range, ...prefs.ranges] };
  const limits = useMemo(() => bounds(prefs), [prefs.limits, prefs.unit]);
  const feed = useReadings(range, route.win, prefs.unit);
  const { data, all, current, raw, offline, aggregate, error, loading, restricted, retry } = feed;
  const stats = useMemo(
    () => details(data, limits, prefs, aggregate),
    [data, limits, prefs, aggregate],
  );
  const zoomed = Boolean(route.win);
  const period = zoomed || range.type === 'fixed';
  const index = selection ? data.findIndex((row) => row[2] === selection.time) : -1;
  const selected = index < 0 ? null : index;
  const pinned = selected != null && selection.lock;
  // Use one complete sample for the card, timestamp, precision and derived values.
  const latest = period ? null : raw && current && raw[2] >= current[2] ? raw : current;
  const point = data[selected] ?? latest ?? stats?.last;
  function inspect(i, lock = false) {
    select(data[i] ? { time: data[i][2], lock } : null);
  }
  function change(updates) {
    select(null);
    setRoute((old) => ({ ...old, ...updates }));
  }
  function notify(message) {
    setToast(message);
    clearTimeout(timeout.current);
    timeout.current = setTimeout(() => setToast(''), 2500);
  }
  function apply(changes, note, id) {
    const next = { ...prefs, ...changes };
    setPrefs(next);
    if (id) change({ id, win: null });
    try {
      localStorage.setItem(storageKey, JSON.stringify(next));
      if (note) notify(note);
    } catch {
      notify('Changes apply only until you reload this page.');
    }
  }

  const reset = () => change({ win: null });
  const first = feed.extent.first?.[2],
    last = feed.extent.last?.[2];
  function zoom(a, b) {
    if (data.length < 2 || all.length < 2) return;
    const end = data.length - 1;
    const time = (i) => {
      const begin = stats?.first?.[2] ?? data[0][2],
        stop = stats?.last?.[2] ?? data[end][2];
      if (i < 0 || i > end) return begin + ((stop - begin) * i) / end;
      if (Math.round(i) === 0) return begin;
      if (Math.round(i) === end) return stop;
      return data[Math.round(i)][2];
    };
    change({ win: zoomWindow([first, last], time(a), time(b)) });
  }
  function pan(delta) {
    if (!zoomed || !all.length) return;
    const [a, b] = route.win;
    const shift = ((b - a) * delta) / Math.max(1, data.length - 1);
    change({ win: zoomWindow([first, last], a + shift, b + shift) });
  }
  function zoomAround(scale) {
    if (scale > 1 && route.win) {
      const [start, end] = route.win;
      const middle = selected === null ? (start + end) / 2 : data[selected][2];
      const half = ((end - start) * scale) / 2;
      change({ win: zoomWindow([first, last], middle - half, middle + half) });
      return;
    }
    if (!data.length) return;
    const i = selected ?? (data.length - 1) / 2;
    const offset = ((data.length - 1) * scale) / 2;
    zoom(i - offset, i + offset);
  }
  function page(next) {
    const newState = { ...route, page: next };
    if (!route.page && next) saveRoute(newState, 'pushState');
    setToast('');
    setRoute(newState);
    select(null);
    window.scrollTo(0, 0);
  }
  useEffect(() => {
    const restore = () => {
      setRoute(readRoute(preferences()));
      select(null);
    };
    const sync = (e) => {
      if (e.key !== storageKey) return;
      if (route.page) setConflict(true);
      else setPrefs(preferences());
    };
    window.addEventListener('hashchange', restore);
    window.addEventListener('storage', sync);
    return () => {
      window.removeEventListener('hashchange', restore);
      window.removeEventListener('storage', sync);
    };
  }, [route.page]);
  useEffect(() => () => clearTimeout(timeout.current), []);
  useLayoutEffect(() => saveRoute(route), [route]);
  useLayoutEffect(() => {
    const night = prefs.theme === 'Auto' ? dark : prefs.theme === 'Dark';
    document.documentElement.dataset.mode = night ? 'dark' : 'light';
    document.documentElement.dataset.colorMode = night ? 'dark' : 'light';
    document.documentElement.toggleAttribute('data-still', !prefs.motion);
    document.title = route.page
      ? 'Envmon settings'
      : (current && !offline && !restricted ? fmt(current[0], 0, prefs) + '  ' : '') + 'Envmon';
  }, [dark, prefs, offline, restricted, current, route.page]);
  useEffect(() => {
    const key = (e) => {
      if (
        e.ctrlKey ||
        e.altKey ||
        e.metaKey ||
        e.target.matches('input,select,textarea,[contenteditable]') ||
        help ||
        route.page
      )
        return;
      if (/^[1-9]$/.test(e.key) && chartPrefs.ranges[+e.key - 1])
        change({ id: chartPrefs.ranges[+e.key - 1].id, win: null });
      if (e.key.toLowerCase() === 'r') reset();
      if (e.key.toLowerCase() === 'e') document.querySelector('.export')?.click();
      if (e.key === 'Escape') inspect(null);
      if (e.key === '?') setHelp(true);
    };
    window.addEventListener('keydown', key);
    return () => window.removeEventListener('keydown', key);
  });
  useLayoutEffect(() => {
    if (mobile && pinned) {
      const el = document.querySelector('.paper');
      if (el && el.getBoundingClientRect().top < 0) el.scrollIntoView({ block: 'start' });
    }
  }, [pinned, mobile, selected]);
  const hold = (i) => {
    inspect(i, true);
    document.querySelector('.dashboard')?.scrollIntoView({ block: 'start' });
  };
  const plot = {
    data,
    selected,
    inspect,
    pin: (i) => (pinned && i === selected ? inspect(null) : inspect(i, true)),
    pinned,
    reset,
    pan,
    zoom,
    mobile,
    bands: prefs.bands,
    prefs,
    limits,
  };
  return (
    <div className="envmon">
      <Header settings={!!route.page} open={() => page('ranges')} />
      {route.page ? (
        conflict ? (
          <main className="empty" role="alert">
            <h2>Settings changed in another tab</h2>
            <p>Reload the saved settings to continue.</p>
            <button
              className="primary"
              onClick={() => {
                setPrefs(preferences());
                setConflict(false);
              }}
            >
              Reload settings
            </button>
          </main>
        ) : (
          <Settings
            {...{ prefs, apply, page: route.page, go: page }}
            close={() => page('')}
            help={() => setHelp(true)}
          />
        )
      ) : (
        <>
          {!restricted && (offline || (error && stats) || (feed.metricsError && stats)) && (
            <div className="notice" role="alert">
              <span>
                {offline
                  ? 'Sensor offline.'
                  : error
                    ? 'History couldn’t refresh.'
                    : 'Full statistics unavailable.'}{' '}
                {offline || error
                  ? 'Showing the last available readings.'
                  : 'Using the plotted readings.'}
              </span>
              <button onClick={retry}>Reconnect</button>
            </div>
          )}
          <main className="dashboard">
            {point && !restricted ? (
              <Plate
                {...{
                  data,
                  prefs,
                  limits,
                  point,
                  selected,
                  pinned,
                  clear: () => inspect(null),
                  offline,
                  mobile,
                  period,
                  hourly: stats?.hourly,
                }}
              />
            ) : loading && !restricted ? (
              <div className="loading" aria-hidden="true">
                <div />
              </div>
            ) : (
              <section className="plate plain">
                <h1>{period ? 'Saved period' : 'Room readings'}</h1>
                <p>{restricted ? 'Access denied' : error ? 'Readings unavailable' : 'No readings'}</p>
              </section>
            )}
            <section className="history">
              <div className="line history-head">
                <h2>History</h2>
                <div className="tools">
                  <Icon
                    label="Show comfort bands"
                    aria-pressed={prefs.bands}
                    icon={AlignVerticalSpaceAround}
                    onClick={() => apply({ bands: !prefs.bands })}
                  />
                  <Icon
                    label="Zoom out"
                    icon={ZoomOut}
                    onClick={() => zoomAround(2)}
                    disabled={!zoomed || all.length < 2}
                  />
                  <Icon
                    label="Zoom in"
                    icon={ZoomIn}
                    onClick={() => zoomAround(0.5)}
                    disabled={data.length <= 2 || all.length < 2}
                  />
                </div>
              </div>
              <Ranges
                prefs={chartPrefs}
                id={range.id}
                pick={(id) => change({ id, win: null })}
                edit={() => page('ranges')}
              />
              {zoomed && (
                <div className="line pan">
                  <button onClick={reset}>
                    <RotateCcw size={15} />
                    Reset zoom
                  </button>
                  <div className="tools">
                    <Icon
                      icon={ChevronLeft}
                      label="Earlier readings"
                      disabled={!all.length || route.win[0] <= first}
                      onClick={() => pan(-Math.max(1, data.length / 2))}
                    />
                    <Icon
                      icon={ChevronRight}
                      label="Later readings"
                      disabled={!all.length || route.win[1] >= last}
                      onClick={() => pan(Math.max(1, data.length / 2))}
                    />
                  </div>
                </div>
              )}
              <span className="sr" id="plotHelp">
                Use the arrow keys to inspect readings. Enter holds a reading. Escape clears it.
              </span>
              {stats && !restricted ? (
                <>
                  <div className="plots">
                    {[0, 1].map((k) => (
                      <div className="chart" key={k}>
                        {!mobile && (
                          <div className="line caption">
                            <span className="measure">
                              <i className={k ? 'hum' : 'temp'} />
                              {names[k]}
                            </span>
                          </div>
                        )}
                        <Plot {...plot} k={k} stats={stats.by[k]} axis={k === 1} />
                      </div>
                    ))}
                  </div>
                  <Details {...{ data, stats, prefs, limits, hold, latest }} />
                </>
              ) : (
                <Feedback {...{ restricted, error, loading, zoomed, reset, retry }} />
              )}
            </section>
          </main>
          <footer>
            <span>
              {restricted
                ? 'Access denied'
                : offline
                  ? 'Offline'
                  : current
                    ? 'Sensor online'
                    : 'Connecting…'}
            </span>
            <button onClick={() => setHelp(true)}>
              <Info size={16} />
              Chart help
            </button>
          </footer>
        </>
      )}
      {help && <Help prefs={prefs} close={() => setHelp(false)} />}
      <div className="sr" role="status">
        {toast}
      </div>
      {toast && (
        <div aria-hidden="true" className="toast">
          {toast}
        </div>
      )}
    </div>
  );
}
