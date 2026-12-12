import { ArrowDownRight, ArrowUpRight } from "@carbon/icons-react";
import { Heading, Section } from "@carbon/react";
import { useEffect, useId, useState } from "react";

import type { HomePerformance } from "@/lib/api";
import { formatDate } from "@/lib/dates";
import {
  change, dateRange, figure, metricLabels, plot, scaleFor, shortDate,
  type Amount, type Metric,
} from "./home-performance-data";
import styles from "./home-performance.module.css";

export function Change({ current, previous, margin = false }: { current: Amount; previous: Amount; margin?: boolean }) {
  const value = change(current, previous, margin);
  if (value === null) return <span className={styles.muted}>No comparison</span>;
  if (!value) return <span className={styles.muted}>No change</span>;
  const Icon = value > 0 ? ArrowUpRight : ArrowDownRight;
  return (
    <span className={value > 0 ? styles.gain : styles.loss}>
      <Icon aria-hidden="true" size={16} />
      <span className="firstout-sr-only">{value > 0 ? "Up " : "Down "}</span>
      {Math.abs(value).toFixed(1)}{margin ? " pts" : "%"}
    </span>
  );
}

function Sparkline({ values }: { values: Amount[] }) {
  const numbers = values.flatMap((v) => v === null ? [] : [Number(v)]);
  if (numbers.length < 2) return null;
  const high = Math.max(...numbers);
  const low = Math.min(...numbers);
  const { path } = plot(values, (v) => high === low ? 50 : 8 + 84 * (high - v) / (high - low));
  return (
    <svg aria-hidden="true" viewBox="0 0 100 100" preserveAspectRatio="none" className={styles.spark}>
      {!values.includes(null) && <path d={`${path} L100 100 H0 Z`} fill="currentColor" opacity=".09" />}
      <path d={path} vectorEffect="non-scaling-stroke" fill="none" stroke="currentColor" strokeWidth="1.7" />
    </svg>
  );
}

interface ChartProps {
  data: HomePerformance;
  metric: Metric;
}

export function Metrics({ data, metric, onChange, margin }: ChartProps & {
  onChange: (metric: Metric) => void; margin: boolean;
}) {
  const keys = (Object.keys(metricLabels) as Metric[]).filter((k) => margin || k !== "gross_margin_percent");
  return (
    <div className={styles.metrics} role="group" aria-label="Select a trend">
      {keys.map((key) => {
        const value = data.current.totals[key];
        const unavailable = key === "gross_margin_percent" && value === null;
        return (
          <button key={key} type="button" className={styles.metric} aria-pressed={metric === key}
            onClick={() => onChange(key)} title={figure(value, key, "detail")}>
            <span>{metricLabels[key]}</span>
            <strong>{figure(value, key)}</strong>
            <span className={styles.metricFoot}>
              {unavailable ? <span className={styles.muted}>Needs positive net sales and recorded costs</span> : <>
                <Change current={value} previous={data.previous.totals[key]} margin={key === "gross_margin_percent"} />
                <Sparkline values={data.current.daily.map((d) => d[key])} />
              </>}
            </span>
          </button>
        );
      })}
    </div>
  );
}

