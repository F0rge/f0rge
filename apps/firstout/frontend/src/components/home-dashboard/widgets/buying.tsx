"use client";
// Sold, needs ordering; Running low; Stock arriving.
import { Checkbox, NumberInput, RadioButton, RadioButtonGroup } from "@carbon/react";
import { useEffect, useState } from "react";
import { SkuLink } from "@/components/sku-link";
import { formatDateTime } from "@/lib/dates";
import type { components } from "@/lib/generated/api-schema";
import { DEFAULT_RUNNING_LOW, INK, type RunningLowRule, type Size } from "../contract";
import { useArriving, useNeedsOrdering, useRunningLow, useRunningLowRule } from "../queries";
import { Columns, Figure, Interactive, Legend, MiniColumns, Panel, Photo, Segments, Small, Stat, TipHead, TipRow, useFit, useSize } from "./chart";
import { count, dayMonth, num, plural, qty, rand, randShort, sum } from "./format";
import { HREF } from "./links";
import { Detail, Gate, Good, Muted, PageLink, Table } from "./states";
import s from "./widgets.module.css";
import x from "./buying.module.css";

type Schema = components["schemas"];

// ---------- Sold, needs ordering ----------
type ToOrder = Schema["HomeNeedsOrderingItem"];
const supplierOf = (p: ToOrder) => p.supplier_name ?? "No supplier";

/** Suppliers with what to order from each, the most units first. */
export function bySupplier(items: ToOrder[]) {
  const groups = new Map<string, ToOrder[]>();
  for (const p of items) groups.set(supplierOf(p), [...(groups.get(supplierOf(p)) ?? []), p]);
  return [...groups].map(([supplier, list]) => ({ supplier, items: list, units: sum(list.map((p) => p.to_order_qty)) }))
    .sort((a, b) => b.units - a.units);
}

const legendToOrder = (shop: boolean) => [
  { color: INK.now, label: "Sold" },
  { color: INK.nowSoft, label: "On hand or on order", kind: "soft" as const },
  ...(shop ? [{ color: INK.shop, label: "Shoppers waiting" }] : []),
];
const toOrderContext = (items: ToOrder[]) => ({ key: "home-to-order", label: "Sold, needs ordering", ids: items.map((p) => p.sku_id) });

function whyTip(p: ToOrder, shop: boolean) {
  const paid = num(p.deposits_zar);
  return (
    <>
      <TipHead>{p.name}</TipHead>
      {p.sold_qty > 0 && <TipRow color={INK.now} value={`${qty(p.sold_qty)} sold`} label={`on ${plural(p.documents.length, "customer order")}${paid ? `, ${rand(paid)} paid` : ""}`} />}
      {p.covered_qty > 0 && <TipRow color={INK.nowSoft} value={qty(p.covered_qty)} label={[p.on_hand && `${qty(p.on_hand)} on hand`, p.on_order && `${qty(p.on_order)} on order`].filter(Boolean).join(", ")} />}
      {shop && p.shoppers_waiting > 0 && <TipRow color={INK.shop} value={plural(p.shoppers_waiting, "shopper")} label="waiting for an email" />}
      <TipRow value={`Order ${qty(p.to_order_qty)}`} label={supplierOf(p)} />
    </>
  );
}

/** Unit blocks on one shared scale: sold (blue), the part already covered (pale), shoppers waiting (teal). */
function Units({ p, max, width, shop }: { p: ToOrder; max: number; width: number; shop: boolean }) {
  const unit = Math.min(16, width / Math.max(1, max));
  const blocks = unit >= 6;
  const part = (n: number, color: string, key: string) => n > 0 && (
    <span key={key} style={{
      width: n * unit - (blocks ? 0 : 2), background: blocks ? `linear-gradient(90deg, ${color} calc(100% - 2px), transparent 0) 0 0 / ${unit}px 100% repeat-x` : color,
    }} />
  );
  return (
    <span className={x.units} style={{ width }}>
      {part(p.covered_qty, INK.nowSoft, "c")}
      {part(p.sold_qty - p.covered_qty, INK.now, "s")}
      {shop && part(p.shoppers_waiting, INK.shop, "w")}
    </span>
  );
}

