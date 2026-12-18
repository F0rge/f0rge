"use client";
// Stock by age, Money owed to you, Bills to pay, Cash in and out.
import { customerInvoicesHref } from "@/lib/api";
import type { components } from "@/lib/generated/api-schema";
import { INK, type Size } from "../contract";
import { useBillsToPay, useCash, useOwed, useStockAge } from "../queries";
import { Bars, Columns, Figure, Interactive, Legend, MiniColumns, Panel, Segments, Small, Stat, TipHead, TipRow, useFit, useSize } from "./chart";
import { count, dayMonth, foldRows, num, plural, qty, rand, randShort, share, signed, sum } from "./format";
import { HREF } from "./links";
import { Detail, Gate, Good, Muted, PageLink, Table } from "./states";
import s from "./widgets.module.css";
import x from "./money.module.css";

type Schema = components["schemas"];

// ---------- Stock by age ----------
const AGES = ["Up to 60 days", "61 to 120 days", "121 to 180 days", "Over 180 days"];
const AGE_KEYS = ["Up to 60", "61 to 120", "121 to 180", "Over 180 days"];
const AGE_INK = [INK.age[0], INK.age[1], INK.age[2], INK.soon];
type Age = Schema["HomeStockAgeCategory"];
/** Cost when the API sends it (stock.cost.view), else units. */
const ageValues = (a: Age) => (a.cost_zar ? a.cost_zar.map(num) : a.units);
/** Totals per age band across categories. */
export const ageTotals = (items: Age[]) => [0, 1, 2, 3].map((b) => sum(items.map((a) => ageValues(a)[b])));

export function StockAgeBody({ size }: { size: Size }) {
  const q = useStockAge();
  const [ref, fit] = useFit(28);
  return (
    <Gate q={q} shape={size === "s" ? "small" : "bars"}>
      {({ items }) => {
        const money = items.some((a) => a.cost_zar);
        const fmt = money ? rand : (n: number) => plural(n, "unit");
        const short = money ? randShort : qty;
        const totals = ageTotals(items);
        const all = sum(totals);
        const old = totals[3];
        if (size === "s") return <Small label={AGES.map((l, i) => `${l} ${fmt(totals[i])}`).join(", ")} figure={<Figure value={short(old)} note={money ? "over 180 days" : "units over 180 days"} />}
          chart={<Segments parts={totals.map((v, i) => ({ v, color: AGE_INK[i] }))} />} />;
        if (!all) return <Muted>No stock on hand.</Muted>;
        const sorted = [...items].sort((a, b) => sum(ageValues(b)) - sum(ageValues(a))).map((a) => ({ name: a.category, v: ageValues(a) }));
        const rows = foldRows(sorted, fit, (rest) => ({ name: `${rest.length} more`, v: [0, 1, 2, 3].map((b) => sum(rest.map((a) => a.v[b]))) }));
        return (
          <Panel
            figure={<Figure value={fmt(old)} short={money ? randShort(old) : undefined} note={`over 180 days (${share(old, all)})`} />}
            stats={AGES.map((l, i) => <Stat key={l} label={l} value={short(totals[i])} />)}
            legend={<Legend items={AGE_KEYS.map((label, i) => ({ color: AGE_INK[i], label }))} />}
          >
            <div ref={ref} className={s.fill}>
              <Bars
                label={`${money ? "Cost" : "Units"} of stock on hand by category and how long ago it last arrived`}
                rows={rows.map((r) => ({ key: r.name, label: <span title={r.name}>{r.name}</span>, bars: [r.v.map((v, i) => ({ v, color: AGE_INK[i] }))], value: short(sum(r.v)) }))}
                tip={(i) => (
                  <>
                    <TipHead>{rows[i].name} · {fmt(sum(rows[i].v))}</TipHead>
                    {[3, 2, 1, 0].map((b) => <TipRow key={b} color={AGE_INK[b]} value={fmt(rows[i].v[b])} label={AGES[b]} />)}
                  </>
                )}
              />
            </div>
          </Panel>
        );
      }}
    </Gate>
  );
}
export function StockAgeSummary() {
  const items = useStockAge().data?.items;
  if (!items) return null;
  const all = sum(ageTotals(items));
  return <>{items.some((a) => a.cost_zar) ? randShort(all) : plural(all, "unit")} in stock</>;
}
export function StockAgeDetail() {
  const q = useStockAge();
  return (
    <Gate q={q}>
      {({ items }) => {
        const money = items.some((a) => a.cost_zar);
        const fmt = money ? rand : qty;
        return (
          <Detail href={HREF.stock} link="Open the stock report">
            <p>{money ? "Cost of stock on hand" : "Units on hand (costs are hidden for your role)"}, by how long ago it last arrived. Stock never received on a purchase order counts from the day the product was added.</p>
            <Table label="Stock by age and category" head={["Category", ...AGES.map((t) => ({ t: t.replace(" days", ""), num: true })), { t: "Total", num: true }]}
              rows={items.map((a) => [a.category, ...ageValues(a).map(fmt), fmt(sum(ageValues(a)))])}
              foot={["Total", ...ageTotals(items).map(fmt), fmt(sum(ageTotals(items)))]} />
          </Detail>
        );
      }}
    </Gate>
  );
}

