"use client";
// Sales, Sales by category, Sales by location, Best sellers, Orders in progress.
import { Close } from "@carbon/icons-react";
import { useState } from "react";
import { SkuLink } from "@/components/sku-link";
import { change, dateRange, metricLabels, type Metric, type Period } from "@/app/home-performance-data";
import type { components } from "@/lib/generated/api-schema";
import { INK, type Size } from "../contract";
import { useBestSellers, useHomePerformance, useHomePeriod, useOrdersInProgress } from "../queries";
import {
  Bars, Change, Columns, Figure, Interactive, Legend, MiniColumns, NewMark, Panel, Photo, Small, Spark, Stat, TipHead, TipNote,
  TipRow, useFit, useSize, YGrid,
} from "./chart";
import { changeText, count, dayMonth, foldRows, nice, num, plural, qty, rand, randShort, rowsThatFit, share, sum } from "./format";
import { HREF } from "./links";
import { Detail, Gate, Good, Muted, PageLink, Table } from "./states";
import s from "./widgets.module.css";
import x from "./sales.module.css";

// ---------- Sales ----------
const pct = (n: number) => `${Number(n.toFixed(1))}%`;
const MEASURES: { key: Metric; long: (n: number) => string; short: (n: number) => string; axis: (n: number) => string }[] = [
  { key: "net_sales_zar", long: rand, short: randShort, axis: randShort },
  { key: "orders", long: count, short: count, axis: count },
  { key: "average_order_zar", long: rand, short: randShort, axis: randShort },
  { key: "gross_margin_percent", long: pct, short: pct, axis: (n) => `${n}%` },
];
const DAYS = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const weekday = (iso: string) => `${DAYS[new Date(`${iso}T00:00:00Z`).getUTCDay()]} ${dayMonth(iso)}`;
/** Any invoice or credit in either period; otherwise there is nothing to chart. */
const sold = (d: { current: Period; previous: Period }) => [...d.current.daily, ...d.previous.daily].some((day) => day.orders || num(day.net_sales_zar));
const series = (p: Period, key: Metric) => p.daily.map((d) => (d[key] === null ? null : Number(d[key])));

export function SalesBody({ size }: { size: Size }) {
  const q = useHomePerformance();
  const [measure, setMeasure] = useState<Metric>("net_sales_zar");
  if (size === "s") return (
    <Gate q={q} shape="small">
      {(d) => {
        const now = num(d.current.totals.net_sales_zar);
        return (
          <Small
            label={`Net sales by day: ${dateRange(d.current)} in blue, ${dateRange(d.previous)} in gray`}
            figure={<Figure value={randShort(now)} change={<Change pct={change(now, d.previous.totals.net_sales_zar)} />} />}
            chart={<Spark series={[{ values: series(d.previous, "net_sales_zar"), color: INK.before }, { values: series(d.current, "net_sales_zar"), color: INK.now }]} />}
          />
        );
      }}
    </Gate>
  );
  return (
    <Gate q={q} shape="line">
      {(d) => {
        if (!sold(d)) return <Muted>No invoices or credits in either period.</Muted>;
        const measures = MEASURES.filter((m) => m.key !== "gross_margin_percent" || q.margin);
        const m = measures.find((mm) => mm.key === measure) ?? measures[0];
        return (
          <div className={x.sales}>
            <div className={x.tabs} role="group" aria-label="Measure to chart">
              {measures.map((mm) => {
                const now = d.current.totals[mm.key];
                const margin = mm.key === "gross_margin_percent";
                return (
                  <button key={mm.key} type="button" className={x.tab} aria-pressed={mm.key === m.key} onClick={() => setMeasure(mm.key)}>
                    <span className={x.tabLabel}>{metricLabels[mm.key]}</span>
                    <strong>{now === null ? "–" : <><span className={x.long}>{mm.long(Number(now))}</span><span className={x.short}>{mm.short(Number(now))}</span></>}</strong>
                    <Change pct={change(now, d.previous.totals[mm.key], margin)} points={margin} compact />
                  </button>
                );
              })}
            </div>
            <div className={x.chart}>
              <Legend items={[
                { color: INK.now, label: "This period", kind: "line" },
                { color: INK.before, label: "Period before", kind: "line" },
              ]} />
              <LineChart
                key={m.key}
                title={metricLabels[m.key]}
                now={series(d.current, m.key)} before={series(d.previous, m.key)}
                dates={d.current.daily.map((dd) => dd.date)} beforeDates={d.previous.daily.map((dd) => dd.date)}
                fmt={m.long} axis={m.axis} integer={m.key === "orders"}
              />
            </div>
          </div>
        );
      }}
    </Gate>
  );
}