export function ToOrderBody({ size }: { size: Size }) {
  const q = useNeedsOrdering();
  const [ref, fit] = useFit((w) => (w && w <= 400 ? 52 : 36), 22);
  const [unitsRef, { w: unitsW }] = useSize<HTMLSpanElement>();
  return (
    <Gate q={q} shape={size === "s" ? "small" : "table"}>
      {({ items: list, shoppers_as_of }) => {
        const shop = shoppers_as_of !== null;
        const sold = sum(list.map((p) => p.sold_qty - p.covered_qty));
        const covered = sum(list.map((p) => p.covered_qty));
        const waiting = shop ? sum(list.map((p) => p.shoppers_waiting)) : 0;
        if (size === "s") return (
          <Small label={`${qty(sold)} sold and not covered, ${qty(covered)} covered${shop ? `, ${count(waiting)} shoppers waiting` : ""}`}
            figure={<Figure value={count(list.length)} note={list.length === 1 ? "product to order" : "products to order"} />}
            chart={<Segments parts={[{ v: covered, color: INK.nowSoft }, { v: sold, color: INK.now }, { v: waiting, color: INK.shop }]} />} />
        );
        if (!list.length) return <Good>Nothing to order. Everything customers bought{shop ? " or asked for" : ""} is in stock or on order.</Good>;
        const rows = list.slice(0, fit);
        const max = Math.max(...rows.map((p) => p.sold_qty + (shop ? p.shoppers_waiting : 0)));
        const context = toOrderContext(list);
        const oldest = Math.max(0, ...list.flatMap((p) => p.documents.map((d) => d.days_waiting)));
        return (
          <Panel
            tight
            figure={<Figure value={plural(sum(list.map((p) => p.to_order_qty)), "unit")} note="to order" />}
            stats={<>
              <Stat label="Deposits paid" value={randShort(sum(list.map((p) => num(p.deposits_zar))))} />
              {shop && <Stat label="Shoppers waiting" value={count(waiting)} />}
              <Stat label="Oldest customer order" value={oldest ? plural(oldest, "day") : "–"} />
            </>}
            legend={<div className={x.legendLine}><Legend items={legendToOrder(shop)} />{list.length > rows.length && <span className={x.moreNote}>{count(list.length - rows.length)} more</span>}</div>}
          >
            <div ref={ref} className={s.fill}>
              <Interactive label="Products to order, read only. Arrow keys step through them." count={rows.length} tip={(i) => whyTip(rows[i], shop)} className={x.listWrap}>
                {(active) => (
                  <div className={x.list} role="table" aria-label="Products to order">
                    <div className={x.head} role="row">
                      <span role="columnheader" className={x.prodCol}>Product</span>
                      <span role="columnheader" className={x.supplier}>Supplier</span>
                      <span role="columnheader" ref={unitsRef} className={x.unitsHead}>{shop ? "Sold and waiting" : "Sold"}</span>
                      <span role="columnheader" className={`${x.num} ${x.paid}`}>Deposits</span>
                      <span role="columnheader" className={x.num}>To order</span>
                    </div>
                    {rows.map((p, i) => (
                      <div key={p.sku_id} role="row" data-i={i} className={`${x.row} ${active !== null && active !== i ? s.dim : ""}`}>
                        <span role="cell" className={x.prodCol}>
                          <SkuLink id={p.sku_id} context={context} className={s.skuLink}>
                            <Photo id={p.sku_id} version={p.photo_version} size={28} />
                            <span className={s.name}>{p.name}</span>
                          </SkuLink>
                        </span>
                        <span role="cell" className={x.supplier}>{supplierOf(p)}</span>
                        <span role="cell" data-anchor={i} className={x.unitsCell}><Units p={p} max={max} width={Math.max(40, unitsW || 120)} shop={shop} /></span>
                        <span role="cell" className={`${x.num} ${x.paid}`}>{num(p.deposits_zar) ? rand(num(p.deposits_zar)) : "–"}</span>
                        <span role="cell" className={`${x.num} ${x.order}`}>{qty(p.to_order_qty)}</span>
                      </div>
                    ))}
                  </div>
                )}
              </Interactive>
            </div>
          </Panel>
        );
      }}
    </Gate>
  );
}
export function ToOrderSummary() {
  const list = useNeedsOrdering().data?.items;
  if (!list) return null;
  return <>{list.length ? `${plural(list.length, "product")}, ${plural(bySupplier(list).length, "supplier")}` : "Nothing to order"}</>;
}
const documentHref = (d: ToOrder["documents"][number]) =>
  d.kind === "layby" ? `/laybys?${new URLSearchParams({ "laybys.q": d.number })}` : `/orders/${d.id}`;

