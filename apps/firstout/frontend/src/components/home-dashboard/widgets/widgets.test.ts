import { QueryClientProvider, type QueryKey } from "@tanstack/react-query";
import { createElement, type ComponentType } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";

import { addIsoDays } from "@/lib/dates";
import { ApiError } from "@/lib/api";
import type { components } from "@/lib/generated/api-schema";
import { createQueryClient } from "@/lib/query-client";
import { DEFAULT_RUNNING_LOW, type Size, type WidgetKey } from "../contract";
import { HomePeriodProvider } from "../queries";
import { WIDGETS } from "./registry";

type Schema = components["schemas"];
const staff = vi.hoisted(() => ({ permissions: [] as string[] }));
vi.mock("@/lib/auth", () => ({ useAuth: () => ({ user: staff }) }));

const OWNER = ["books.mutate", "catalogue.mutate", "po.raise", "stock.cost.view", "sales.orders", "sales.customers", "till.sell"];
const TILL = ["till.sell", "sales.orders", "sales.laybys", "sales.customers"];

const toOrder = (shop: boolean): Schema["HomeNeedsOrderingResponse"] => ({
  shoppers_as_of: shop ? "2026-12-17T08:00:00Z" : null,
  items: [{
    sku_id: "sku-1", our_ref: "SOF-1", name: "Linen sofa", photo_version: null, supplier_name: "Oak Works",
    on_hand: 0, on_order: 1, sold_qty: 3, covered_qty: 1, to_order_qty: 2, deposits_zar: "4500.00", shoppers_waiting: 2, oldest_wait_days: 12,
    documents: [{ id: "so-1", kind: "sales_order", number: "SO-7", customer_name: "A. Buyer", qty: 3, amount_paid: "4500.00", total_inc_vat: "9000.00", days_waiting: 12 }],
  }],
});
const runningLow: Schema["HomeRunningLowResponse"] = {
  items: [{ sku_id: "sku-2", our_ref: "CH-1", name: "Oak chair", photo_version: null, supplier_name: "Pine Co", on_hand: 1, on_order: 0, sold_qty: 4, days_left: 15, lead_time_days: 30, lead_time_is_default: true }],
};
const weeks = (n: number, start = "2026-12-14") => Array.from({ length: n }, (_, i) => addIsoDays(start, 7 * i));
const arriving: Schema["HomeArrivingResponse"] = {
  late_units: 2, weeks: weeks(8).map((week_start, i) => ({ week_start, units: i === 1 ? 5 : 0 })), later_units: 3, unknown_units: 1,
  items: [{ id: "po-1", po_number: "PO-9", supplier_name: "Oak Works", status: "open", units: 5, expected_on: "2026-12-21", late_days: 0 }],
};
const period = (start: string, sales: string) => ({
  totals: { net_sales_zar: sales, orders: Number(sales) ? 2 : 0, average_order_zar: "51.25", gross_margin_percent: "34.62" },
  daily: Array.from({ length: 30 }, (_, i) => ({ date: addIsoDays(start, i), net_sales_zar: i === 29 ? sales : "0.00", orders: i === 29 && Number(sales) ? 2 : 0, average_order_zar: null, gross_margin_percent: null })),
});
const performance = (sales: boolean): Schema["HomePerformanceResponse"] => ({
  current: period("2026-11-17", sales ? "1200.00" : "0.00"), previous: period("2026-10-18", sales ? "1000.00" : "0.00"), can_view_margin: true,
  locations: sales ? [{ location_id: "loc-1", name: "Central", net_sales_zar: "1200.00", previous_net_sales_zar: "1000.00", orders: 2 }] : [],
  categories: sales ? [{ name: "Sofas", sales_zar: "1200.00", locations: [] }] : [],
  low_stock_count: 0, low_stock: [],
});
const bestSellers: Schema["HomeBestSellersResponse"] = {
  items: [{ sku_id: "sku-1", our_ref: "SOF-1", name: "Linen sofa", photo_version: null, qty: 1, net_zar: "1200.00", previous_net_zar: "0" }],
};
const orders: Schema["HomeOrdersInProgressResponse"] = {
  stages: [{ stage: "awaiting_stock", count: 2, value_zar: "9000.00", oldest_days: 40 }, { stage: "ready", count: 1, value_zar: "100.00", oldest_days: 3 }],
  items: [{ id: "so-1", number: "SO-7", customer_name: "A. Buyer", stage: "awaiting_stock", value_zar: "9000.00", days: 40 }],
};
const stockAge = (cost: boolean): Schema["HomeStockAgeResponse"] => ({
  items: [{ category: "Sofas", units: [1, 0, 0, 2], cost_zar: cost ? ["1000.00", "0", "0", "5000.00"] : null }],
});
const owed: Schema["HomeOwedResponse"] = {
  buckets: [{ key: "not_due", zar: "500.00", count: 1 }, { key: "1_30", zar: "0", count: 0 }, { key: "31_60", zar: "2000.00", count: 1 }, { key: "61_plus", zar: "0", count: 0 }],
  items: [{ id: "c-1", customer_name: "B. Late", owed_zar: "2500.00", overdue_zar: "2000.00", oldest_days: 40 }],
};
const bills: Schema["HomeBillsResponse"] = {
  overdue_zar: "300.00", overdue_count: 1, weeks: weeks(8).map((week_start, i) => ({ week_start, zar: i ? "0" : "700.00", count: i ? 0 : 1 })), later_zar: "0",
  items: [{ id: "b-1", bill_number: "BILL-3", supplier_name: "Oak Works", due_date: "2026-12-01", balance_zar: "300.00", overdue_days: 16 }],
};
const cash: Schema["HomeCashResponse"] = { weeks: weeks(12, "2026-09-28").map((week_start, i) => ({ week_start, in_zar: i === 11 ? "1000.00" : "0", out_zar: i === 11 ? "400.00" : "0" })) };

