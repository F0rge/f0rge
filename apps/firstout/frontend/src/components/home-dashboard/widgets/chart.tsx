"use client";
// The chart family every widget draws with, so axes, bars, tooltips and legends match.
import { CaretDown, CaretUp, Catalog } from "@carbon/icons-react";
import { useEffect, useLayoutEffect, useRef, useState, type CSSProperties, type ReactNode, type RefObject } from "react";
import { createPortal } from "react-dom";
import { StaffImage } from "@/components/staff-image";
import { skuPhotoUrl } from "@/lib/api";
import { INK } from "../contract";
import { axisLabels, colPath, nice, rowsThatFit, type AxisCol, type Scale } from "./format";
import s from "./widgets.module.css";

export function useSize<T extends Element>() {
  const [el, setEl] = useState<T | null>(null);
  const [size, setSize] = useState({ w: 0, h: 0 });
  useLayoutEffect(() => {
    if (!el) return;
    const ro = new ResizeObserver(([e]) => setSize({ w: Math.floor(e.contentRect.width), h: Math.floor(e.contentRect.height) }));
    ro.observe(el);
    return () => ro.disconnect();
  }, [el]);
  return [setEl, size] as const;
}

/** How many rows of `rowPx` (or rowPx(width)) fit the measured box. */
export function useFit(rowPx: number | ((width: number) => number), reserve = 0) {
  const [ref, { w, h }] = useSize<HTMLDivElement>();
  return [ref, rowsThatFit(h, typeof rowPx === "number" ? rowPx : rowPx(w), reserve)] as const;
}

// ---------- hover and keyboard: one tooltip for every chart ----------
/**
 * Marks carry data-i (hit area) and optionally data-anchor (where the tooltip points). Arrow keys walk the marks,
 * Enter picks, Escape closes. Same content for pointer, keyboard and screen readers.
 */
export function Interactive({ label, count: n, tip, onPick, focusable = true, className, style, children }: {
  label: string; count: number; tip: (i: number) => ReactNode; onPick?: (i: number) => void; focusable?: boolean;
  className?: string; style?: CSSProperties; children: (active: number | null) => ReactNode;
}) {
  const [active, setActive] = useState<number | null>(null);
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (active === null) return;
    const close = () => setActive(null);
    window.addEventListener("scroll", close, true);
    window.addEventListener("resize", close);
    return () => { window.removeEventListener("scroll", close, true); window.removeEventListener("resize", close); };
  }, [active]);
  const markOf = (target: EventTarget) => {
    const el = (target as Element).closest?.("[data-i]");
    return el && ref.current?.contains(el) ? Number(el.getAttribute("data-i")) : null;
  };
  const valid = active !== null && active < n;
  return (
    <div
      ref={ref}
      role="group"
      aria-label={label}
      tabIndex={focusable && n ? 0 : undefined}
      className={`${s.interactive} ${onPick ? s.pickable : ""} ${className ?? ""}`}
      style={style}
      onPointerMove={(e) => setActive(markOf(e.target))}
      onPointerLeave={() => setActive(null)}
      onClick={(e) => { const i = markOf(e.target); if (i !== null && onPick && focusable) onPick(i); }}
      onFocus={(e) => {
        if (e.target === ref.current) { if (e.currentTarget.matches(":focus-visible")) setActive(active ?? 0); }
        else { const i = markOf(e.target); if (i !== null) setActive(i); }
      }}
      onBlur={(e) => { if (!ref.current?.contains(e.relatedTarget as Node)) setActive(null); }}
      onKeyDown={(e) => {
        if (e.target !== ref.current) { if (e.key === "Escape") setActive(null); return; }
        const i = active ?? -1;
        let next: number;
        if (e.key === "ArrowRight" || e.key === "ArrowDown") next = Math.min(n - 1, i + 1);
        else if (e.key === "ArrowLeft" || e.key === "ArrowUp") next = Math.max(0, i - 1);
        else if (e.key === "Home") next = 0;
        else if (e.key === "End") next = n - 1;
        else if (e.key === "Escape") { setActive(null); return; }
        else if ((e.key === "Enter" || e.key === " ") && onPick && active !== null) { e.preventDefault(); onPick(active); return; }
        else return;
        e.preventDefault();
        setActive(next);
      }}
    >
      {children(valid ? active : null)}
      <span className={s.sr} aria-live="polite">{valid ? tip(active) : ""}</span>
      {valid && <Tip host={ref} i={active}>{tip(active)}</Tip>}
    </div>
  );
}