export function ToOrderDetail() {
  const q = useNeedsOrdering();
  return (
    <Gate q={q}>
      {({ items: list, shoppers_as_of }) => {
        const shop = shoppers_as_of !== null;
        const context = toOrderContext(list);
        return (
          <Detail href={HREF.purchaseOrders} link="Open purchase orders">
            <p>
              Products customers have paid for{shop ? ", or shoppers are waiting on," : ""} with not enough on hand or on order.
              An item leaves this list once a purchase order in Firstout covers it.
              {shoppers_as_of && ` Shoppers waiting as the shop last reported, ${formatDateTime(shoppers_as_of)}.`}
            </p>
            {!list.length && <p>Nothing to order right now.</p>}
            {bySupplier(list).map(({ supplier, items, units }) => (
              <section key={supplier}>
                <h3>{supplier} · order {qty(units)}</h3>
                <div className={s.tableScroll} tabIndex={0} role="region" aria-label={`To order from ${supplier}`}><table className={s.table} aria-label={`To order from ${supplier}`}>
                  <thead><tr><th scope="col">Product</th><th className={s.num} scope="col">Days waiting</th><th className={s.num} scope="col">Paid</th><th className={s.num} scope="col">Order</th></tr></thead>
                  <tbody>
                    {items.flatMap((p) => [
                      <tr key={p.sku_id}>
                        <td><SkuLink id={p.sku_id} context={context}>{p.name}</SkuLink><br /><small className={x.why}>
                          {[p.sold_qty && `${qty(p.sold_qty)} sold`, p.on_hand && `${qty(p.on_hand)} on hand`, p.on_order && `${qty(p.on_order)} on order`,
                            shop && p.shoppers_waiting && `${plural(p.shoppers_waiting, "shopper")} waiting`].filter(Boolean).join(" · ")}
                        </small></td>
                        <td className={s.num}>{p.oldest_wait_days || "–"}</td>
                        <td className={s.num}>{num(p.deposits_zar) ? rand(num(p.deposits_zar)) : "–"}</td>
                        <td className={s.num}><strong>{qty(p.to_order_qty)}</strong></td>
                      </tr>,
                      ...p.documents.map((d) => (
                        <tr key={`${p.sku_id}-${d.id}`} className={s.sub}>
                          <td>{d.kind === "layby" ? "Layby" : "Order"} <PageLink href={documentHref(d)}>{d.number}</PageLink>, {d.customer_name}, {qty(d.qty)}</td>
                          <td className={s.num}>{d.days_waiting}</td>
                          <td className={s.num}>{rand(num(d.amount_paid))} of {randShort(num(d.total_inc_vat))}</td>
                          <td />
                        </tr>
                      )),
                    ])}
                  </tbody>
                </table></div>
              </section>
            ))}
          </Detail>
        );
      }}
    </Gate>
  );
}

// ---------- Running low ----------
type Low = Schema["HomeRunningLowItem"];
const DAYS = [30, 60, 90, 180] as const;
export const shortRule = (r: RunningLowRule) => `${r.max_on_hand} or fewer on hand, sold in ${r.days} days${r.include_do_not_reorder ? ", Do not reorder too" : ""}`;
export const ruleText = (r: RunningLowRule) => `${r.max_on_hand} or fewer on hand, sold in the last ${r.days} days${r.include_do_not_reorder ? ", Do not reorder included" : ""}`;
/** None left; out before a new order could arrive; or neither. */
export const lowState = (p: Low) => (p.on_hand <= 0 ? "none" : p.days_left < p.lead_time_days ? "soon" : "ok");
const LOW_INK = { none: INK.late, soon: INK.soon, ok: INK.now };
export function leftText(p: Low) {
  if (p.on_hand <= 0) return "None left";
  return p.days_left < 1 ? "Under a day" : plural(p.days_left, "day");
}
const lowContext = (items: Low[]) => ({ key: "home-running-low", label: "Running low", ids: items.map((p) => p.sku_id) });