export function Trend({ data, metric }: ChartProps) {
  const gradient = useId();
  const [index, setIndex] = useState<number | null>(null);
  const current = data.current.daily.map((d) => d[metric]);
  const previous = data.previous.daily.map((d) => d[metric]);
  const { ticks, y } = scaleFor([...current, ...previous], metric);
  const { path, x } = plot(current, y);
  const last = current.length - 1;
  const i = Math.min(index ?? last, last);
  const visible = index !== null;
  useEffect(() => {
    if (!visible) return;
    // Hover alone can reveal the tooltip, with keyboard focus elsewhere.
    function dismiss(event: KeyboardEvent) {
      if (event.key === "Escape") setIndex(null);
    }
    document.addEventListener("keydown", dismiss);
    return () => document.removeEventListener("keydown", dismiss);
  }, [visible]);
  const a = data.current.daily[i];
  const b = data.previous.daily[i];
  const title = `${metricLabels[metric]} over time`;
  const activity = [...data.current.daily, ...data.previous.daily].some((day) => day.orders || Number(day.net_sales_zar));
  const hasData = activity && (current.some((v) => v !== null) || previous.some((v) => v !== null));
  const dates = Array.from({ length: 7 }, (_, j) => Math.round(j * last / 6));
  const filled = !current.includes(null);
  return (
    <Section className={styles.panel} aria-label={title}>
      <div className={styles.panelHead}>
        <Heading className="cds--type-heading-03">{title}</Heading>
        <div className={styles.legend}>
          <span>{dateRange(data.current)}</span><span>{dateRange(data.previous)}</span>
        </div>
      </div>
      {hasData && a && b ? (
        <div className={styles.plot}>
          {ticks.map((tick) => (
            <div className={styles.gridLine} style={{ top: `${y(tick)}%` }} key={tick}>
              <span>{figure(tick, metric, "axis")}</span>
            </div>
          ))}
          <svg aria-hidden="true" viewBox="0 0 100 100" preserveAspectRatio="none" className={styles.line}>
            <defs>
              <linearGradient id={gradient} x1="0" x2="0" y1="0" y2="1">
                <stop stopColor="currentColor" stopOpacity=".24" />
                <stop offset="1" stopColor="currentColor" stopOpacity=".01" />
              </linearGradient>
            </defs>
            {filled && <path d={`${path} L100 ${y(0)} H0 Z`} fill={`url(#${gradient})`} />}
            <path vectorEffect="non-scaling-stroke" d={plot(previous, y).path} stroke="var(--cds-border-strong)" strokeDasharray="6 5" strokeWidth="2" fill="none" />
            <path vectorEffect="non-scaling-stroke" d={path} stroke="currentColor" strokeWidth="2.75" strokeLinejoin="round" fill="none" />
          </svg>
          {dates.map((day) => <span className={styles.date} key={day} style={{ left: `${x(day)}%` }}>{shortDate(data.current.daily[day].date)}</span>)}
          {[previous, current].map((series, line) => series.map((value, j) => {
            if (value === null) return null;
            const isolated = series[j - 1] == null && series[j + 1] == null;
            if (!(visible && j === i) && !(line && last === 6) && !isolated) return null;
            return <span aria-hidden="true" key={j} className={line ? styles.point : styles.pastPoint}
              style={{ left: `${x(j)}%`, top: `${y(Number(value))}%` }} />;
          }))}
          {visible && <div aria-hidden="true" className={styles.marker} style={{ left: `${x(i)}%` }}>
            <div className={styles.tooltip} style={{ transform: `translateX(-${x(i)}%)` }}>
              <strong>{shortDate(a.date)} · {figure(a[metric], metric, "detail")}</strong>
              <span>{shortDate(b.date)} · {figure(b[metric], metric, "detail")}</span>
            </div>
          </div>}
          <input type="range" min={0} max={last} value={i} aria-label={`${metricLabels[metric]} by day`}
            aria-valuetext={`${formatDate(a.date)} ${figure(a[metric], metric, "detail")}, compared with ${formatDate(b.date)} ${figure(b[metric], metric, "detail")}`}
            onChange={(e) => setIndex(e.target.valueAsNumber)}
            onPointerMove={(e) => {
              if (e.pointerType !== "mouse") return;
              const { left, width } = e.currentTarget.getBoundingClientRect();
              setIndex(Math.max(0, Math.min(last, Math.round((e.clientX - left) * last / width))));
            }}
            onFocus={() => setIndex(i)}
            onPointerLeave={() => setIndex(null)}
            onBlur={() => setIndex(null)}
          />
        </div>
      ) : <p className={styles.empty}>{activity ? "No daily figures are available for this measure." : "No invoices or credits in either period."}</p>}
    </Section>
  );
}