function Tip({ host, i, children }: { host: RefObject<HTMLDivElement | null>; i: number; children: ReactNode }) {
  const ref = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const tip = ref.current;
    const mark = host.current?.querySelector(`[data-anchor="${i}"]`) ?? host.current?.querySelector(`[data-i="${i}"]`);
    if (!tip || !mark) return;
    const a = mark.getBoundingClientRect();
    const t = tip.getBoundingClientRect();
    const above = a.top - t.height - 8;
    tip.style.left = `${Math.max(8, Math.min(window.innerWidth - t.width - 8, a.left + a.width / 2 - t.width / 2))}px`;
    tip.style.top = `${above >= 8 ? above : a.bottom + 8}px`;
    tip.style.visibility = "visible";
  }, [host, i, children]);
  return createPortal(<div ref={ref} className={s.tip} style={{ visibility: "hidden", left: 0, top: 0 }} aria-hidden="true">{children}</div>, document.body);
}

// The trailing spaces keep words apart when screen readers read the live region as one line.
export function TipHead({ children }: { children: ReactNode }) {
  return <div className={s.tipHead}>{children}{" "}</div>;
}
/** Values lead, labels follow. A short stroke of the series colour keys the row. */
export function TipRow({ color, value, label, kind = "line" }: { color?: string; value: ReactNode; label?: ReactNode; kind?: "line" | "dot" }) {
  return (
    <div className={s.tipRow}>
      {color ? <i className={kind === "dot" ? s.keyDot : s.keyLine} style={{ background: color }} /> : <i />}
      <strong>{value}</strong>
      {label && <span>{" "}{label}</span>}
      {" "}
    </div>
  );
}
export function TipNote({ children }: { children: ReactNode }) {
  return <div className={s.tipNote}>{children}{" "}</div>;
}

// ---------- legend, figure, change ----------
export type KeyKind = "bar" | "line" | "dot" | "soft";
export function Legend({ items }: { items: { color: string; label: ReactNode; kind?: KeyKind }[] }) {
  return (
    <ul className={s.legend}>
      {items.map((it, i) => (
        <li key={i}><i className={s[`key_${it.kind ?? "bar"}`]} style={{ background: it.color }} />{it.label}</li>
      ))}
    </ul>
  );
}

/** Signed change against the period before, from Home's `change`. Green only when the change is good. */
export function Change({ pct, points = false, upIsGood = true, compact = false }: { pct: number | null; points?: boolean; upIsGood?: boolean; compact?: boolean }) {
  if (pct === null || !Number.isFinite(pct)) return <span className={s.flat}>{compact ? "" : "No comparison"}</span>;
  const up = pct > 0;
  const text = `${Math.abs(pct) >= 10 ? Math.round(Math.abs(pct)) : Math.abs(pct).toFixed(1)}${points ? " pts" : "%"}`;
  if (Math.abs(pct) < 0.05) return <span className={s.flat} title="No change on the period before">{compact ? "–" : "No change"}</span>;
  const Icon = up ? CaretUp : CaretDown;
  return (
    <span className={s.change} style={{ color: up === upIsGood ? INK.good : INK.late }} title={`${up ? "Up" : "Down"} ${text} on the period before`}>
      <Icon size={16} aria-hidden="true" />{text}<span className={s.sr}> {up ? "up" : "down"} on the period before</span>
    </span>
  );
}
/** Marks a product that did not sell in the period before. */
export function NewMark() {
  return <span className={s.trend} style={{ color: INK.good }}><CaretUp size={16} aria-label="Not sold in the period before" /></span>;
}