export function RunningLowBody({ size }: { size: Size }) {
  const q = useRunningLow();
  const { rule } = useRunningLowRule();
  const [ref, fit] = useFit((w) => (w && w <= 400 ? 42 : 34), 24);
  return (
    <Gate q={q} shape={size === "s" ? "small" : "table"}>
      {({ items: list }) => {
        const by = { none: 0, soon: 0, ok: 0 };
        list.forEach((p) => by[lowState(p)]++);
        if (size === "s") return (
          <Small label={`${by.none} none left, ${by.soon} run out before a new order could arrive, ${by.ok} others`}
            figure={<Figure value={count(list.length)} note={by.none ? `${by.none} none left` : "running low"} />}
            chart={<Segments parts={[{ v: by.none, color: INK.late }, { v: by.soon, color: INK.soon }, { v: by.ok, color: INK.now }]} />} />
        );
        const rows = list.slice(0, fit);
        const scale = Math.max(30, ...rows.map((p) => Math.max(p.lead_time_days, Math.min(p.days_left, 180))));
        const context = lowContext(list);
        return (
          <div className={x.low}>
            <div className={x.lowHead}>
              <span className={s.rule} title={ruleText(rule)}>{shortRule(rule)}</span>
              <Legend items={[{ color: INK.soon, label: "Out before restock" }, { color: "#161616", label: "Restock time", kind: "line" }]} />
            </div>
            {!list.length ? <Good>Nothing is running low under this rule.</Good> : (
              <div ref={ref} className={s.fill}>
                <Interactive label="Running low, read only. Arrow keys step through the products." count={rows.length} className={x.listWrap} tip={(i) => {
                  const p = rows[i];
                  return (
                    <>
                      <TipHead>{p.name}</TipHead>
                      <TipRow color={LOW_INK[lowState(p)]} value={leftText(p)} label={p.on_hand > 0 ? "of stock left at the recent rate" : `sold ${qty(p.sold_qty)} in ${rule.days} days`} />
                      <TipRow color="#161616" value={`${p.lead_time_days} days`} label={`to restock${p.lead_time_is_default ? " (usual)" : ""}`} />
                      <TipRow value={`${qty(p.on_hand)} on hand`} label={p.on_order ? `${qty(p.on_order)} on order` : p.supplier_name ?? undefined} />
                    </>
                  );
                }}>
                  {(active) => (
                    <table className={x.table}>
                      <thead><tr>
                        <th scope="col">Product</th>
                        <th scope="col" className={x.supplier}>Supplier</th>
                        <th scope="col" className={x.num}>On hand</th>
                        <th scope="col" className={`${x.num} ${x.soldCol}`}>Sold</th>
                        <th scope="col" className={x.barCol}>Days of stock left</th>
                      </tr></thead>
                      <tbody>
                        {rows.map((p, i) => {
                          const state = lowState(p);
                          const left = Math.min(p.days_left, scale);
                          return (
                            <tr key={p.sku_id} data-i={i} className={active !== null && active !== i ? s.dim : undefined}>
                              <td><SkuLink id={p.sku_id} context={context} className={s.skuLink}><Photo id={p.sku_id} version={p.photo_version} size={24} /><span className={s.name}>{p.name}</span></SkuLink></td>
                              <td className={x.supplier}>{p.supplier_name ?? "–"}</td>
                              <td className={x.num}>{qty(p.on_hand)}</td>
                              <td className={`${x.num} ${x.soldCol}`}>{qty(p.sold_qty)}</td>
                              <td className={x.barCol}>
                                {state === "none" ? <span className={x.noneLeft} data-anchor={i}><strong>None left</strong><span className={x.comma}>, </span>{p.lead_time_days} days to restock</span> : (
                                <span className={x.daysBar} data-anchor={i}>
                                  <span className={x.track}>
                                    <span className={x.leadTrack} style={{ width: `${(100 * p.lead_time_days) / scale}%` }} />
                                    <span className={x.fillBar} style={{ width: `max(4px, ${(100 * left) / scale}%)`, background: LOW_INK[state] }} />
                                    <span className={x.lead} style={{ left: `${(100 * p.lead_time_days) / scale}%` }} />
                                  </span>
                                  <span className={x.left}>{leftText(p)}</span>
                                </span>)}
                              </td>
                            </tr>
                          );
                        })}
                      </tbody>
                    </table>
                  )}
                </Interactive>
              </div>
            )}
          </div>
        );
      }}
    </Gate>
  );
}
export function RunningLowSummary() {
  const list = useRunningLow().data?.items;
  return list?.length ? <>{plural(list.length, "product")}</> : null;
}

