import { useEffect, useMemo, useRef, useState } from 'react';
import { ChevronDown, ChevronRight, Download, SlidersHorizontal, Check, X } from 'lucide-react';
import {
  fmt,
  digits,
  stamp,
  description,
  tone,
  extra,
  units,
  names,
  percent,
  buckets,
  rangeLabel,
  rangeText,
} from './model';
function Brand() {
  return (
    <span className="brand" role="img" aria-label="Envmon">
      <svg aria-hidden="true" viewBox="0 0 100 100" fill="none" strokeWidth="22" strokeLinecap="round">
        <path stroke="var(--blue)" d="M29 43V86" />
        <path stroke="var(--orange)" d="M71 14V57" />
      </svg>
    </span>
  );
}
export function Icon({ label, icon: Glyph, ...props }) {
  return (
    <button type="button" className="icon" title={label} aria-label={label} {...props}>
      <Glyph size={19} />
    </button>
  );
}
export function Header({ settings, open }) {
  return (
    <header className="mast">
      <Brand />
      {!settings && (
        <div className="tools">
          <a
            className="export"
            href="/api/download-data"
            download
            title="Export all readings"
            aria-label="Export CSV for all readings"
          >
            <Download size={18} />
            <span>Export CSV</span>
          </a>
          <Icon label="Settings" icon={SlidersHorizontal} onClick={open} />
        </div>
      )}
    </header>
  );
}
export function Help({ prefs, close }) {
  const ref = useRef();
  useEffect(() => {
    const dialog = ref.current;
    dialog.showModal();
    return () => dialog.close();
  }, []);
  return (
    <dialog
      aria-label="Chart help and shortcuts"
      ref={ref}
      onCancel={close}
      onClick={(e) => {
        if (e.target === ref.current) close();
      }}
    >
      <section className="help">
        <div className="line">
          <h2>Reading the charts</h2>
          <Icon label="Close" icon={X} onClick={close} />
        </div>
        <p>
          Point to a time or slide a finger along either chart to compare both readings. Tap to hold a
          time. Tap again to clear it.
        </p>
        <p>
          Pinch or drag with a mouse to zoom. Use the arrows to pan. On a keyboard, use + and − to zoom
          and R to reset.
        </p>
        <p>
          Both readings must be within your limits of {rangeText(0, prefs)} and {rangeText(1, prefs)}.
          The strip shows time in order. Green means both are in range. Orange means temperature is
          outside your limits. Blue means only humidity is outside.
        </p>
        <p>
          Missing samples appear as gaps and don’t count toward the percentage. Each section of the
          Pixel artwork rises with the average temperature in that part of the chart.
        </p>
        <h3>Keyboard shortcuts</h3>
        {[
          ['Select a time range', '1–9'],
          ['Inspect readings', '← →'],
          ['Hold a reading', 'Enter'],
          ['Clear selection', 'Esc'],
          ['Export all readings', 'E'],
        ].map(([label, key]) => (
          <div key={label} className="line key">
            <span>{label}</span>
            <kbd>{key}</kbd>
          </div>
        ))}
      </section>
    </dialog>
  );
}
export function Plate({
  data,
  prefs,
  limits,
  point,
  selected,
  pinned,
  clear,
  offline,
  mobile,
  period,
  hourly,
}) {
  const parts = useMemo(() => buckets(data.length ? data : [point], 16, limits), [data, limits, point]);
  const d = new Date(point[2]),
    weekday = d.toLocaleDateString('en-GB', { weekday: 'long' });
  const date = d.toLocaleDateString('en-GB', { day: 'numeric', month: 'long' });
  const active = selected == null ? -1 : Math.floor((selected / data.length) * parts.length);
  const status = tone(point, limits);
  const when =
    selected != null
      ? hourly
        ? 'Hourly mean'
        : 'Reading'
      : period
        ? 'Period end'
        : offline
          ? 'Last reading'
          : 'Latest';
  return (
    <section className={'plate' + (prefs.art ? '' : ' plain')} aria-label="Room readings">
      {prefs.art && (
        <div
          className="print"
          aria-hidden="true"
          style={{ gridTemplateColumns: 'repeat(' + parts.length + ', minmax(0,1fr))' }}
        >
          {parts.map((part, i) => (
            <span
              key={i}
              style={{
                backgroundPositionX: (parts.length === 1 ? 0.5 : i / (parts.length - 1)) * 100 + '%',
                transform: 'translateY(' + (part.offset * 7 - (active === i ? 4 : 0)) + '%)',
              }}
            />
          ))}
        </div>
      )}
      <h1>
        <span>
          {weekday}
          {mobile ? ', ' : ''}
        </span>
        <span>{date}</span>
      </h1>
      <div className="paper">
        <div className="measures">
          {names.map((name, k) => {
            const text = point[k] == null ? '—' : digits(point[k], k, prefs, k ? 0 : 1);
            return (
              <div key={name}>
                <span className="measure">
                  <i className={k ? 'hum' : 'temp'} />
                  {name}
                </span>
                <div className="amount">
                  <span style={{ fontSize: Math.min(1, 4 / text.length) + 'em' }}>{text}</span>
                  <span className="unit">{units(prefs)[k]}</span>
                </div>
              </div>
            );
          })}
        </div>
        <div className="moment">
          <span className="when">
            {pinned ? <Icon label="Clear selection" icon={X} onClick={clear} /> : <span>{when}</span>}
            {pinned && hourly && <span>Avg</span>}
            <time>{stamp(point[2], 'seconds', prefs.clock)}</time>
          </span>
          <span className={'status ' + status}>
            {status === 'ok' && <Check size={15} />}
            {description(point, prefs)}
          </span>
        </div>
      </div>
    </section>
  );
}
export function Ranges({ prefs, id, pick, edit }) {
  const [more, setMore] = useState(false);
  const r = prefs.ranges;
  const large = r.length > 7 || (r.length > 4 && r.some((a) => rangeLabel(a, true).length > 4));
  const short = large ? r.slice(0, 4) : r;
  if (large && !short.some((a) => a.id === id)) short[3] = r.find((a) => a.id === id);
  const button = (item) => (
    <button
      key={item.id}
      title={rangeLabel(item)}
      aria-pressed={id === item.id}
      onClick={() => {
        pick(item.id);
        setMore(false);
      }}
    >
      {rangeLabel(item, true)}
    </button>
  );
  return (
    <div className="range-wrap">
      <div className={'ranges' + (large ? ' many' : '')} role="group" aria-label="Time range">
        {short.filter(Boolean).map(button)}
        {large && (
          <button aria-expanded={more} onClick={() => setMore(!more)}>
            More <ChevronDown size={14} />
          </button>
        )}
      </div>
      {more && (
        <div className="all-ranges">
          {r.map((item) => (
            <button
              key={item.id}
              aria-pressed={item.id === id}
              onClick={() => {
                pick(item.id);
                setMore(false);
              }}
            >
              {rangeLabel(item)}
              {item.id === id && <Check size={16} />}
            </button>
          ))}
          <button className="textbtn" onClick={edit}>
            Edit time ranges
          </button>
        </div>
      )}
    </div>
  );
}
export function Details({ data, stats, prefs, limits, hold, latest }) {
  const [open, expand] = useState(false);
  const parts = useMemo(() => buckets(data, 68, limits), [data, limits]);
  const last = latest ?? stats.last;
  const { dew, feels } = extra(last, prefs);
  return (
    <section className="details">
      <button
        className="summary"
        aria-controls="reading-details"
        aria-expanded={open}
        onClick={() => expand(!open)}
      >
        <span className="headline">
          <strong>
            {stats.estimated ? '≈' : ''}
            {percent(stats.both)}
          </strong>{' '}
          in comfort range
        </span>
        <span className="strip" aria-hidden="true">
          {parts.map(({ counts }, i) => (
            <span key={i}>
              {Object.entries(counts).map(([name, n]) =>
                n ? <i key={name} className={name} style={{ flexGrow: n }} /> : null,
              )}
            </span>
          ))}
        </span>
        <span className="disclose">
          {open ? 'Hide' : 'Details'} <ChevronDown size={16} />
        </span>
      </button>
      <div id="reading-details" hidden={!open}>
        <h3>Reading details</h3>
        <p>
          {stamp(stats.first?.[2] ?? data[0][2], 'full', prefs.clock)} –{' '}
          {stamp(stats.last[2], 'full', prefs.clock)}
        </p>
        <div className="table">
          <div className="tr">
            <span></span>
            <b>Temperature</b>
            <b>Humidity</b>
          </div>
          {['Average', 'Low', 'High', 'Trend', 'Standard deviation', 'Comfort range', 'In range'].map(
            (label, i) => (
              <div className="tr" key={label}>
                <span>{label}</span>
                {stats.by.map(({ low, high, avg, dev, trend, pct, minimum, maximum }, k) => {
                  const row = i === 1 ? low : high;
                  const actual = i === 1 ? minimum : maximum;
                  if ((i === 1 || i === 2) && actual != null && actual !== row[k])
                    return <b key={k}>{fmt(actual, k, prefs)}</b>;
                  return i === 1 || i === 2 ? (
                    <button
                      key={k}
                      title={'Inspect ' + label.toLowerCase() + ' ' + names[k].toLowerCase()}
                      onClick={() => hold(data.indexOf(row))}
                    >
                      {fmt(row[k], k, prefs)} <ChevronRight size={14} />
                    </button>
                  ) : (
                    <b key={k}>
                      {
                        [
                          fmt(avg, k, prefs),
                          null,
                          null,
                          trend,
                          dev.toFixed(2) + units(prefs)[k],
                          rangeText(k, prefs),
                          (stats.sampled ? '≈' : '') + percent(pct),
                        ][i]
                      }
                    </b>
                  );
                })}
              </div>
            ),
          )}
        </div>
        <div className="fact">
          <span>Samples</span>
          <b>{stats.n.toLocaleString('en-GB')}</b>
        </div>
        {stats.hourly && <p>The charts show hourly averages.</p>}
        {stats.sampled && (
          <p>
            {stats.estimated ? 'Comfort percentages' : 'Individual in-range percentages'} are estimated
            from the plotted readings. The average, high, low and standard deviation use all recorded
            samples.
          </p>
        )}
        {stats.chartOnly && <p>Statistics use the readings shown in the chart.</p>}
        {stats.missing > 0 && (
          <div className="fact">
            <span>Gaps</span>
            <b>{stats.missing.toLocaleString('en-GB')}</b>
          </div>
        )}
        <h3>{latest ? 'Latest reading' : 'Last reading in this period'}</h3>
        <p>{stamp(last[2], 'full', prefs.clock)}</p>
        <div className="fact">
          <span>Temperature</span>
          <b>{fmt(last[0], 0, prefs, 3)}</b>
        </div>
        <div className="fact">
          <span>Humidity</span>
          <b>{fmt(last[1], 1, prefs, 1)}</b>
        </div>
        {dew != null && (
          <div className="fact">
            <span>Dew point</span>
            <b>
              {dew.toFixed(1)}
              {units(prefs)[0]}
            </b>
          </div>
        )}
        {feels != null && (
          <div className="fact">
            <span>Feels like</span>
            <b>
              {feels.toFixed(1)}
              {units(prefs)[0]}
            </b>
          </div>
        )}
      </div>
    </section>
  );
}