export function Figure({ value, short, note, change }: { value: ReactNode; short?: ReactNode; note?: ReactNode; change?: ReactNode }) {
  return (
    <div className={s.figure}>
      <strong>{short ? <><span className={s.long}>{value}</span><span className={s.short}>{short}</span></> : value}</strong>
      {(change || note) && <span className={s.figureNote}>{change}{note && <span>{note}</span>}</span>}
    </div>
  );
}

// ---------- layouts every body uses ----------
/**
 * m: figure and legend on one line, chart below. l (container wider than 720px): figure and a few stats in a
 * column on the left, legend over the chart. Phone l behaves like m.
 */
export function Panel({ figure, stats, legend, children, tight = false }: { figure?: ReactNode; stats?: ReactNode; legend?: ReactNode; children: ReactNode; tight?: boolean }) {
  return (
    <div className={`${s.panel} ${tight ? s.tight : ""}`}>
      {(figure || stats) && <div className={s.side}>{figure}{stats && <dl className={s.stats}>{stats}</dl>}</div>}
      {legend && <div className={s.legendSlot}>{legend}</div>}
      <div className={s.plot}>{children}</div>
    </div>
  );
}
export function Stat({ label, value }: { label: ReactNode; value: ReactNode }) {
  return <div><dt>{label}</dt><dd>{value}</dd></div>;
}
/** Size s: one figure and a mini chart that says something about it. */
export function Small({ figure, label, chart }: { figure: ReactNode; label: string; chart: ReactNode }) {
  return (
    <div className={s.small}>
      {figure}
      <div className={s.mini} role="img" aria-label={label}>{chart}</div>
    </div>
  );
}

// ---------- mini charts (size s) ----------
export function Spark({ series }: { series: { values: (number | null)[]; color: string }[] }) {
  const [ref, { w, h }] = useSize<HTMLDivElement>();
  const all = series.flatMap((x) => x.values.filter((v): v is number => v !== null));
  const lo = Math.min(0, ...all), hi = Math.max(1, ...all);
  const len = Math.max(2, ...series.map((x) => x.values.length));
  const path = (vals: (number | null)[]) => vals.map((v, i) => v === null ? "" : `${i && vals[i - 1] !== null ? "L" : "M"}${(i / (len - 1)) * (w - 4) + 2} ${h - 2 - ((v - lo) / (hi - lo)) * (h - 4)}`).join("");
  return (
    <div ref={ref} className={s.fill}>
      {w > 0 && <svg width={w} height={h} aria-hidden="true">
        {series.map((x, i) => <path key={i} d={path(x.values)} fill="none" stroke={x.color} strokeWidth={2} strokeLinejoin="round" strokeLinecap="round" />)}
      </svg>}
    </div>
  );
}
export function MiniColumns({ cols }: { cols: { v: number; color: string }[] }) {
  const [ref, { w, h }] = useSize<HTMLDivElement>();
  const sc = nice(cols.map((c) => c.v), 2);
  const band = w / Math.max(1, cols.length);
  const cw = Math.min(12, band - 2);
  const y = (v: number) => h - sc.at(v) * h;
  return (
    <div ref={ref} className={s.fill}>
      {w > 0 && <svg width={w} height={h} aria-hidden="true">
        <line x1={0} x2={w} y1={y(0) + 0.5} y2={y(0) + 0.5} className={s.base} />
        {cols.map((c, i) => <path key={i} d={colPath(i * band + (band - cw) / 2, cw, y(0), y(c.v))} fill={c.color} />)}
      </svg>}
    </div>
  );
}
/** Thin segmented bar: one whole split into parts. */
export function Segments({ parts }: { parts: { v: number; color: string }[] }) {
  const total = parts.reduce((a, p) => a + Math.max(0, p.v), 0);
  return (
    <div className={s.segThin}>
      {total > 0 ? parts.filter((p) => p.v > 0).map((p, i) => (
        <span key={i} style={{ flexGrow: p.v, background: p.color }} data-i={i} />
      )) : <span className={s.segEmpty} />}
    </div>
  );
}

