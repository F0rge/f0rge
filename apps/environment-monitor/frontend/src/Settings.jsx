import { useEffect, useRef, useState } from 'react';
import { ArrowUp, ArrowDown, ArrowLeft, Check, Plus, ChevronRight, Trash2, X } from 'lucide-react';
import {
  bounds,
  defaults,
  units,
  neat,
  toC,
  earliest,
  localInput as iso,
  parseLocal as parse,
  rangeLabel,
  rolling,
  factors,
  factory,
  stamp,
} from './model.js';

const readable = (r, clock) =>
  r.type === 'fixed'
    ? stamp(r.start, 'short', clock) + ' – ' + stamp(r.end, 'short', clock)
    : rangeLabel(r);
function Choice({ title, options, value, set }) {
  return (
    <div className="choice" role="group" aria-label={title}>
      {options.map(([id, text]) => (
        <button type="button" key={id} onClick={() => set(id)} aria-pressed={id === value}>
          {text}
        </button>
      ))}
    </div>
  );
}
function Switch({ title, value, set }) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={value}
      className="row"
      onClick={() => set(!value)}
    >
      <span>{title}</span>
      <span className="switch" aria-hidden="true" />
    </button>
  );
}
function EditRange({ range, others, onSave, onRemove, onCancel }) {
  const end = Date.now();
  const [type, kind] = useState(range?.type || 'rolling');
  const [value, setValue] = useState(range?.amount ?? 3);
  const [unit, setUnit] = useState(range?.unit ?? 'hours');
  const [name, setName] = useState(range?.name ?? '');
  const [from, setStart] = useState(iso(range?.start ?? end - 86400000));
  const [until, setEnd] = useState(iso(range?.end ?? end));
  const [error, warn] = useState(null);
  const [confirm, ask] = useState(false);
  const form = useRef();
  const options = [
    ['rolling', 'Last'],
    ['fixed', 'Dates'],
    ['ytd', 'Year to date'],
    ['all', 'All'],
  ].filter(([id]) => !others.some((r) => r.type === id && ['all', 'ytd'].includes(id)));
  function fail(field, msg) {
    warn({ field, msg });
    requestAnimationFrame(() => form.current?.elements.namedItem(field)?.focus());
  }
  const attrs = (field) => ({
    name: field,
    'aria-invalid': error?.field === field || undefined,
    'aria-describedby': error?.field === field ? 'range-error' : undefined,
  });
  function submit(evt) {
    evt.preventDefault();
    const a = parse(from),
      b = parse(until);
    if (
      type === 'rolling' &&
      (!Number.isSafeInteger(+value) || +value < 1 || +value * factors[unit] > 525600)
    )
      return fail(
        'duration',
        'Use a whole number between 1 and ' + Math.floor(525600 / factors[unit]) + ' ' + unit + '.',
      );
    if (type === 'fixed') {
      if (!name.trim()) return fail('title', 'Give this period a name.');

      if (!Number.isFinite(a) || a < earliest || a >= Date.now())
        return fail('start', 'Choose a valid start in the past.');
      if (!Number.isFinite(b) || b > Date.now() || b <= a)
        return fail('end', 'Choose an end after the start and no later than now.');
    }
    const item =
      type === 'rolling'
        ? rolling(+value, unit)
        : type === 'fixed'
          ? { type, id: 'saved-' + a + '-' + b, start: a, end: b, name: name.trim() }
          : { id: type, type };
    if (
      others.some(
        (r) =>
          r.id === item.id ||
          (r.type === 'rolling' &&
            item.type === 'rolling' &&
            r.amount * factors[r.unit] === item.amount * factors[item.unit]),
      )
    )
      return fail(
        type === 'rolling' ? 'duration' : 'start',
        'That time range is already on your dashboard.',
      );
    const labels = (r) =>
      [rangeLabel(r), rangeLabel(r, true)].map((s) => s.toLowerCase().trim().replace(/ +/g, ' '));
    if (others.some((r) => labels(r).some((text) => labels(item).includes(text))))
      return fail(
        type === 'fixed' ? 'title' : type === 'rolling' ? 'duration' : '',
        'That shortcut name is already in use. Choose a different name.',
      );
    onSave(item);
  }
  return (
    <form ref={form} onSubmit={submit} noValidate onChange={() => warn(null)} className="editor">
      <div className="line">
        <h2>{range ? 'Edit range' : 'Add a time range'}</h2>
        <button type="button" className="icon" aria-label="Cancel" onClick={onCancel}>
          <X />
        </button>
      </div>
      <Choice
        title="Range type"
        value={type}
        set={(v) => {
          kind(v);
          warn(null);
          ask(false);
        }}
        options={options}
      />
      {type === 'rolling' ? (
        <div className="pair-fields">
          <label>
            Duration
            <input
              type="number"
              inputMode="numeric"
              min="1"
              step="1"
              value={value}
              {...attrs('duration')}
              onChange={(e) => setValue(e.target.value)}
            />
          </label>
          <label>
            Unit
            <select value={unit} onChange={(e) => setUnit(e.target.value)}>
              {Object.keys(factors).map((id) => (
                <option key={id} value={id}>
                  {id[0].toUpperCase() + id.slice(1)}
                </option>
              ))}
            </select>
          </label>
        </div>
      ) : type === 'fixed' ? (
        <>
          <label>
            Name
            <input
              value={name}
              {...attrs('title')}
              maxLength="36"
              placeholder="Weekend"
              onChange={(e) => setName(e.target.value)}
            />
          </label>
          <p className="note">Times use your device’s local time zone.</p>
          <label>
            Start
            <input
              {...attrs('start')}
              type="datetime-local"
              value={from}
              min={iso(earliest)}
              max={iso(end)}
              onChange={(e) => setStart(e.target.value)}
            />
          </label>
          <label>
            End
            <input
              {...attrs('end')}
              type="datetime-local"
              value={until}
              min={from || iso(earliest)}
              max={iso(end)}
              onChange={(e) => setEnd(e.target.value)}
            />
          </label>
        </>
      ) : (
        <p className="note">
          {type === 'ytd'
            ? 'From 1 January through the latest reading.'
            : 'Include all available readings.'}
        </p>
      )}
      {error && (
        <p id="range-error" role="alert">
          {error.msg}
        </p>
      )}
      <div className="line form-actions">
        <button type="submit" className="primary">
          {range ? 'Save changes' : 'Add range'}
        </button>
        {range && others.length > 0 && (
          <button type="button" className="danger" onClick={() => ask(true)}>
            <Trash2 size={16} />
            Remove
          </button>
        )}
      </div>
      {confirm && (
        <section className="confirm">
          <p>Remove {rangeLabel(range)} from your shortcuts?</p>
          <div className="line">
            <button type="button" onClick={() => ask(false)}>
              Keep range
            </button>
            <button type="button" className="danger" onClick={onRemove}>
              Remove range
            </button>
          </div>
        </section>
      )}
    </form>
  );
}
function ComfortSettings({ prefs, apply }) {
  const [inputs, setInputs] = useState(() =>
    bounds(prefs)
      .flat()
      .map((x) => String(neat(x))),
  );
  const [error, warn] = useState(null);
  const labels = ['Minimum temperature', 'Maximum temperature', 'Minimum humidity', 'Maximum humidity'];
  const update = (i, x) => {
    setInputs((v) => v.map((q, j) => (i === j ? x : q)));
    warn(null);
  };
  const dirty = inputs.some((v, i) => v !== String(neat(bounds(prefs).flat()[i])));
  function submit(e) {
    e.preventDefault();
    const fail = (i, msg) => {
      warn({ i, msg });
      requestAnimationFrame(() => document.getElementById('lim-' + i)?.focus());
    };
    const bad = inputs.findIndex((t) => t.trim() === '' || !isFinite(Number(t)));
    if (bad >= 0) return fail(bad, 'Enter a number for ' + labels[bad].toLowerCase() + '.');
    const [a, b, c, d] = inputs.map(Number);
    if (a >= b) return fail(1, 'Maximum temperature must be above the minimum.');
    if (c < 0 || c > 100 || d < 0 || d > 100)
      return fail(c < 0 || c > 100 ? 2 : 3, 'Humidity must be between 0 and 100%.');
    if (c >= d) return fail(3, 'Maximum humidity must be above the minimum.');
    const convert = (x, i) =>
      neat(bounds(prefs)[0][i]) === x ? prefs.limits[0][i] : toC(x, prefs.unit);
    const limits = [
      [convert(a, 0), convert(b, 1)],
      [c, d],
    ];
    if (limits[0][0] < -100 || limits[0][1] > 150)
      return fail(
        limits[0][0] < -100 ? 0 : 1,
        'Use a temperature between ' + (prefs.unit === 'C' ? '−100 and 150°C' : '−148 and 302°F') + '.',
      );
    if (inputs.some((t) => !Number.isInteger(+(Number(t) * 100).toFixed(7))))
      return fail(
        inputs.findIndex((t) => !Number.isInteger(+(Number(t) * 100).toFixed(7))),
        'Use up to two decimal places.',
      );
    apply({ limits }, 'Comfort limits saved');
    warn(null);
  }
  return (
    <>
      <form className="comfort-form" onSubmit={submit} noValidate>
        {['Temperature', 'Humidity'].map((name, k) => (
          <fieldset key={name}>
            <legend>
              {name} <span>{units(prefs)[k]}</span>
            </legend>
            <div className="pair-fields">
              {['Minimum', 'Maximum'].map((label, j) => {
                const i = 2 * k + j;
                return (
                  <label key={i}>
                    {label}
                    <input
                      type="number"
                      step="any"
                      inputMode="decimal"
                      id={'lim-' + i}
                      value={inputs[i]}
                      aria-label={labels[i]}
                      aria-invalid={error?.i === i || undefined}
                      aria-describedby={error?.i === i ? 'lim-error' : undefined}
                      onChange={(e) => update(i, e.target.value)}
                    />
                  </label>
                );
              })}
            </div>
          </fieldset>
        ))}
        {error && (
          <p role="alert" id="lim-error">
            {error.msg}
          </p>
        )}
        <div className="line form-actions">
          <button disabled={!dirty} className="primary">
            Save limits
          </button>
          <button
            type="button"
            onClick={() => {
              warn(null);
              setInputs(
                bounds({ ...prefs, limits: defaults })
                  .flat()
                  .map((n) => String(neat(n))),
              );
              apply({ limits: defaults }, 'Default limits restored');
            }}
          >
            Reset limits
          </button>
        </div>
      </form>
      <Switch title="Show comfort bands" value={prefs.bands} set={(bands) => apply({ bands })} />
    </>
  );
}
export default function Settings({ prefs, apply, close, page, go, help }) {
  const [edit, setEdit] = useState(null);
  const [reset, ask] = useState(false);
  const { ranges, home } = prefs;
  const title = useRef();
  const scrollToTop = () => {
    window.scrollTo(0, 0);
    title.current?.focus({ preventScroll: true });
  };
  useEffect(() => {
    scrollToTop();
  }, [edit]);
  const back = () => (edit === null ? close() : setEdit(null));
  useEffect(() => {
    const key = (e) => {
      if (e.key === 'Escape' && !document.querySelector('dialog[open]')) back();
    };
    addEventListener('keydown', key);
    return () => removeEventListener('keydown', key);
  });
  function move(i, delta) {
    const next = ranges.slice();
    next.splice(i + delta, 0, next.splice(i, 1)[0]);
    apply({ ranges: next });
    requestAnimationFrame(() => document.getElementById('range-' + (i + delta))?.focus());
  }
  function done(item) {
    const selected = ranges[edit];
    const next = ranges.slice();
    if (item) next.splice(edit, 1, item);
    else next.splice(edit, 1);
    const id = home === selected?.id ? (item?.id ?? next[0].id) : home;
    apply({ ranges: next, home: id }, item ? 'Time range saved' : 'Shortcut removed', item?.id ?? id);
    setEdit(null);
  }
  return (
    <main className="settings">
      <button className="back" onClick={back}>
        <ArrowLeft size={17} />
        {edit === null ? 'Overview' : 'Time ranges'}
      </button>
      <h1 tabIndex={-1} ref={title}>
        Settings
      </h1>
      {edit !== null ? (
        <EditRange
          range={ranges[edit]}
          others={ranges.filter((_, i) => i !== edit)}
          onSave={done}
          onCancel={() => setEdit(null)}
          onRemove={() => done(null)}
        />
      ) : (
        <>
          <Choice
            title="Settings section"
            options={[
              ['ranges', 'Time ranges'],
              ['comfort', 'Comfort'],
              ['display', 'Display'],
            ]}
            value={page}
            set={(id) => {
              go(id);
              ask(false);
            }}
          />
          {page === 'ranges' ? (
            <>
              <div className="line range-title">
                <h2>Shortcuts</h2>
                <button className="primary" onClick={() => setEdit(ranges.length)}>
                  <Plus size={17} />
                  Add range
                </button>
              </div>
              <p className="note">Choose the range to show when you open Overview.</p>
              <div className="range-list">
                {ranges.map((r, i) => {
                  const text = rangeLabel(r);
                  return (
                    <div className="range-row" key={r.id}>
                      <button
                        className="home"
                        aria-label={'Use ' + text + ' by default'}
                        aria-pressed={r.id === home}
                        onClick={() => apply({ home: r.id }, 'Default range saved', r.id)}
                      >
                        <span>{r.id === home && <Check size={15} />}</span>
                      </button>
                      <button
                        className="edit"
                        id={'range-' + i}
                        onClick={() => setEdit(i)}
                        aria-label={'Edit ' + text}
                      >
                        <span>
                          {text}
                          {r.type === 'fixed' && (
                            <small aria-hidden="true">{readable(r, prefs.clock)}</small>
                          )}
                        </span>
                        <ChevronRight size={16} />
                      </button>
                      <button
                        className="icon"
                        disabled={!i}
                        aria-label={'Move ' + text + ' up'}
                        onClick={() => move(i, -1)}
                      >
                        <ArrowUp size={17} />
                      </button>
                      <button
                        className="icon"
                        disabled={i === ranges.length - 1}
                        aria-label={'Move ' + text + ' down'}
                        onClick={() => move(i, 1)}
                      >
                        <ArrowDown size={17} />
                      </button>
                    </div>
                  );
                })}
              </div>
              {reset ? (
                <section className="confirm">
                  <p>Replace your shortcuts with the original seven time ranges?</p>
                  <div className="line">
                    <button onClick={() => ask(false)}>Cancel</button>
                    <button
                      className="danger"
                      onClick={() => {
                        apply({ ranges: factory, home: '6h' }, 'Original ranges restored', '6h');
                        ask(false);
                      }}
                    >
                      Restore ranges
                    </button>
                  </div>
                </section>
              ) : (
                <button className="reset" onClick={() => ask(true)}>
                  Reset time ranges
                </button>
              )}
            </>
          ) : page === 'comfort' ? (
            <ComfortSettings prefs={prefs} apply={apply} />
          ) : (
            <div className="display">
              <section>
                <h2>Readings</h2>
                <div className="row">
                  <span>Temperature</span>
                  <Choice
                    title="Temperature unit"
                    options={[
                      ['C', '°C'],
                      ['F', '°F'],
                    ]}
                    value={prefs.unit}
                    set={(unit) => apply({ unit })}
                  />
                </div>
                <div className="row">
                  <span>Clock</span>
                  <Choice
                    title="Clock format"
                    options={[
                      ['12', '12 hr'],
                      ['24', '24 hr'],
                    ]}
                    value={prefs.clock}
                    set={(clock) => apply({ clock })}
                  />
                </div>
              </section>
              <section>
                <h2>Appearance</h2>
                <div className="row">
                  <span>Theme</span>
                  <Choice
                    title="Theme"
                    options={['Auto', 'Light', 'Dark'].map((t) => [t, t])}
                    value={prefs.theme}
                    set={(theme) => apply({ theme })}
                  />
                </div>
                <Switch title="Pixel artwork" value={prefs.art} set={(art) => apply({ art })} />
                <Switch
                  title="Reduce motion"
                  value={!prefs.motion}
                  set={(reduced) => apply({ motion: !reduced })}
                />
              </section>
              <section>
                <h2>Help</h2>
                <button className="row" onClick={help}>
                  Chart help and shortcuts <ChevronRight size={17} />
                </button>
              </section>
            </div>
          )}
        </>
      )}
    </main>
  );
}