const EMPTY: Record<WidgetKey, unknown> = {
  "to-order": { items: [], shoppers_as_of: null }, "running-low": { items: [] }, arriving: { ...arriving, late_units: 0, weeks: weeks(8).map((week_start) => ({ week_start, units: 0 })), later_units: 0, unknown_units: 0, items: [] },
  sales: performance(false), categories: performance(false), locations: performance(false), "best-sellers": { items: [] },
  orders: { stages: orders.stages.map((s) => ({ ...s, count: 0, value_zar: "0", oldest_days: null })), items: [] }, "stock-age": { items: [] },
  owed: { buckets: owed.buckets.map((b) => ({ ...b, zar: "0", count: 0 })), items: [] }, bills: { ...bills, overdue_zar: "0", overdue_count: 0, weeks: weeks(8).map((week_start) => ({ week_start, zar: "0", count: 0 })), items: [] },
  cash: { weeks: cash.weeks.map((w) => ({ ...w, in_zar: "0", out_zar: "0" })) },
};
const DATA: Record<WidgetKey, unknown> = {
  "to-order": toOrder(true), "running-low": runningLow, arriving, sales: performance(true), categories: performance(true), locations: performance(true),
  "best-sellers": bestSellers, orders, "stock-age": stockAge(true), owed, bills, cash,
};
/** The query each widget reads, as queries.tsx keys it, for a 30-day period at every location. */
const KEY: Record<WidgetKey, (cost: boolean) => QueryKey> = {
  "to-order": () => ["home-needs-ordering"], "running-low": () => ["home-running-low", 2, 60, false], arriving: () => ["home-arriving"],
  sales: (cost) => ["home-performance", 30, "", cost], categories: (cost) => ["home-performance", 30, "", cost], locations: (cost) => ["home-performance", 30, "", cost],
  "best-sellers": () => ["home-best-sellers", 30, ""], orders: () => ["home-orders-in-progress"], "stock-age": () => ["home-stock-age"],
  owed: () => ["home-owed"], bills: () => ["home-bills-to-pay"], cash: () => ["home-cash"],
};

type State = { data: unknown } | { error: Error; data?: unknown } | "loading";
function render(key: WidgetKey, state: State, { size = "m", part = "Body", permissions = OWNER }: { size?: Size; part?: "Body" | "Summary" | "Detail"; permissions?: string[] } = {}) {
  staff.permissions = permissions;
  const client = createQueryClient();
  // A finished browser request: the server render must not start another one.
  client.setDefaultOptions({ queries: { staleTime: Infinity, retryOnMount: false } });
  client.setQueryData(["home-layout"], { widgets: null, running_low: DEFAULT_RUNNING_LOW });
  const queryKey = KEY[key](permissions.includes("stock.cost.view"));
  if (state !== "loading") {
    if ("error" in state) client.getQueryCache().build(client, { queryKey }).setState({ status: "error", error: state.error, data: state.data, dataUpdatedAt: state.data ? 1 : 0, fetchStatus: "idle" });
    else client.setQueryData(queryKey, state.data);
  }
  const def = WIDGETS.find((w) => w.key === key)!;
  const Part = def[part] as ComponentType<{ size: Size }>;
  try {
    return renderToStaticMarkup(createElement(QueryClientProvider, { client }, createElement(HomePeriodProvider, null, createElement(Part, { size }))));
  } finally { client.clear(); }
}
const text = (html: string) => html.replace(/<[^>]+>/g, " ").replace(/\u00a0/g, " ").replace(/\s+/g, " ");