// ---------- columns: weeks, stages ----------
export interface Col extends AxisCol { up: number; down?: number; color: string; downColor?: string; dot?: number }
/** Vertical columns on one axis. `down` draws below zero (money out), `dot` a net marker. */
export function Columns({ cols, label, axis, tip, labelled = [], dotColor = "#161616", arrows = false, integer = false }: {
  cols: Col[]; label: string; axis: (v: number) => string; tip: (i: number) => ReactNode; labelled?: number[]; dotColor?: string; arrows?: boolean; integer?: boolean;
}) {
  const [ref, { w, h }] = useSize<HTMLDivElement>();
  const sc = nice(cols.flatMap((c) => [c.up, -(c.down ?? 0), c.dot ?? 0]), h < 150 ? 2 : 4, integer);
  const gutter = Math.max(...sc.ticks.map((t) => axis(t).length)) * 6.6 + 8;
  const lines = cols.some((c) => c.sub) ? 2 : 1;
  const top = 18, bottom = 8 + lines * 16, right = 4;
  const pw = Math.max(0, w - gutter - right), ph = Math.max(0, h - top - bottom);
  const band = pw / Math.max(1, cols.length);
  const cw = Math.max(2, Math.min(24, band * 0.62));
  const y = (v: number) => top + ph - sc.at(v) * ph;
  const x = (i: number) => gutter + i * band;
  const labels = axisLabels(cols, band);
  const labelX = (i: number, text: string) => {
    const cx = x(i) + band / 2, half = (text.length * 6.6) / 2;
    return cx + half > w ? { x: w, anchor: "end" as const } : { x: cx, anchor: "middle" as const };
  };
  return (
    <div ref={ref} className={s.fill}>
      {w > 0 && h > 0 && (
        <Interactive label={label} count={cols.length} tip={tip}>
          {(active) => (
            <svg width={w} height={h} className={s.svg} aria-hidden="true">
              <YGrid sc={sc} y={y} x0={gutter} x1={w - right} fmt={axis} />
              {cols.map((c, i) => {
                const cx = x(i) + (band - cw) / 2;
                return (
                  <g key={i} opacity={active !== null && active !== i ? 0.45 : 1} className={s.mark}>
                    <path d={colPath(cx, cw, y(0), y(c.up))} fill={c.color} />
                    {c.down ? <path d={colPath(cx, cw, y(0) + 1, y(-c.down))} fill={c.downColor ?? INK.before} /> : null}
                    {c.dot !== undefined && <circle cx={cx + cw / 2} cy={y(c.dot)} r={4} fill={dotColor} className={s.ring} />}
                    {labelled.includes(i) && c.up !== 0 && <text x={cx + cw / 2} y={y(c.up) - 5} textAnchor="middle" className={s.capLabel}>{axis(c.up)}</text>}
                    <rect data-anchor={i} x={cx + cw / 2 - 1} y={Math.min(y(c.up), c.dot !== undefined ? y(c.dot) - 4 : Infinity)} width={2} height={1} fill="none" />
                  </g>
                );
              })}
              <line x1={gutter} x2={w - right} y1={y(0) + 0.5} y2={y(0) + 0.5} className={s.base} />
              {cols.map((c, i) => {
                if (!labels.shown[i]) return null;
                const text = labels.text[i];
                const at = labelX(i, text.length > (c.sub?.length ?? 0) ? text : c.sub!);
                return (
                  <text key={`l${i}`} x={at.x} y={top + ph + 16} textAnchor={at.anchor} className={c.mark ? s.axisStrong : s.axis}>
                    {text}
                    {c.sub && <tspan x={at.x} dy={15} className={s.axis}>{c.sub}</tspan>}
                  </text>
                );
              })}
              {arrows && labels.every === 1 && band - labels.widest > 20 && cols.slice(1).map((_, i) => (
                <path key={`a${i}`} d={`M${x(i + 1) - 3} ${top + ph + 7}l4 4l-4 4`} className={s.arrow} />
              ))}
              {cols.map((_, i) => <rect key={`h${i}`} data-i={i} x={x(i)} y={top - 16} width={band} height={ph + 16 + bottom} fill="transparent" />)}
            </svg>
          )}
        </Interactive>
      )}
    </div>
  );
}
export function YGrid({ sc, y, x0, x1, fmt }: { sc: Scale; y: (v: number) => number; x0: number; x1: number; fmt: (v: number) => string }) {
  return (
    <g>
      {sc.ticks.map((t) => (
        <g key={t}>
          {t !== 0 && <line x1={x0} x2={x1} y1={Math.round(y(t)) + 0.5} y2={Math.round(y(t)) + 0.5} className={s.grid} />}
          <text x={x0 - 8} y={y(t) + 4} textAnchor="end" className={s.axis}>{fmt(t)}</text>
        </g>
      ))}
    </g>
  );
}