/** This period as a blue line with a light wash, the period before in gray, a crosshair comparing both days. */
function LineChart({ title, now, before, dates, beforeDates, fmt, axis, integer }: {
  title: string; now: (number | null)[]; before: (number | null)[]; dates: string[]; beforeDates: string[];
  fmt: (n: number) => string; axis: (n: number) => string; integer: boolean;
}) {
  const [ref, { w, h }] = useSize<HTMLDivElement>();
  const values = [...now, ...before].filter((v): v is number => v !== null);
  const sc = nice(values, h < 150 ? 3 : 4, integer);
  const gutter = Math.max(...sc.ticks.map((t) => axis(t).length)) * 6.6 + 8;
  const top = 22, bottom = 22, right = 8;
  const pw = Math.max(0, w - gutter - right), ph = Math.max(0, h - top - bottom);
  const n = Math.max(now.length, before.length);
  const step = n > 1 ? pw / (n - 1) : pw;
  const X = (i: number) => gutter + (n > 1 ? i * step : pw / 2);
  const Y = (v: number) => top + ph - sc.at(v) * ph;
  const line = (vals: (number | null)[]) => vals.map((v, i) => (v === null ? "" : `${i && vals[i - 1] !== null ? "L" : "M"}${X(i)} ${Y(v)}`)).join("");
  // The wash runs from the line to zero, one closed shape per unbroken run.
  const wash = now.reduce<number[][]>((runs, v, i) => {
    if (v === null) return runs;
    if (i && now[i - 1] !== null) runs[runs.length - 1].push(i); else runs.push([i]);
    return runs;
  }, []).map((run) => `M${X(run[0])} ${Y(0)}${run.map((i) => `L${X(i)} ${Y(now[i]!)}`).join("")}L${X(run[run.length - 1])} ${Y(0)}Z`).join("");
  const best = now.reduce<number>((b, v, i) => (v !== null && (b < 0 || v > now[b]!) ? i : b), -1);
  // Label the last day (today) and every k-th day back from it, never closer than about 56px.
  const labelEvery = Math.max(1, Math.ceil(56 / Math.max(1, step)));
  const ticks = dates.map((_, i) => i).filter((i) => i === n - 1 || ((n - 1 - i) % labelEvery === 0 && X(n - 1) - X(i) >= 64 && X(i) - gutter >= 20));
  const anchorFor = (i: number) => (X(i) < gutter + 60 ? "start" : X(i) > w - 60 ? "end" : "middle");
  const tip = (i: number) => (
    <>
      <TipHead>{title}</TipHead>
      <TipRow color={INK.now} value={now[i] === null || now[i] === undefined ? "–" : fmt(now[i]!)} label={dates[i] ? weekday(dates[i]) : ""} />
      <TipRow color={INK.before} value={before[i] === null || before[i] === undefined ? "–" : fmt(before[i]!)} label={beforeDates[i] ? weekday(beforeDates[i]) : ""} />
    </>
  );
  return (
    <div ref={ref} className={s.fill}>
      {w > 0 && h > 0 && (
        <Interactive label={`${title} by day, this period against the period before. Arrow keys step through the days.`} count={n} tip={tip}>
          {(active) => (
            <svg width={w} height={h} className={s.svg} aria-hidden="true">
              <YGrid sc={sc} y={Y} x0={gutter} x1={w - right} fmt={axis} />
              <line x1={gutter} x2={w - right} y1={Math.round(Y(0)) + 0.5} y2={Math.round(Y(0)) + 0.5} className={s.base} />
              <path d={wash} fill={INK.now} opacity={0.1} />
              <path d={line(before)} fill="none" stroke={INK.before} strokeWidth={2} strokeLinejoin="round" strokeLinecap="round" />
              <path d={line(now)} fill="none" stroke={INK.now} strokeWidth={2} strokeLinejoin="round" strokeLinecap="round" />
              {ticks.map((i) => dates[i] && (
                <text key={i} x={X(i)} y={h - 4} textAnchor={i === n - 1 ? "end" : "middle"} className={s.axis}>{dayMonth(dates[i])}</text>
              ))}
              {best >= 0 && active === null && pw > 200 && (
                <g>
                  <circle cx={X(best)} cy={Y(now[best]!)} r={4} fill={INK.now} className={s.ring} />
                  <text x={X(best) + (anchorFor(best) === "start" ? -4 : anchorFor(best) === "end" ? 4 : 0)} y={Y(now[best]!) - 10} textAnchor={anchorFor(best)} className={s.note}>
                    Best day <tspan className={s.axis}>{dayMonth(dates[best])}</tspan>
                  </text>
                </g>
              )}
              {active !== null && (
                <g>
                  <line x1={X(active) + 0.5} x2={X(active) + 0.5} y1={top} y2={top + ph} className={s.cross} />
                  {before[active] != null && <circle cx={X(active)} cy={Y(before[active]!)} r={4} fill={INK.before} className={s.ring} />}
                  {now[active] != null && <circle cx={X(active)} cy={Y(now[active]!)} r={4} fill={INK.now} className={s.ring} />}
                </g>
              )}
              {Array.from({ length: n }, (_, i) => (
                <rect key={i} data-i={i} x={X(i) - step / 2} y={top} width={Math.max(1, step)} height={ph} fill="transparent" />
              ))}
              {active !== null && <rect data-anchor={active} x={X(active)} y={top} width={1} height={1} fill="none" />}
            </svg>
          )}
        </Interactive>
      )}
    </div>
  );
}