/** The rule's settings. The number saves once typing pauses or the field loses focus, not on every key. */
function RuleSettings() {
  const { rule, setRule, canSave, saveFailed } = useRunningLowRule();
  const [typed, setTyped] = useState<number | null>(null);
  const save = (patch: Partial<RunningLowRule>) => {
    const next = { ...rule, ...(typed === null ? {} : { max_on_hand: typed }), ...patch };
    setTyped(null);
    if ((Object.keys(next) as (keyof RunningLowRule)[]).some((k) => next[k] !== rule[k])) setRule(next);
  };
  useEffect(() => {
    if (typed === null) return;
    const timer = setTimeout(() => {
      setTyped(null);
      if (typed !== rule.max_on_hand) setRule({ ...rule, max_on_hand: typed });
    }, 600);
    return () => clearTimeout(timer);
  }, [typed, rule, setRule]);
  const isDefault = (Object.keys(DEFAULT_RUNNING_LOW) as (keyof RunningLowRule)[]).every((k) => rule[k] === DEFAULT_RUNNING_LOW[k]);
  return (
    <fieldset className={s.settings} disabled={!canSave} aria-label="Rule for Running low">
      <p className={x.ruleLine}>{ruleText({ ...rule, max_on_hand: typed ?? rule.max_on_hand })}</p>
      <NumberInput id="home-low-threshold" label="On hand at most" min={0} max={99} step={1} value={typed ?? rule.max_on_hand} size="sm"
        onBlur={() => save({})}
        onChange={(_, { value }) => {
          const v = Math.max(0, Math.min(99, Math.round(Number(value))));
          if (value !== "" && Number.isFinite(v)) setTyped(v);
        }} />
      <RadioButtonGroup legendText="Sold in the last" name="home-low-days" orientation="horizontal" valueSelected={String(rule.days)}
        onChange={(v) => save({ days: Number(v) as RunningLowRule["days"] })}>
        {DAYS.map((d) => <RadioButton key={d} id={`home-low-days-${d}`} labelText={`${d} days`} value={String(d)} />)}
      </RadioButtonGroup>
      <Checkbox id="home-low-dnr" labelText="Include Do not reorder items" checked={rule.include_do_not_reorder}
        onChange={(_, { checked }) => save({ include_do_not_reorder: checked })} />
      {/* The page's own notice is behind this panel. */}
      {saveFailed && <p role="alert" className={x.ruleError}>Couldn’t save this rule. It is back to how it was.</p>}
      {!canSave && <p className={x.ruleNote}>Your saved page couldn’t be loaded, so this rule can’t be changed now.</p>}
      <div className={s.settingsRow}>
        <span className={x.ruleNote}>Days left use the recent rate of sale; products without a lead time use the usual one.</span>
        {!isDefault && <button type="button" className={`cds--link ${x.reset}`} onClick={() => { setTyped(null); setRule(DEFAULT_RUNNING_LOW); }}>Back to the default</button>}
      </div>
    </fieldset>
  );
}

export function RunningLowDetail() {
  const q = useRunningLow();
  return (
    <Detail href={HREF.reorder} link="Open Reorder">
      <RuleSettings />
      <Gate q={q}>
        {({ items: list }) => (
          <Table caption={plural(list.length, "product")} head={["Product", { t: "On hand", num: true }, { t: "Sold", num: true }, { t: "Days left", num: true }, { t: "Lead time", num: true }]}
            rows={list.map((p) => [<SkuLink key={p.sku_id} id={p.sku_id} context={lowContext(list)}>{p.name}</SkuLink>, qty(p.on_hand), qty(p.sold_qty), leftText(p), `${p.lead_time_days} days`])} />
        )}
      </Gate>
    </Detail>
  );
}