describe("every widget", () => {
  for (const def of WIDGETS) {
    it(`${def.title}: skeleton, figures, empty, failed and denied`, () => {
      expect(render(def.key, "loading")).toContain('aria-busy="true"');
      expect(render(def.key, "loading", { part: "Summary" })).toBe("");
      expect(text(render(def.key, "loading", { part: "Detail" }))).toContain("Loading");
      for (const size of def.sizes) expect(render(def.key, { data: DATA[def.key] }, { size })).not.toContain("aria-busy");
      expect(render(def.key, { data: EMPTY[def.key] })).toMatch(/class="[^"]*state/);

      const failed = text(render(def.key, { error: new Error("offline") }));
      expect(failed).toContain("Couldn’t load this.");
      expect(failed).toContain("Try again");
      const denied = text(render(def.key, { error: new ApiError(403, "Forbidden") }));
      expect(denied).toContain("You don’t have access to these figures.");
      expect(denied).not.toContain("Try again");
      // A refresh that fails keeps the figures it had.
      const stale = render(def.key, { error: new Error("offline"), data: DATA[def.key] });
      expect(stale).not.toContain("Try again");
      expect(stale).not.toContain('aria-busy="true"');
      expect(text(render(def.key, { data: DATA[def.key] }, { part: "Detail" }))).not.toContain("Loading");
    });
  }
});

describe("widget content", () => {
  it("Sold, needs ordering shows the API's figures and shoppers only with a shop", () => {
    const withShop = text(render("to-order", { data: toOrder(true) }));
    expect(withShop).toContain("2 units to order");
    expect(withShop).toContain("Deposits paid R 4.5k");
    expect(withShop).toContain("Shoppers waiting");
    expect(withShop).toContain("Sold and waiting");
    expect(withShop).toContain("R 4 500");
    const noShop = text(render("to-order", { data: toOrder(false) }) + render("to-order", { data: toOrder(false) }, { part: "Detail" }) + render("to-order", { data: toOrder(false) }, { size: "s" }));
    expect(noShop).not.toMatch(/shopper/i);
    const detail = text(render("to-order", { data: toOrder(true) }, { part: "Detail" }));
    expect(detail).toContain("Oak Works · order 2");
    expect(detail).toContain("R 4 500 of R 9k");
    expect(detail).toContain("2 shoppers waiting");
    expect(render("to-order", { data: toOrder(true) }, { part: "Summary" })).toBe("1 product, 1 supplier");
  });

  it("Running low shows the rule, days left and lead time from the API", () => {
    const body = text(render("running-low", { data: runningLow }));
    expect(body).toContain("2 or fewer on hand, sold in 60 days");
    expect(body).toContain("15 days");
    const detail = render("running-low", { data: runningLow }, { part: "Detail" });
    expect(detail).toContain('id="home-low-threshold"');
    expect(detail).not.toContain("Saved in this browser");
    expect(detail).not.toContain("Back to the default");
    expect(text(detail)).toContain("30 days");
  });

  it("Stock arriving counts late and later units and links purchase orders only for buyers", () => {
    expect(text(render("arriving", { data: arriving }))).toContain("5 units due in the next 8 weeks, 1 with no date");
    const buyer = render("arriving", { data: arriving }, { part: "Detail" });
    expect(text(buyer)).toContain("After 8 weeks 3");
    expect(buyer).toContain('href="/purchase-orders/po-1"');
    expect(buyer).toContain("Open purchase orders");
    const till = render("arriving", { data: arriving }, { part: "Detail", permissions: TILL });
    expect(till).not.toContain("/purchase-orders");
    expect(text(till)).toContain("PO-9");
  });

  it("Sales by location and best sellers use the period's figures", () => {
    expect(text(render("locations", { data: performance(true) }))).toContain("Central");
    expect(text(render("best-sellers", { data: bestSellers }))).toContain("Linen sofa");
    expect(render("sales", { data: performance(true) }, { part: "Detail" })).toContain('href="/reports?section=sales"');
  });

  it("Stock by age shows units when costs are hidden", () => {
    expect(text(render("stock-age", { data: stockAge(true) }))).toContain("R 5 000");
    const units = text(render("stock-age", { data: stockAge(false) }, { permissions: TILL }));
    expect(units).toContain("2 units");
    expect(units).not.toContain("R ");
  });

  it("money widgets link to filtered lists and per-customer invoices", () => {
    const owedDetail = render("owed", { data: owed }, { part: "Detail" });
    expect(owedDetail).toContain("/invoices?lifecycle=all&amp;filters=");
    expect(text(render("owed", { data: owed }))).toContain("overdue of R 2.5k owed");
    expect(text(render("bills", { data: bills }, { part: "Detail" }))).toContain("16 days late");
    expect(text(render("cash", { data: cash }))).toContain("+R 600");
    expect(render("orders", { data: orders }, { part: "Detail", permissions: ["catalogue.mutate"] })).not.toContain("/orders");
  });
});