export function SalesSummary() {
  const d = useHomePerformance().data;
  return d ? <>{randShort(num(d.current.totals.net_sales_zar) / Math.max(1, d.current.daily.length))} a day</> : null;
}

export function SalesDetail() {
  const q = useHomePerformance();
  return (
    <Gate q={q}>
      {(d) => {
        const keys = MEASURES.filter((m) => m.key !== "gross_margin_percent" || q.margin);
        const cell = (v: string | number | null, m: (typeof MEASURES)[number]) => (v === null ? "–" : m.long(Number(v)));
        return (
          <Detail href={HREF.sales} link="Open the sales report">
            <Table
              caption={`${dateRange(d.current, true)} against ${dateRange(d.previous, true)}`}
              head={["Measure", { t: "This period", num: true }, { t: "Before", num: true }, { t: "Change", num: true }]}
              rows={keys.map((m) => {
                const margin = m.key === "gross_margin_percent";
                return [metricLabels[m.key], cell(d.current.totals[m.key], m), cell(d.previous.totals[m.key], m), changeText(change(d.current.totals[m.key], d.previous.totals[m.key], margin), margin)];
              })}
            />
            <Table
              caption="By day"
              head={["Day", ...keys.map((m) => ({ t: metricLabels[m.key], num: true }))]}
              rows={[...d.current.daily].reverse().map((day) => [weekday(day.date), ...keys.map((m) => cell(day[m.key], m))])}
            />
          </Detail>
        );
      }}
    </Gate>
  );
}

// ---------- Sales by category ----------
/** "Other" categories last, the rest by net sales. */
export function categoryRows(categories: { name: string; sales_zar: string }[]) {
  const isOther = (name: string) => /^other/i.test(name);
  return categories.map((c) => ({ name: c.name, v: num(c.sales_zar), other: isOther(c.name) }))
    .sort((a, b) => Number(a.other) - Number(b.other) || b.v - a.v);
}