// ---------- Money owed to you ----------
const OWED: Record<Schema["HomeOwedBucket"]["key"], { label: string; key: string; color: string }> = {
  not_due: { label: "Not yet due", key: "Not due", color: INK.now },
  "1_30": { label: "1 to 30 days late", key: "1 to 30", color: INK.lateness[0] },
  "31_60": { label: "31 to 60 days late", key: "31 to 60", color: INK.lateness[1] },
  "61_plus": { label: "Over 60 days late", key: "Over 60", color: INK.lateness[2] },
};
export const lateInk = (days: number) => (days > 60 ? INK.lateness[2] : days > 30 ? INK.lateness[1] : INK.lateness[0]);

/** Tall segmented bar: each part labelled inside only when its amount fits. */
function TallBar({ parts, label }: { parts: { v: number; color: string; name: string; text: string; dark?: boolean }[]; label: string }) {
  const [ref, { w }] = useSize<HTMLDivElement>();
  const live = parts.filter((p) => p.v > 0);
  const total = sum(live.map((p) => p.v));
  const gaps = (live.length - 1) * 2;
  return (
    <div ref={ref} className={x.tallWrap}>
      <Interactive label={label} count={live.length} tip={(i) => <><TipHead>{live[i].name}</TipHead><TipRow color={live[i].color} value={rand(live[i].v)} label={share(live[i].v, total)} /></>}>
        {(active) => (
          <div className={s.segTall}>
            {live.map((p, i) => {
              const px = ((w - gaps) * p.v) / total;
              return (
                <span key={p.name} data-i={i} style={{ flexGrow: p.v, flexBasis: 0, background: p.color, color: p.dark ? "#161616" : "#fff", opacity: active !== null && active !== i ? 0.45 : 1 }}>
                  {px > p.text.length * 7 + 14 ? p.text : ""}
                </span>
              );
            })}
          </div>
        )}
      </Interactive>
    </div>
  );
}

export function OwedBody({ size }: { size: Size }) {
  const q = useOwed();
  const [ref, fit] = useFit(28, 20);
  return (
    <Gate q={q} shape={size === "s" ? "small" : "bars"}>
      {({ buckets, items }) => {
        const total = sum(buckets.map((o) => num(o.zar)));
        const overdue = sum(buckets.filter((o) => o.key !== "not_due").map((o) => num(o.zar)));
        const parts = buckets.map((o) => ({ v: num(o.zar), color: OWED[o.key].color, name: OWED[o.key].label, text: randShort(num(o.zar)), dark: o.key === "1_30" }));
        if (size === "s") return <Small label={parts.map((p) => `${p.name} ${rand(p.v)}`).join(", ")} figure={<Figure value={randShort(overdue)} note="overdue" />} chart={<Segments parts={parts} />} />;
        if (!total) return <Good>Nobody owes you anything right now.</Good>;
        const late = items.filter((r) => num(r.overdue_zar) > 0).sort((a, b) => num(b.overdue_zar) - num(a.overdue_zar));
        const rows = late.slice(0, fit);
        return (
          <Panel
            figure={<Figure value={rand(overdue)} short={randShort(overdue)} note={`overdue of ${randShort(total)} owed`} />}
            stats={buckets.map((o) => <Stat key={o.key} label={OWED[o.key].label} value={randShort(num(o.zar))} />)}
            legend={<Legend items={buckets.map((o) => ({ color: OWED[o.key].color, label: OWED[o.key].key }))} />}
          >
            <div className={x.owed}>
              <TallBar label="Money owed by how late it is" parts={parts} />
              {late.length ? (
                <div className={x.payers}>
                  <span className={x.caption}>Biggest late payers</span>
                  <div ref={ref} className={s.fill}>
                    <Bars
                      label="Customers with overdue invoices, biggest first"
                      rows={rows.map((r) => ({
                        key: r.id, label: <PageLink className={s.name} href={customerInvoicesHref(r.customer_name)}>{r.customer_name}</PageLink>,
                        bars: [[{ v: num(r.overdue_zar), color: lateInk(r.oldest_days) }]], value: randShort(num(r.overdue_zar)), extra: `${r.oldest_days} d`,
                      }))}
                      tip={(i) => (
                        <>
                          <TipHead>{rows[i].customer_name}</TipHead>
                          <TipRow color={lateInk(rows[i].oldest_days)} value={rand(num(rows[i].overdue_zar))} label={`overdue, oldest ${rows[i].oldest_days} days`} />
                          <TipRow value={rand(num(rows[i].owed_zar))} label="owed in all" />
                        </>
                      )}
                    />
                  </div>
                </div>
              ) : <Good>Nobody is late.</Good>}
            </div>
          </Panel>
        );
      }}
    </Gate>
  );
}
export function OwedSummary() {
  const items = useOwed().data?.items;
  if (!items) return null;
  const late = items.filter((r) => num(r.overdue_zar) > 0).length;
  return <>{late ? `${plural(late, "customer")} late` : "Nobody late"}</>;
}
export function OwedDetail() {
  const q = useOwed();
  return (
    <Gate q={q}>
      {({ buckets, items }) => (
        <Detail href={HREF.owed} link="Open invoices">
          <Table caption="By how late" head={["", { t: "Invoices", num: true }, { t: "Amount", num: true }]}
            rows={buckets.map((o) => [OWED[o.key].label, count(o.count), rand(num(o.zar))])}
            foot={["Total", count(sum(buckets.map((o) => o.count))), rand(sum(buckets.map((o) => num(o.zar))))]} />
          <Table caption="Customers" head={["Customer", { t: "Overdue", num: true }, { t: "Oldest", num: true }, { t: "Owed", num: true }]}
            rows={items.map((r) => [
              <PageLink key={r.id} href={customerInvoicesHref(r.customer_name)}>{r.customer_name}</PageLink>,
              num(r.overdue_zar) ? rand(num(r.overdue_zar)) : "–", r.oldest_days ? `${r.oldest_days} days` : "–", rand(num(r.owed_zar)),
            ])} />
        </Detail>
      )}
    </Gate>
  );
}

