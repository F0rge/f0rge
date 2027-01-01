import { useEffect, useMemo, useState } from 'react';
import { reading, stale, timeline, endpoints, apiInterval, historySnapshot } from './readings';

const empty = { data: null, error: null, loading: true };
const denied = (status) => status === 401 || status === 403;

async function fetchJSON(url, signal) {
  const response = await fetch(url, { signal, cache: 'no-store' });
  if (!response.ok) throw Object.assign(new Error(), { status: response.status });
  const data = await response.json();
  if (!data || typeof data !== 'object') throw new Error('Invalid data');
  return data;
}

async function fetchHistory(id, signal) {
  const interval = apiInterval(id);
  const range = encodeURIComponent(interval);
  const [rows, aggregate] = await Promise.all([
    fetchJSON('/api/historical-data?range=' + range, signal),
    fetchJSON('/api/average-metrics?range=' + range, signal).catch((error) => {
      if (denied(error.status) || signal.aborted) throw error;
      return null;
    }),
  ]);
  return historySnapshot(interval, rows, aggregate);
}

// Keep the last good response during transient failures, never across URLs or
// permission changes. A poll cannot overtake the previous request.
function useFeed(url, delay, retry, read = fetchJSON) {
  const [feed, setFeed] = useState(empty);
  useEffect(() => {
    if (!url) return;
    let active = true,
      timer,
      request;
    const stop = () => {
      clearTimeout(timer);
      request?.abort();
      request = null;
    };
    async function load() {
      stop();
      if (document.hidden) return;
      const controller = new AbortController();
      request = controller;
      const timeout = setTimeout(() => controller.abort(), 15000);
      try {
        const data = await read(url, controller.signal);
        if (active && request === controller) setFeed({ url, data, loading: false, error: null });
      } catch (error) {
        if (active && request === controller)
          setFeed((old) => ({
            url,
            loading: false,
            error: error.status || 'network',
            data: old.url === url && !denied(error.status) ? old.data : null,
          }));
      } finally {
        clearTimeout(timeout);
        if (active && request === controller) timer = setTimeout(load, delay);
      }
    }
    load();
    document.addEventListener('visibilitychange', load);
    window.addEventListener('online', load);
    return () => {
      active = false;
      stop();
      document.removeEventListener('visibilitychange', load);
      window.removeEventListener('online', load);
    };
  }, [url, delay, retry, read]);
  return feed.url === url ? feed : empty;
}
export function useReadings(range, win, unit) {
  const [refresh, setRefresh] = useState(0);
  const sensor = useFeed('/api/sensor-data', 5000, refresh);
  const live = useFeed('/api/live-reading', 3000, refresh);
  const fast = range.id === '5m';
  const history = useFeed(range.id, fast ? 5000 : 30000, refresh, fetchHistory);
  const zoom = useFeed(win ? 'saved-' + win.join('-') : null, 30000, refresh, fetchHistory);
  const current = useMemo(() => reading(sensor.data, unit), [sensor.data, unit]);
  const raw = useMemo(() => reading(live.data, unit), [live.data, unit]);
  const feed = win ? zoom : history;
  const offline = !!sensor.error || (!sensor.loading && stale(sensor.data));
  const tip = fast && !offline ? current : null;
  const all = useMemo(() => timeline(history.data?.rows || [], unit, tip), [history.data, unit, tip]);
  const series = useMemo(() => timeline(zoom.data?.rows || [], unit), [zoom.data, unit]);
  const restricted = [sensor, live, history, feed].some((f) => denied(f.error));
  return {
    all,
    extent: endpoints(all, history.data?.aggregate, unit),
    data: win ? series : all,
    aggregate: feed.data?.aggregate,
    offline,
    current,
    raw: !offline && !live.error && raw && Date.now() - raw[2] < 60000 ? raw : null,
    loading: feed.loading,
    restricted,
    error: feed.error,
    metricsError: Boolean(feed.data && !feed.data.aggregate),
    retry: () => setRefresh((n) => n + 1),
  };
}