export function CategoriesBody() {
  const q = useHomePerformance();
  const [ref, fit] = useFit(30);
  return (
    <Gate q={q} shape="bars">
      {(d) => {
        const all = categoryRows(d.categories);
        const total = sum(all.map((c) => Math.max(0, c.v)));
        if (!all.length || !total) return <Muted>No sales in this period yet.</Muted>;
        const rows = foldRows(all, fit, (rest) => ({ name: `${rest.length} more`, v: sum(rest.map((c) => c.v)), other: true }));
        const part = (v: number) => share(Math.max(0, v), total);
        return (
          <div ref={ref} className={s.fill}>
            <Bars
              label={`Net sales by category, ${dateRange(d.current)}`}
              rows={rows.map((c) => ({
                key: c.name,
                label: <span title={c.name}>{c.name}</span>,
                bars: [[{ v: c.v, color: c.other ? INK.before : INK.now }]],
                value: randShort(c.v),
                extra: part(c.v),
              }))}
              tip={(i) => <><TipHead>{rows[i].name}</TipHead><TipRow color={INK.now} value={rand(rows[i].v)} label={`${part(rows[i].v)} of net sales`} /></>}
            />
          </div>
        );
      }}
    </Gate>
  );
}
export function CategoriesSummary() {
  const d = useHomePerformance().data;
  const total = d ? sum(d.categories.map((c) => Math.max(0, num(c.sales_zar)))) : 0;
  return total ? <>{randShort(total)} in all</> : null;
}
export function CategoriesDetail() {
  const q = useHomePerformance();
  return (
    <Gate q={q}>
      {(d) => {
        const rows = [...d.categories].sort((a, b) => num(b.sales_zar) - num(a.sales_zar));
        const total = sum(rows.map((c) => num(c.sales_zar)));
        return (
          <Detail href={HREF.sales} link="Open the sales report">
            <Table caption={`Net sales, ${dateRange(d.current, true)}`} head={["Category", { t: "Net sales", num: true }, { t: "Share", num: true }]}
              rows={rows.map((c) => [c.name, rand(num(c.sales_zar)), share(num(c.sales_zar), total)])}
              foot={["Total", rand(total), ""]} />
          </Detail>
        );
      }}
    </Gate>
  );
}

// ---------- Sales by location ----------
export function LocationsBody() {
  const q = useHomePerformance();
  const { locationId, setLocationId } = useHomePeriod();
  return (
    <Gate q={q} shape="bars">
      {(d) => {
        const rows = [...d.locations].sort((a, b) => num(b.net_sales_zar) - num(a.net_sales_zar));
        if (!rows.length) return <Muted>No sales in this period yet.</Muted>;
        const picked = rows.find((r) => r.location_id && r.location_id === locationId);
        const shown = picked ? num(picked.net_sales_zar) : sum(rows.map((r) => num(r.net_sales_zar)));
        return (
          <Panel
            figure={<Figure
              value={rand(shown)}
              short={randShort(shown)}
              note={picked
                ? <span className={x.filter}>Page shows {picked.name} only<button type="button" className={x.clear} onClick={() => setLocationId("")} aria-label={`Show all locations, not only ${picked.name}`}><Close size={16} /></button></span>
                : "Select a branch to filter the page"} />}
            legend={<Legend items={[{ color: INK.now, label: "This period" }, { color: INK.before, label: "Period before" }]} />}
          >
            <Bars
              buttons
              label="Net sales by location, this period against the period before. Select a branch to filter the page."
              rows={rows.map((r) => ({
                key: r.location_id ?? "none",
                label: r.name,
                bars: [[{ v: num(r.net_sales_zar), color: INK.now }], [{ v: num(r.previous_net_sales_zar), color: INK.before }]],
                value: randShort(num(r.net_sales_zar)),
                extra: <Change pct={change(r.net_sales_zar, r.previous_net_sales_zar)} compact />,
                pressed: picked === r,
                disabled: !r.location_id,
              }))}
              onPick={(i) => { const id = rows[i].location_id; if (id) setLocationId(id === locationId ? "" : id); }}
              tip={(i) => {
                const r = rows[i];
                const c = change(r.net_sales_zar, r.previous_net_sales_zar);
                return (
                  <>
                    <TipHead>{r.name}</TipHead>
                    <TipRow color={INK.now} value={rand(num(r.net_sales_zar))} label={plural(r.orders, "invoice")} />
                    <TipRow color={INK.before} value={rand(num(r.previous_net_sales_zar))} label="period before" />
                    {c !== null && <TipRow value={changeText(c)} label="change" />}
                    <TipNote>{r.location_id ? (r === picked ? "Select again to show all" : "Select to filter the page") : "Sales not linked to a branch"}</TipNote>
                  </>
                );
              }}
            />
          </Panel>
        );
      }}
    </Gate>
  );
}
export function LocationsSummary() {
  const d = useHomePerformance().data;
  const { locationId } = useHomePeriod();
  if (!d) return null;
  const picked = d.locations.find((l) => l.location_id && l.location_id === locationId);
  return <>{plural(picked ? picked.orders : sum(d.locations.map((l) => l.orders)), "invoice")}</>;
}
export function LocationsDetail() {
  const q = useHomePerformance();
  return (
    <Gate q={q}>
      {(d) => (
        <Detail href={HREF.sales} link="Open the sales report">
          <p>Sales are counted at the branch of the order or layby they came from. Sales not linked to a branch show as Unassigned.</p>
          <Table caption={`${dateRange(d.current, true)} against ${dateRange(d.previous, true)}`}
            head={["Location", { t: "Net sales", num: true }, { t: "Before", num: true }, { t: "Change", num: true }, { t: "Invoices", num: true }]}
            rows={d.locations.map((l) => [l.name, rand(num(l.net_sales_zar)), rand(num(l.previous_net_sales_zar)), changeText(change(l.net_sales_zar, l.previous_net_sales_zar)), count(l.orders)])} />
        </Detail>
      )}
    </Gate>
  );
}

