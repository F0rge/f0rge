import { afterEach, describe, expect, it, vi } from "vitest";

import { ApiError, getHomePerformance, type HomePerformance } from "@/lib/api";
import { addIsoDays } from "@/lib/dates";
import { createQueryClient } from "@/lib/query-client";
import { change, dateRange, figure, performanceCsv, plot, scaleFor } from "./home-performance-data";

function period(start: string, sales: boolean) {
  const values = {
    net_sales_zar: sales ? "102.50" : "0.00", orders: sales ? 2 : 0,
    average_order_zar: sales ? "51.25" : null, gross_margin_percent: sales ? "34.62" : null,
  };
  return {
    totals: values,
    daily: Array.from({ length: 7 }, (_, i) => ({
      date: addIsoDays(start, i),
      ...(i === 6 ? values : { net_sales_zar: "0.00", orders: 0, average_order_zar: null, gross_margin_percent: null }),
    })),
  };
}

const sample: HomePerformance = {
  current: period("2026-12-29", true), previous: period("2026-12-22", false),
  can_view_margin: true,
  locations: [{ location_id: "one", name: "Central", net_sales_zar: "102.50", previous_net_sales_zar: "0.00", orders: 2 }],
  categories: [{ name: "Chairs", sales_zar: "102.50", locations: [{ location_id: "one", sales_zar: "102.50" }] }],
  low_stock_count: 1,
  low_stock: [{ sku_id: "sku1", name: "Side chair", our_ref: "SC", location_name: "Central", on_hand: 1, photo_version: null }],
};

afterEach(() => vi.unstubAllGlobals());

describe("Home performance data", () => {
  it("uses the performance route with the chosen days and optional location", async () => {
    const fetch = vi.fn<(url: string) => Promise<Response>>(async () => Response.json(sample));
    vi.stubGlobal("fetch", fetch);
    await getHomePerformance(7, "");
    await getHomePerformance(30, "store/1");
    expect(fetch.mock.calls.map(([url]) => url)).toEqual([
      "/api/v1/home/performance?days=7", "/api/v1/home/performance?days=30&location_id=store%2F1",
    ]);
  });

  it("omits margin from the CSV unless both server and current identity grant access", () => {
    const denied = { ...sample, can_view_margin: false };
    for (const csv of [performanceCsv(denied, "", true), performanceCsv(sample, "", false)]) {
      expect(csv.headers).not.toContain("Gross margin (%)");
      expect(csv.rows.flat()).not.toContain("34.62");
    }
    expect(performanceCsv(sample, "one", true).headers[0]).toContain("excludes unassigned sales");
  });

  it("evicts all cached branches on a denied performance refresh", async () => {
    const client = createQueryClient();
    const key = ["home-performance", 7, "", true];
    const other = ["home-performance", 30, "one", true];
    client.setQueryData(key, sample);
    client.setQueryData(other, sample);
    try {
      await expect(client.fetchQuery({ queryKey: key, queryFn: async () => { throw new ApiError(403, "Denied"); } })).rejects.toThrow("Denied");
      expect(client.getQueryData(key)).toBeUndefined();
      expect(client.getQueryData(other)).toBeUndefined();
    } finally { client.clear(); }
  });

  it("exports each calendar day in order, preserving precision and neutralising formula cells", () => {
    const rows = performanceCsv({ ...sample, locations: [{ ...sample.locations[0], name: " =1+1" }] }, "one", true).rows;
    expect(rows).toHaveLength(14);
    expect(rows[0]).toEqual(["' =1+1", "2026-12-22", "0.00", "0", "", ""]);
    expect(rows.at(-1)).toEqual(["' =1+1", "2027-01-04", "102.50", "2", "51.25", "34.62"]);
    expect(dateRange(sample.current, true)).toMatch(/^29 Dec 2026 – 0?4 Jan 2027$/);
  });

  it("shows points for margin, no comparison from zero, and leaves gaps in the daily series", () => {
    expect(change("40", "25", true)).toBe(15);
    expect(change("40", "25")).toBe(60);
    expect(change(4, 0)).toBeNull();
    expect(change(null, 2, true)).toBeNull();
    expect(figure(null, "average_order_zar")).toBe("—");
    expect(plot([10, null, 30], (n) => n).path).toMatch(/^M0 10\s+M100 30$/);
    expect(scaleFor([-10, 0, 100], "net_sales_zar").y(0)).toBeLessThan(100);
    expect(scaleFor([0], "orders").ticks).toEqual([1, 0]);
  });
});
