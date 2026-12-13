import { describe, expect, it } from "vitest";
import { locations, products } from "./demo-data";
import { demoBranch, demoLowStock, demoPerformance } from "./demo-performance";

describe("Landing Home sample", () => {
  it("uses the same dates and figures when switching periods", () => {
    const week = demoPerformance(7, 0);
    const month = demoPerformance(30, 0);
    expect(week.current.totals).toEqual({
      net_sales_zar: "279800.00", orders: 180, average_order_zar: "1554.44", gross_margin_percent: "38.50",
    });
    expect(week.previous.totals.net_sales_zar).toBe("201200.00");
    expect(month.current.totals.net_sales_zar).toBe("892600.00");
    expect(month.previous.daily[0].date).toBe("2026-10-12");
    expect(month.current.daily.at(-1)?.date).toBe("2026-12-10");
    expect(month.current.daily.slice(-14)).toEqual([...week.previous.daily, ...week.current.daily]);
  });

  it.each([7, 30] as const)("reconciles daily sales and invoices for %i days", (days) => {
    const reports = ([0, 1, 2] as const).map((id) => demoPerformance(days, id));
    const [all, sandton, rosebank] = reports;
    for (const key of ["current", "previous"] as const) {
      for (const report of reports) {
        const { daily, totals } = report[key];
        expect(daily).toHaveLength(days);
        const net = daily.reduce((sum, day) => sum + Number(day.net_sales_zar), 0);
        const count = daily.reduce((sum, day) => sum + day.orders, 0);
        expect(totals.net_sales_zar).toBe(net.toFixed(2));
        expect(totals.orders).toBe(count);
        expect(totals.average_order_zar).toBe((net / count).toFixed(2));
      }
      all[key].daily.forEach((day, i) => {
        const a = sandton[key].daily[i];
        const b = rosebank[key].daily[i];
        expect(day.orders).toBe(a.orders + b.orders);
        expect(Number(day.net_sales_zar)).toBe(Number(a.net_sales_zar) + Number(b.net_sales_zar));
      });
    }
  });

  it.each([7, 30] as const)("keeps location comparisons and filters category totals for %i days", (days) => {
    const all = demoPerformance(days, 0);
    expect(all.locations).toHaveLength(2);
    all.locations.forEach((row, i) => {
      const report = demoPerformance(days, demoBranch(row.location_id));
      expect(report.locations).toEqual(all.locations);
      expect(row).toEqual({
        location_id: String(i + 1), name: locations[i + 1],
        orders: report.current.totals.orders,
        net_sales_zar: report.current.totals.net_sales_zar,
        previous_net_sales_zar: report.previous.totals.net_sales_zar,
      });
      const amount = report.categories.reduce((sum, category) => sum + Number(category.sales_zar), 0);
      expect(amount).toBe(Number(row.net_sales_zar));
      report.categories.forEach(({ name, sales_zar, locations }, c) => {
        expect(name).toBe(all.categories[c].name);
        expect(locations).toEqual([{ location_id: row.location_id, sales_zar }]);
        expect(locations[0]).toEqual(all.categories[c].locations[i]);
      });
    });
    for (const category of all.categories) {
      const amount = category.locations.reduce((sum, row) => sum + Number(row.sales_zar), 0);
      expect(amount).toBe(Number(category.sales_zar));
    }
  });

  it("previews the first three matching products from the full low-stock list", () => {
    const all = demoLowStock(0);
    expect(new Set(all.map(({ sku_id }) => sku_id)).size).toBe(18);
    expect(all[0]).toMatchObject({ name: "Linen cushion", on_hand: 2, location_name: "Sandton" });
    for (const item of all) {
      expect([1, 2]).toContain(item.on_hand);
      expect(products.some(([name]) => name === item.name)).toBe(false);
    }
    ([[0, 18], [1, 6], [2, 12]] as const).forEach(([branch, count]) => {
      const rows = demoLowStock(branch);
      expect(rows).toHaveLength(count);
      if (branch) expect(rows).toEqual(all.filter((item) => item.location_name === locations[branch]));
      expect(demoPerformance(7, branch)).toMatchObject({ low_stock_count: count, low_stock: rows.slice(0, 10) });
    });
  });
});