// ---------- Best sellers ----------
type Best = components["schemas"]["HomeBestSeller"];
const bestContext = (items: Best[]) => ({ key: "home-best-sellers", label: "Best sellers", ids: items.map((b) => b.sku_id) });
export function BestSellersBody({ size }: { size: Size }) {
  const q = useBestSellers();
  const [ref, { w, h }] = useSize<HTMLDivElement>();
  const fit = rowsThatFit(h, 32);
  return (
    <Gate q={q} shape="bars">
      {({ items }) => {
        if (!items.length) return <Muted>Nothing sold in this period yet.</Muted>;
        // On a tablet or phone l is as narrow as m.
        const cols = size === "l" && w >= 800 ? 2 : 1;
        const rows = items.slice(0, fit * cols);
        const max = Math.max(1, ...rows.map((r) => num(r.net_zar)));
        const context = bestContext(items);
        const list = (part: Best[], offset: number) => (
          <Bars
            label={`Best sellers by net sales${offset ? `, ${offset + 1} to ${offset + part.length}` : ""}`}
            max={max}
            rows={part.map((r, i) => ({
              key: r.sku_id,
              label: (
                <SkuLink id={r.sku_id} context={context} className={s.skuLink}>
                  <span className={x.rank}>{offset + i + 1}</span>
                  <Photo id={r.sku_id} version={r.photo_version} size={24} />
                  <span className={s.name}>{r.name}</span>
                </SkuLink>
              ),
              bars: [[{ v: num(r.net_zar), color: INK.now }]],
              value: randShort(num(r.net_zar)),
              extra: num(r.previous_net_zar) > 0 ? <Change pct={change(r.net_zar, r.previous_net_zar)} compact /> : <NewMark />,
            }))}
            tip={(i) => {
              const r = part[i];
              const c = change(r.net_zar, r.previous_net_zar);
              return (
                <>
                  <TipHead>{r.name}</TipHead>
                  <TipRow color={INK.now} value={rand(num(r.net_zar))} label={plural(r.qty, "unit")} />
                  {num(r.previous_net_zar) > 0 ? <TipRow color={INK.before} value={rand(num(r.previous_net_zar))} label="period before" /> : <TipNote>Not sold in the period before</TipNote>}
                  {c !== null && <TipRow value={changeText(c)} label="change" />}
                </>
              );
            }}
          />
        );
        const half = Math.ceil(rows.length / 2);
        return (
          <div ref={ref} className={`${s.fill} ${x.best}`}>
            {cols === 2 ? <div className={x.twoCols}>{list(rows.slice(0, half), 0)}{list(rows.slice(half), half)}</div> : list(rows, 0)}
          </div>
        );
      }}
    </Gate>
  );
}
export function BestSellersSummary() {
  const items = useBestSellers().data?.items;
  return items?.length ? <>{randShort(sum(items.map((b) => num(b.net_zar))))} from the top {items.length}</> : null;
}
export function BestSellersDetail() {
  const q = useBestSellers();
  return (
    <Gate q={q}>
      {({ items }) => (
        <Detail>
          <Table caption="Top 10 by net sales in the period" head={["#", "Product", { t: "Units", num: true }, { t: "Net sales", num: true }, { t: "Before", num: true }]}
            rows={items.map((b, i) => [i + 1, <SkuLink key={b.sku_id} id={b.sku_id} context={bestContext(items)}>{b.name}</SkuLink>, qty(b.qty), rand(num(b.net_zar)), rand(num(b.previous_net_zar))])} />
        </Detail>
      )}
    </Gate>
  );
}

