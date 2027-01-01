import { useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { names, stamp, fmt } from './model.js';

import { nearest } from './readings';

function useWidth(ref) {
  const [width, setWidth] = useState(640);
  useLayoutEffect(() => {
    if (!ref.current) return;
    const read = () => {
      if (ref.current) setWidth(Math.round(ref.current.clientWidth));
    };
    read();
    const observer = new ResizeObserver(read);
    observer.observe(ref.current);
    return () => observer.disconnect();
  }, []);
  return width;
}
export function timeLabels(data, width, clock) {
  const a = data[0][2],
    b = data.at(-1)[2],
    m = (b - a) / 60000;
  if (a === b) return [{ x: 0, label: stamp(a, 'seconds', clock) }];
  const unit = m <= 7 ? 'seconds' : m > 2300 ? 'date' : 'time';
  const wide = width > 445;
  let divisions = width > 710 ? 6 : width > 400 ? 4 : 3;
  if (Math.abs(m - 360) < 2) divisions = wide ? 6 : 3;
  if (Math.abs(m - 1440) < 2) divisions = wide ? 6 : 4;
  if (Math.abs(m - 10080) < 5) divisions = width > 490 ? 7 : 4;
  if (Math.abs(m - 5) < 1 && width > 365) divisions = 5;
  const raw = Array.from({ length: divisions + 1 }, (_, i) => a + ((b - a) * i) / divisions);
  const candidates = raw.map((t, i) => {
    const rounded = unit === 'date' ? 86400000 : unit === 'seconds' ? 1000 : 60000;
    const time = i > 0 && i < divisions ? Math.round(t / rounded) * rounded : t;
    const label = stamp(time, unit, clock);
    return { x: (time - a) / (b - a), label };
  });
  const first = candidates[0],
    last = candidates.at(-1),
    slots = [first];
  const size = (t) => t.label.length * 7;
  let edge = size(first);
  for (const t of candidates.slice(1, -1)) {
    const half = size(t) / 2,
      pos = t.x * width;
    if (
      pos - half < edge + 8 ||
      pos + half > width - size(last) - 8 ||
      t.label === slots.at(-1).label ||
      t.label === last.label
    )
      continue;
    slots.push(t);
    edge = pos + half;
  }
  return [...slots, last];
}
function dataPath(d, k, x, y, width) {
  const paths = [],
    singles = [];
  let run = [];
  function finish() {
    if (!run.length) return;
    if (run.length === 1) singles.push(run[0]);
    else {
      const group = Math.ceil(run.length / Math.max(32, width * 0.2));
      const output = [];
      for (let i = 0; i < run.length; i += group) {
        const chunk = run.slice(i, i + group);
        const lo = chunk.reduce((p, n) => (d[p][k] < d[n][k] ? p : n));
        const hi = chunk.reduce((p, n) => (d[p][k] > d[n][k] ? p : n));
        output.push(Math.min(lo, hi));
        if (hi !== lo) output.push(Math.max(lo, hi));
      }
      const idx = [run[0], ...output, run.at(-1)];
      paths.push('M' + idx.map((i) => x(i).toFixed(2) + ',' + y(d[i][k]).toFixed(2)).join('L'));
    }
    run = [];
  }
  for (let i = 0; i < d.length; i++)
    if (d[i][k] == null) finish();
    else run.push(i);
  finish();
  return { path: paths.join(' '), singles };
}
const clamp = (v, l, h) => Math.max(l, Math.min(v, h));
export default function Plot({
  k,
  data,
  stats,
  selected,
  inspect,
  pin,
  pinned,
  reset,
  pan,
  zoom,
  bands,
  mobile,
  prefs,
  limits,
  axis = true,
}) {
  const ref = useRef(),
    drag = useRef(null),
    touch = useRef(new Map());
  const width = useWidth(ref);
  const [selection, select] = useState(null);
  const first = 0,
    last = data.length - 1;
  const top = 14,
    bottom = mobile ? 107 : width > 680 ? 164 : 139;
  const left = 5,
    right = Math.max(24, width - 42),
    W = right - left;
  const low = stats.low[k],
    high = stats.high[k];
  const [lo, hi] = limits[k];
  const min = bands ? Math.min(lo, low) : low,
    max = bands ? Math.max(hi, high) : high;
  const unit =
    [0.1, 0.2, 0.5, 1, 2, 3, 4, 5, 8, 10, 15, 20, 25, 40, 50, 80, 100].find(
      (s) => s * (mobile ? 3.8 : 4.2) >= max - min,
    ) ?? Math.ceil((max - min) / 4);
  let lower = Math.floor(min / unit + 0.0001) * unit,
    upper = Math.ceil(max / unit - 0.0001) * unit;
  if (upper - lower < 2 * unit) {
    lower -= unit;
    upper += unit;
  }
  const allTicks = Array.from(
    { length: Math.round((upper - lower) / unit) + 1 },
    (_, i) => lower + i * unit,
  );
  const ticks =
    mobile && allTicks.length > 4
      ? [allTicks[0], allTicks[Math.floor(allTicks.length / 2)], allTicks.at(-1)]
      : allTicks;
  const from = data[0][2],
    span = data[last][2] - from;
  const position = (time) => left + W * (span ? clamp((time - from) / span, 0, 1) : 0);
  const x = (i) => position(data[i][2]);
  const y = (v) => bottom - ((v - lower) / (upper - lower)) * (bottom - top);
  const shape = useMemo(() => dataPath(data, k, x, y, W), [data, k, W, lower, upper, bottom]);
  const labels = timeLabels(data, W, prefs.clock);
  const at = (clientX) =>
    nearest(
      data,
      from + span * clamp((clientX - ref.current.getBoundingClientRect().left - left) / W, 0, 1),
    );
  const index = (evt) => at(evt.clientX);
  const current = selected == null ? last : clamp(selected, 0, last);
  const desc = (i) =>
    stamp(data[i][2], 'full', prefs.clock) +
    ' ' +
    (data[i][0] == null ? 'No reading' : fmt(data[i][0], 0, prefs) + ' ' + fmt(data[i][1], 1, prefs));
  const down = (e) => {
    if (e.button !== 0) return;
    ref.current.setPointerCapture?.(e.pointerId);
    touch.current.set(e.pointerId, e.clientX);
    if (touch.current.size === 2) {
      const [a, b] = Array.from(touch.current.values());
      drag.current = { pinch: Math.abs(a - b), center: data[at((a + b) / 2)][2] };
    } else
      drag.current = { start: data[index(e)][2], sx: e.clientX, move: e.shiftKey, kind: e.pointerType };
  };
  const move = (e) => {
    const p = drag.current;
    if (touch.current.has(e.pointerId)) touch.current.set(e.pointerId, e.clientX);
    if (p?.pinch != null) return;
    if (p && mobile && p.kind === 'touch') {
      if (Math.abs(e.clientX - p.sx) > 5) {
        p.moved = true;
        inspect(index(e), true);
      }
      return;
    }
    if (p && p.kind !== 'touch' && Math.abs(e.clientX - p.sx) > 4 && !p.move) {
      select([p.start, data[index(e)][2]]);
      return;
    }
    if (!pinned && !p?.move && (p || e.pointerType !== 'touch')) inspect(index(e));
  };
  const up = (e) => {
    const p = drag.current;
    drag.current = null;
    select(null);
    if (p?.pinch != null && touch.current.size === 2) {
      const [a, b] = Array.from(touch.current.values());
      const n = Math.max(2, Math.round((last * p.pinch) / Math.max(1, Math.abs(a - b))));
      const center = nearest(data, p.center);
      zoom(center - n / 2, center + n / 2);
    } else if (p) {
      const finish = index(e);
      const start = nearest(data, p.start);
      if (mobile && p.kind === 'touch') {
        if (p.moved) inspect(finish, true);
        else if (pinned && Math.abs(x(current) - x(finish)) < 10) inspect(null);
        else inspect(finish, true);
      } else if (p.move && Math.abs(e.clientX - p.sx) > 4) pan(start - finish);
      else if (p.kind === 'touch' && Math.abs(e.clientX - p.sx) > 15) pan(start - finish);
      else if (Math.abs(e.clientX - p.sx) > 5 && Math.abs(finish - start) >= 2)
        zoom(Math.min(start, finish), Math.max(start, finish));
      else pin(finish);
    }
    touch.current.delete(e.pointerId);
  };
  useEffect(() => {
    const el = ref.current;
    function wheel(e) {
      if (!e.altKey && !e.ctrlKey && !e.metaKey) return;
      e.preventDefault();
      const i = index(e),
        z = e.deltaY < 0 ? 0.65 : 1.55;
      zoom(i - i * z, i + (last - i) * z);
    }
    el.addEventListener('wheel', wheel, { passive: false });
    return () => el.removeEventListener('wheel', wheel);
  });
  function key(e) {
    const jump = e.shiftKey ? Math.max(1, Math.round(last / 20)) : 1;
    const pos = {
      ArrowLeft: current - jump,
      ArrowRight: current + jump,
      ArrowDown: current - jump,
      ArrowUp: current + jump,
      Home: 0,
      End: last,
    };
    if (Object.hasOwn(pos, e.key)) {
      e.preventDefault();
      inspect(clamp(pos[e.key], first, last), false);
    } else if (['Enter', ' '].includes(e.key)) {
      e.preventDefault();
      pin(current);
    } else if (e.key === 'Escape') {
      e.preventDefault();
      inspect(null, false);
    } else if (e.key === '+' || e.key === '=') {
      e.preventDefault();
      zoom(current - last / 4, current + last / 4);
    } else if (e.key === '-') {
      e.preventDefault();
      zoom(current - last, current + last);
    }
  }
  const axisY = bottom + 26;
  return (
    <div
      ref={ref}
      className={'plot ' + (k ? 'humidity' : 'temperature')}
      tabIndex={0}
      role="slider"
      aria-orientation="horizontal"
      aria-valuemin={0}
      aria-valuemax={last}
      aria-valuenow={current}
      aria-valuetext={desc(current)}
      aria-label={names[k] + ' history'}
      aria-describedby="plotHelp"
      onKeyDown={key}
      onFocus={(e) => {
        if (e.target.matches(':focus-visible') && selected === null) inspect(last);
      }}
      onBlur={() => {
        if (!pinned) inspect(null);
      }}
      onPointerDown={down}
      onPointerMove={move}
      onPointerLeave={() => {
        if (!pinned && !drag.current) inspect(null);
      }}
      onPointerCancel={(e) => {
        touch.current.delete(e.pointerId);
        drag.current = null;
        select(null);
      }}
      onPointerUp={up}
      onDoubleClick={mobile ? undefined : reset}
    >
      <svg
        width="100%"
        height={axis ? axisY + 8 : bottom + 12}
        viewBox={'0 0 ' + width + ' ' + (axis ? axisY + 8 : bottom + 12)}
        aria-hidden="true"
      >
        {bands && (
          <rect x={left} y={y(hi)} width={W} height={y(lo) - y(hi)} fill="var(--ok)" opacity=".08" />
        )}
        {ticks.map((v, i) => (
          <g key={i}>
            <line
              x1={left}
              x2={right}
              y1={y(v)}
              y2={y(v)}
              stroke="var(--rule)"
              strokeDasharray={i ? '3 4' : undefined}
            />
            <text x={width - 1} y={y(v) + 4} textAnchor="end">
              {+v.toFixed(1)}
              {k ? '%' : '°'}
            </text>
          </g>
        ))}
        {axis &&
          labels.map(({ x: f, label }, i) => (
            <text
              key={i}
              x={left + f * W}
              y={axisY}
              textAnchor={f === 0 ? 'start' : f === 1 ? 'end' : 'middle'}
            >
              {label}
            </text>
          ))}
        <path
          d={shape.path}
          stroke="var(--trace)"
          fill="none"
          strokeWidth={mobile ? 2.15 : 2.4}
          strokeLinejoin="bevel"
        />
        {shape.singles.map((i) => (
          <rect
            data-isolated=""
            key={i}
            x={x(i) - 3}
            y={y(data[i][k]) - 3}
            width="6"
            height="6"
            fill="var(--trace)"
          />
        ))}
        {selected !== null && (
          <line
            x1={x(current)}
            x2={x(current)}
            y1={top - 5}
            y2={bottom + 5}
            stroke="var(--fg)"
            strokeDasharray="3 3"
            opacity=".65"
          />
        )}
        {data[current][k] != null && (
          <rect
            x={x(current) - 4.5}
            y={y(data[current][k]) - 4.5}
            width="9"
            height="9"
            stroke="var(--surface)"
            strokeWidth="1.5"
            fill="var(--trace)"
          />
        )}
        {selection && (
          <rect
            x={Math.min(...selection.map(position))}
            y={top}
            width={Math.abs(position(selection[0]) - position(selection[1]))}
            height={bottom - top}
            fill="var(--blue)"
            opacity=".13"
          />
        )}
      </svg>
    </div>
  );
}