// ---------- Bills to pay ----------
type Bills = Schema["HomeBillsResponse"];
function billCols(b: Bills) {
  return [
    ...(num(b.overdue_zar) ? [{ label: "Overdue", up: num(b.overdue_zar), color: INK.late, count: b.overdue_count, keep: true }] : []),
    ...b.weeks.map((w, i) => ({ label: i === 0 ? "This week" : dayMonth(w.week_start), up: num(w.zar), color: i === 0 ? INK.soon : INK.now, mark: i === 0, count: w.count })),
  ];
}
export function BillsBody({ size }: { size: Size }) {
  const q = useBillsToPay();
  return (
    <Gate q={q} shape={size === "s" ? "small" : "columns"}>
      {(b) => {
        const due = sum(b.weeks.map((w) => num(w.zar)));
        const overdue = num(b.overdue_zar);
        const cols = billCols(b);
        if (size === "s") return <Small label={cols.map((c) => `${c.label} ${rand(c.up)}`).join(", ")} figure={<Figure value={randShort(due)} note="due in 8 weeks" />} chart={<MiniColumns cols={cols.map((c) => ({ v: c.up, color: c.color }))} />} />;
        if (!due && !overdue && !num(b.later_zar)) return <Good>No approved bills waiting to be paid.</Good>;
        const biggest = cols.reduce((m, c, i) => (c.up > cols[m].up ? i : m), 0);
        return (
          <Panel
            figure={<Figure value={rand(due)} short={randShort(due)} note={overdue ? `due in 8 weeks, ${randShort(overdue)} overdue` : "due in the next 8 weeks"} />}
            stats={<>
              <Stat label="Overdue" value={randShort(overdue)} />
              <Stat label="This week" value={randShort(num(b.weeks[0]?.zar))} />
              <Stat label="After 8 weeks" value={randShort(num(b.later_zar))} />
            </>}
            legend={<Legend items={[...(overdue ? [{ color: INK.late, label: "Overdue" }] : []), { color: INK.soon, label: "Due this week" }, { color: INK.now, label: "Due later" }]} />}
          >
            <Columns label="Bills to pay by the week they are due, overdue first" axis={randShort} cols={cols}
              labelled={[...new Set([biggest, ...(overdue ? [0] : [])])]}
              tip={(i) => (
                <>
                  <TipHead>{cols[i].label === "Overdue" || cols[i].label === "This week" ? cols[i].label : `Week of ${cols[i].label}`}</TipHead>
                  <TipRow color={cols[i].color} value={rand(cols[i].up)} label={plural(cols[i].count, "bill")} />
                </>
              )} />
          </Panel>
        );
      }}
    </Gate>
  );
}
export function BillsSummary() {
  const b = useBillsToPay().data;
  return b ? <>{plural(b.items.length, "bill")}</> : null;
}
export function BillsDetail() {
  const q = useBillsToPay();
  return (
    <Gate q={q}>
      {(b) => (
        <Detail href={HREF.bills} link="Open bills">
          <Table caption="By week due" head={["", { t: "Bills", num: true }, { t: "Amount", num: true }]}
            rows={[
              ["Overdue", count(b.overdue_count), rand(num(b.overdue_zar))],
              ...b.weeks.map((w, i) => [i === 0 ? "This week" : `Week of ${dayMonth(w.week_start)}`, count(w.count), rand(num(w.zar))]),
              ["Later", "", rand(num(b.later_zar))],
            ]} />
          <Table caption="Approved bills not paid, by due date" head={["Bill", "Supplier", { t: "Due", num: true }, { t: "Balance", num: true }]}
            rows={b.items.map((r) => [
              <PageLink key={r.id} href={`/bills/${r.id}`}>{r.bill_number}</PageLink>, r.supplier_name,
              r.overdue_days ? `${plural(r.overdue_days, "day")} late` : dayMonth(r.due_date), rand(num(r.balance_zar)),
            ])} />
        </Detail>
      )}
    </Gate>
  );
}

