import { describe, expect, it } from "vitest";

import type { AuthUser } from "@/lib/api";
import { PERMISSION_CATALOG } from "@/lib/permissions";
import { bySupplier, leftText, lowState, ruleText, shortRule } from "./buying";
import { axisLabels, colPath, dayMonth, foldRows, nice, plural, qty, rand, randShort, rowsThatFit } from "./format";
import { canOpen, HREF } from "./links";
import { ageTotals, lateInk } from "./money";
import { WIDGETS } from "./registry";
import { categoryRows, stageColor } from "./sales";
import { INK } from "../contract";

const NB = "\u00a0";
const user = (permissions: string[]) => ({ permissions }) as unknown as AuthUser;
// The role presets in backend/src/domain/permissions.rs.
const ROLES = {
  owner: [...PERMISSION_CATALOG],
  buyer: ["catalogue.mutate", "po.raise", "stock.cost.view"],
  warehouse: ["stock.receive", "stock.transfer", "stock.adjust", "sales.returns", "sales.quotes", "sales.deliveries", "till.discount"],
  till: ["till.sell", "till.discount", "sales.returns", "sales.laybys", "sales.quotes", "sales.orders", "sales.deliveries", "sales.customers"],
  books: ["books.mutate", "books.journals", "sales.customers", "stock.cost.view", "sales.refunds"],
};

describe("widget access", () => {
  const keysFor = (permissions: string[]) => WIDGETS.filter((w) => w.allowed(user(permissions))).map((w) => w.key);
  const everyone = ["to-order", "running-low", "arriving", "orders", "stock-age"];

  it("matches the API: sales figures for books, catalogue or buying; money for books; the rest for every signed-in person", () => {
    expect(keysFor(ROLES.owner)).toHaveLength(12);
    expect(keysFor(ROLES.buyer)).toEqual(["to-order", "running-low", "arriving", "sales", "categories", "locations", "best-sellers", "orders", "stock-age"]);
    expect(keysFor(ROLES.books)).toEqual(WIDGETS.map((w) => w.key));
    expect(keysFor(ROLES.till)).toEqual(everyone);
    expect(keysFor(ROLES.warehouse)).toEqual(everyone);
    expect(keysFor(["po.raise"])).toContain("sales");
    expect(WIDGETS.some((w) => w.allowed(null))).toBe(false);
  });

  it("links only to pages the person has in their menu", () => {
    expect(canOpen(user(ROLES.till), "/orders/abc")).toBe(true);
    expect(canOpen(user(ROLES.till), HREF.arriving)).toBe(false);
    expect(canOpen(user(ROLES.till), HREF.reorder)).toBe(false);
    expect(canOpen(user(ROLES.buyer), HREF.arriving)).toBe(true);
    expect(canOpen(user(ROLES.books), HREF.owed)).toBe(true);
    expect(canOpen(user(ROLES.books), HREF.stock)).toBe(true);
    expect(canOpen(user(ROLES.warehouse), HREF.sales)).toBe(false);
    expect(canOpen(user(ROLES.books), "/customers/abc")).toBe(true);
    expect(canOpen(user(["books.mutate"]), "/customers/abc")).toBe(false);
  });

  it("filters list pages through the table's own URL keys", () => {
    const params = new URL(HREF.orders, "http://x").searchParams;
    expect(JSON.parse(params.get("orders.filters")!)).toContainEqual({ field: "status", operator: "ne", value: "invoiced" });
    expect(new URL(HREF.owed, "http://x").searchParams.get("filters")).toBe('[{"field":"balance","operator":"gt","value":0}]');
  });
});

describe("numbers and words", () => {
  it("rounds money to the rand and shortens it for axes", () => {
    expect(rand(1234.5)).toBe(`R${NB}1${NB}235`);
    expect(rand(-50)).toBe(`−R${NB}50`);
    expect(randShort(999)).toBe(`R${NB}999`);
    expect(randShort(200_000)).toBe(`R${NB}200k`);
    expect(randShort(2_880_000)).toBe(`R${NB}2.88m`);
    expect(randShort(999_600)).toBe(`R${NB}1m`);
  });

  it("keeps fractional quantities exact and pluralises", () => {
    expect(qty(2.5)).toBe("2.5");
    expect(qty(1200)).toBe(`1${NB}200`);
    expect(dayMonth("2026-12-04")).toBe("4 Dec");
    expect(plural(1, "unit")).toBe("1 unit");
    expect(plural(0.5, "unit")).toBe("0.5 units");
    expect(plural(3, "customer order")).toBe("3 customer orders");
  });
});