// ---------- Orders in progress ----------
type Stage = components["schemas"]["HomeOrderStage"];
const STAGE: Record<Stage["stage"], string> = { awaiting_stock: "Awaiting stock", ready: "Ready", packed: "Packed", on_the_way: "On the way" };
const SLOW = 30;
/** Orange for orders awaiting stock longer than a month. */
export const stageColor = (o: Stage) => (o.stage === "awaiting_stock" && (o.oldest_days ?? 0) > SLOW ? INK.soon : INK.now);

export function OrdersBody({ size }: { size: Size }) {
  const q = useOrdersInProgress();
  return (
    <Gate q={q} shape={size === "s" ? "small" : "columns"}>
      {({ stages }) => {
        const total = sum(stages.map((o) => o.count));
        const value = sum(stages.map((o) => num(o.value_zar)));
        const late = stages.find((o) => stageColor(o) === INK.soon);
        if (size === "s") return (
          <Small label={stages.map((o) => `${STAGE[o.stage]} ${o.count}`).join(", ")}
            figure={<Figure value={count(total)} note="open orders" />}
            chart={<MiniColumns cols={stages.map((o) => ({ v: o.count, color: stageColor(o) }))} />} />
        );
        if (!total) return <Good>No customer orders waiting. Everything sold has gone out.</Good>;
        const oldest = late ?? stages[0];
        return (
          <Panel
            figure={<Figure value={plural(total, "order")} note={`${rand(value)} not yet delivered`} />}
            stats={<>
              {stages.map((o) => <Stat key={o.stage} label={STAGE[o.stage]} value={count(o.count)} />)}
              <Stat label="Oldest waiting" value={oldest?.oldest_days != null ? `${oldest.oldest_days} days` : "–"} />
            </>}
            legend={<Legend items={[{ color: INK.now, label: "Orders" }, ...(late ? [{ color: INK.soon, label: `Waiting over ${SLOW} days` }] : [])]} />}
          >
            <Columns
              integer arrows
              label="Customer orders by stage, from awaiting stock to on the way"
              axis={count}
              cols={stages.map((o) => ({ label: STAGE[o.stage], short: o.stage === "awaiting_stock" ? "Awaiting" : undefined, sub: randShort(num(o.value_zar)), up: o.count, color: stageColor(o) }))}
              labelled={stages.map((_, i) => i)}
              tip={(i) => {
                const o = stages[i];
                return (
                  <>
                    <TipHead>{STAGE[o.stage]}</TipHead>
                    <TipRow color={stageColor(o)} value={plural(o.count, "order")} label={rand(num(o.value_zar))} />
                    {o.oldest_days !== null && <TipRow value={`${o.oldest_days} days`} label="oldest" />}
                  </>
                );
              }}
            />
          </Panel>
        );
      }}
    </Gate>
  );
}
export function OrdersSummary() {
  const stages = useOrdersInProgress().data?.stages;
  const oldest = Math.max(0, ...(stages ?? []).map((o) => o.oldest_days ?? 0));
  return oldest ? <>Oldest {plural(oldest, "day")}</> : null;
}
export function OrdersDetail() {
  const q = useOrdersInProgress();
  return (
    <Gate q={q}>
      {({ stages, items }) => (
        <Detail href={HREF.orders} link="Open orders">
          <Table caption="By stage" head={["Stage", { t: "Orders", num: true }, { t: "Value", num: true }, { t: "Oldest", num: true }]}
            rows={stages.map((o) => [STAGE[o.stage], count(o.count), rand(num(o.value_zar)), o.oldest_days === null ? "–" : `${o.oldest_days} days`])} />
          <Table caption="Open orders, oldest first" head={["Order", "Customer", "Stage", { t: "Days", num: true }, { t: "Value", num: true }]}
            rows={items.map((o) => [<PageLink key={o.id} href={`/orders/${o.id}`}>{o.number}</PageLink>, o.customer_name, STAGE[o.stage], count(o.days), rand(num(o.value_zar))])} />
        </Detail>
      )}
    </Gate>
  );
}