// ---------- Stock arriving ----------
type Arriving = Schema["HomeArrivingResponse"];
const weekLabel = (start: string, i: number) => (i === 0 ? "This week" : dayMonth(start));
function arrivingCols(a: Arriving) {
  return [
    ...(a.late_units ? [{ label: "Late", up: a.late_units, color: INK.late, keep: true }] : []),
    ...a.weeks.map((w, i) => ({ label: weekLabel(w.week_start, i), up: w.units, color: INK.now, mark: i === 0 })),
  ];
}

export function ArrivingBody({ size }: { size: Size }) {
  const q = useArriving();
  return (
    <Gate q={q} shape={size === "s" ? "small" : "columns"}>
      {(a) => {
        const units = sum(a.weeks.map((w) => w.units));
        const cols = arrivingCols(a);
        if (size === "s") return (
          <Small label={cols.map((c) => `${c.label} ${qty(c.up)}`).join(", ")}
            figure={<Figure value={qty(units)} note="units in 8 weeks" />}
            chart={<MiniColumns cols={cols.map((c) => ({ v: c.up, color: c.color }))} />} />
        );
        if (!units && !a.late_units && !a.unknown_units && !a.later_units) return <Muted>Nothing on order with suppliers.</Muted>;
        const biggest = cols.reduce((b, c, i) => (c.up > cols[b].up ? i : b), 0);
        return (
          <Panel
            figure={<Figure value={plural(units, "unit")} note={`due in the next 8 weeks${a.unknown_units ? `, ${qty(a.unknown_units)} with no date` : ""}`} />}
            stats={<>
              <Stat label="Late" value={qty(a.late_units)} />
              <Stat label="This week" value={qty(a.weeks[0]?.units ?? 0)} />
              <Stat label="No expected date" value={qty(a.unknown_units)} />
            </>}
            legend={<Legend items={[{ color: INK.now, label: "Expected" }, ...(a.late_units ? [{ color: INK.late, label: "Late" }] : [])]} />}
          >
            <Columns integer label="Units expected by week, late units first" axis={count} cols={cols}
              labelled={[...new Set([biggest, ...(a.late_units ? [0] : [])])]}
              tip={(i) => {
                const c = cols[i];
                const late = c.label === "Late";
                return (
                  <>
                    <TipHead>{late ? "Late" : `Week of ${dayMonth(a.weeks[a.late_units ? i - 1 : i].week_start)}`}</TipHead>
                    <TipRow color={c.color} value={plural(c.up, "unit")} label={late ? "expected before today" : "expected"} />
                  </>
                );
              }} />
          </Panel>
        );
      }}
    </Gate>
  );
}
export function ArrivingSummary() {
  const a = useArriving().data;
  return a ? <>{plural(a.items.length, "purchase order")}</> : null;
}
export function ArrivingDetail() {
  const q = useArriving();
  return (
    <Gate q={q}>
      {(a) => (
        <Detail href={HREF.arriving} link="Open purchase orders">
          <p>Expected date is the order date plus the product’s lead time. Products without a lead time have no expected date.</p>
          <Table caption="By week" head={["Week", { t: "Units", num: true }]}
            rows={[
              ["Late", qty(a.late_units)],
              ...a.weeks.map((w, i) => [i === 0 ? `This week (${dayMonth(w.week_start)})` : `Week of ${dayMonth(w.week_start)}`, qty(w.units)]),
              ["After 8 weeks", qty(a.later_units)],
              ["No expected date", qty(a.unknown_units)],
            ]} />
          <Table caption="Purchase orders" head={["Order", "Supplier", { t: "Units", num: true }, { t: "Expected", num: true }]}
            rows={a.items.map((r) => [
              <PageLink key={r.id} href={`/purchase-orders/${r.id}`}>{r.po_number}</PageLink>, r.supplier_name, qty(r.units),
              r.expected_on ? (r.late_days ? plural(r.late_days, "day") + " late" : dayMonth(r.expected_on)) : "No date",
            ])} />
        </Detail>
      )}
    </Gate>
  );
}