// ---------- horizontal bars: ranked lists ----------
export interface BarRow {
  key: string;
  label: ReactNode;
  /** Values on the shared scale, drawn as one bar (stacked when several) per line. */
  bars: { v: number; color: string }[][];
  value?: ReactNode;
  extra?: ReactNode;
  pressed?: boolean;
  disabled?: boolean;
}
/** One row per item on a shared scale; with `buttons` each row is a toggle that calls onPick. */
export function Bars({ rows, label, tip, max, onPick, buttons = false }: {
  rows: BarRow[]; label: string; tip: (i: number) => ReactNode; max?: number; onPick?: (i: number) => void; buttons?: boolean;
}) {
  const top = max ?? Math.max(1, ...rows.flatMap((r) => r.bars.map((b) => b.reduce((a, x) => a + Math.max(0, x.v), 0))));
  const Row = buttons ? "button" : "div";
  return (
    <Interactive label={label} count={rows.length} tip={tip} onPick={onPick} focusable={!buttons} className={s.barsWrap}>
      {(active) => (
        <div className={`${s.bars} ${rows.some((r) => r.extra) ? s.withExtra : ""} ${rows.some((r) => r.value) ? "" : s.noValue}`}>
          {rows.map((r, i) => (
            <Row
              key={r.key}
              data-i={i}
              className={`${s.barRow} ${active !== null && active !== i ? s.dim : ""} ${r.pressed ? s.pressed : ""}`}
              {...(buttons ? { type: "button" as const, "aria-pressed": r.pressed, "aria-disabled": r.disabled || undefined, onClick: () => !r.disabled && onPick?.(i) } : {})}
            >
              <span className={s.barLabel}>{typeof r.label === "string" ? <span title={r.label}>{r.label}</span> : r.label}</span>
              <span className={s.barTrack}>
                {r.bars.map((stack, j) => (
                  <span key={j} className={s.barLine} data-anchor={j === 0 ? i : undefined}>
                    {stack.map((b, k) => b.v > 0 && (
                      <span key={k} style={{ width: `${(100 * b.v) / top}%`, background: b.color }} />
                    ))}
                  </span>
                ))}
              </span>
              {r.value !== undefined && <span className={s.barValue}>{r.value}</span>}
              {r.extra !== undefined && <span className={s.barExtra}>{r.extra}</span>}
            </Row>
          ))}
        </div>
      )}
    </Interactive>
  );
}

export function Photo({ id, version, size = 28 }: { id: string; version: string | null; size?: number }) {
  return (
    <span className={s.photo} style={{ width: size, height: size }}>
      <Catalog size={16} aria-hidden="true" />
      <StaffImage alt="" width={size} height={size} src={skuPhotoUrl({ id, photo_version: version }, "thumb")} />
    </span>
  );
}