describe("scales and layout", () => {
  it("picks clean ticks through zero, fewer when asked, whole numbers for counts", () => {
    expect(nice([0, 87]).ticks).toEqual([0, 25, 50, 75, 100]);
    expect(nice([0, 87], 2).ticks).toEqual([0, 50, 100]);
    expect(nice([-30, 70]).ticks).toEqual([-50, -25, 0, 25, 50, 75]);
    expect(nice([0, 0], 4, true).ticks).toEqual([0, 1, 2, 3, 4]);
    expect(nice([0, 3], 4, true).ticks.every(Number.isInteger)).toBe(true);
    const sc = nice([0, 100]);
    expect([sc.at(0), sc.at(100)]).toEqual([0, 1]);
  });

  it("draws bars with a rounded data end only, and nothing for zero", () => {
    expect(colPath(0, 10, 100, 100)).toBe("");
    expect(colPath(0, 10, 100, 40)).toBe("M0 100V44Q0 40 4 40H6Q10 40 10 44V100Z");
  });

  it("fits whole rows and folds the rest into one", () => {
    expect(rowsThatFit(0, 30)).toBe(6);
    expect(rowsThatFit(100, 30, 20)).toBe(2);
    expect(rowsThatFit(10, 30)).toBe(1);
    const fold = (rest: number[]) => -rest.length;
    expect(foldRows([1, 2, 3], 3, fold)).toEqual([1, 2, 3]);
    expect(foldRows([1, 2, 3, 4, 5], 3, fold)).toEqual([1, 2, -3]);
  });

  it("thins axis labels from the marked column and keeps Late when it clears its neighbours", () => {
    const weeks = ["This week", "4 Dec", "11 Dec", "18 Dec", "25 Dec"].map((label, i) => ({ label, mark: i === 0 }));
    expect(axisLabels(weeks, 80).shown).toEqual([true, true, true, true, true]);
    expect(axisLabels(weeks, 40).shown).toEqual([true, false, true, false, true]);
    const late = [{ label: "Late", keep: true }, ...weeks];
    expect(axisLabels(late, 40).shown[0]).toBe(false);
    expect(axisLabels(late, 60).shown).toEqual([true, true, false, true, false, true]);
    expect(axisLabels([{ label: "Awaiting stock", short: "Awaiting" }], 60).text).toEqual(["Awaiting"]);
  });
});

describe("widget logic", () => {
  it("groups what to order by supplier, most units first", () => {
    const item = (supplier: string | null, to_order_qty: number) => ({ supplier_name: supplier, to_order_qty }) as Parameters<typeof bySupplier>[0][number];
    const groups = bySupplier([item("Oak", 1), item(null, 3), item("Oak", 1), item("Pine", 2)]);
    expect(groups.map((g) => [g.supplier, g.units, g.items.length])).toEqual([["No supplier", 3, 1], ["Oak", 2, 2], ["Pine", 2, 1]]);
  });

  it("reads running low from the API's days left and lead time", () => {
    const low = (on_hand: number, days_left: number, lead_time_days = 30) => ({ on_hand, days_left, lead_time_days }) as Parameters<typeof lowState>[0];
    expect(lowState(low(0, 0))).toBe("none");
    expect(lowState(low(1, 10))).toBe("soon");
    expect(lowState(low(2, 45))).toBe("ok");
    expect([leftText(low(0, 0)), leftText(low(1, 0)), leftText(low(1, 1)), leftText(low(2, 12))]).toEqual(["None left", "Under a day", "1 day", "12 days"]);
    const rule = { max_on_hand: 3, days: 90 as const, include_do_not_reorder: true };
    expect(ruleText(rule)).toBe("3 or fewer on hand, sold in the last 90 days, Do not reorder included");
    expect(shortRule({ ...rule, include_do_not_reorder: false })).toBe("3 or fewer on hand, sold in 90 days");
  });

  it("puts Other categories last and colours late orders and payers", () => {
    expect(categoryRows([{ name: "Other", sales_zar: "900" }, { name: "Beds", sales_zar: "10" }, { name: "Sofas", sales_zar: "50.5" }]).map((c) => c.name)).toEqual(["Sofas", "Beds", "Other"]);
    expect(stageColor({ stage: "awaiting_stock", count: 1, value_zar: "1", oldest_days: 31 })).toBe(INK.soon);
    expect(stageColor({ stage: "ready", count: 1, value_zar: "1", oldest_days: 90 })).toBe(INK.now);
    expect([lateInk(5), lateInk(45), lateInk(61)]).toEqual(INK.lateness);
  });

  it("totals stock age in cost when the API sends cost, units otherwise", () => {
    expect(ageTotals([{ category: "A", units: [1, 2, 3, 4], cost_zar: ["10.50", "0", "0", "1"] }, { category: "B", units: [1, 0, 0, 0], cost_zar: ["1", "0", "0", "0"] }])).toEqual([11.5, 0, 0, 1]);
    expect(ageTotals([{ category: "A", units: [1, 2, 3, 4], cost_zar: null }])).toEqual([1, 2, 3, 4]);
  });
});