// ---------- Cash in and out ----------
const NET = "#161616";
type CashWeek = Schema["HomeCashWeek"];
const net = (w: CashWeek) => num(w.in_zar) - num(w.out_zar);
export function CashBody({ size }: { size: Size }) {
  const q = useCash();
  return (
    <Gate q={q} shape={size === "s" ? "small" : "columns"}>
      {({ weeks }) => {
        const inn = sum(weeks.map((w) => num(w.in_zar)));
        const out = sum(weeks.map((w) => num(w.out_zar)));
        const total = inn - out;
        const short = total > 0 ? `+${randShort(total)}` : randShort(total);
        const last = weeks.length - 1;
        if (size === "s") return <Small label={`Net by week, ${weeks.map((w) => rand(net(w))).join(", ")}`} figure={<Figure value={short} note="net, 12 weeks" />}
          chart={<MiniColumns cols={weeks.map((w) => ({ v: net(w), color: net(w) >= 0 ? INK.now : INK.before }))} />} />;
        if (!inn && !out) return <Muted>No payments in or out in the last 12 weeks.</Muted>;
        return (
          <Panel
            figure={<Figure value={signed(total)} short={short} note="net over 12 weeks" />}
            stats={<>
              <Stat label="In" value={randShort(inn)} />
              <Stat label="Out" value={randShort(out)} />
            </>}
            legend={<Legend items={[{ color: INK.now, label: "In" }, { color: INK.before, label: "Out" }, { color: NET, label: "Net", kind: "dot" }]} />}
          >
            <Columns label="Money in and out by week, the last 12 weeks" axis={randShort} dotColor={NET}
              cols={weeks.map((w, i) => ({ label: i === last ? "This week" : dayMonth(w.week_start), up: num(w.in_zar), down: num(w.out_zar), color: INK.now, downColor: INK.before, dot: net(w), mark: i === last }))}
              tip={(i) => {
                const w = weeks[i];
                return (
                  <>
                    <TipHead>{i === last ? "This week so far" : `Week of ${dayMonth(w.week_start)}`}</TipHead>
                    <TipRow color={INK.now} value={rand(num(w.in_zar))} label="in" />
                    <TipRow color={INK.before} value={rand(num(w.out_zar))} label="out" />
                    <TipRow color={NET} kind="dot" value={signed(net(w))} label="net" />
                  </>
                );
              }} />
          </Panel>
        );
      }}
    </Gate>
  );
}
export function CashSummary() {
  const weeks = useCash().data?.weeks;
  return weeks ? <>More in, {weeks.filter((w) => net(w) > 0).length} of {weeks.length} weeks</> : null;
}
export function CashDetail() {
  const q = useCash();
  return (
    <Gate q={q}>
      {({ weeks }) => (
        <Detail href={HREF.payments} link="Open payments">
          <p>Payments received and made, not voided, by the week they were paid. This week is part-way.</p>
          <Table label="Cash in and out by week" head={["Week of", { t: "In", num: true }, { t: "Out", num: true }, { t: "Net", num: true }]}
            rows={[...weeks].reverse().map((w) => [dayMonth(w.week_start), rand(num(w.in_zar)), rand(num(w.out_zar)), signed(net(w))])}
            foot={[`${weeks.length} weeks`, rand(sum(weeks.map((w) => num(w.in_zar)))), rand(sum(weeks.map((w) => num(w.out_zar)))), signed(sum(weeks.map(net)))]} />
        </Detail>
      )}
    </Gate>
  );
}
