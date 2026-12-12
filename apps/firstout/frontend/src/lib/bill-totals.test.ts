import { describe, expect, it } from "vitest";

import { billLineAmount, billTotals } from "@/lib/bill-totals";

describe("bill form totals", () => {
  it("rounds each line to cents and adds the rounded lines", () => {
    expect(billLineAmount({ qty: 3, unit_amount: "0.335" })).toBe(1.01);
    expect(billTotals([{ qty: 3, unit_amount: "0.335" }, { qty: 3, unit_amount: "0.335" }], null)).toEqual({
      total: 2.02,
      totalZar: 2.02,
    });
  });

  it("leaves incomplete lines out", () => {
    expect(billLineAmount({ qty: "", unit_amount: "10" })).toBeNull();
    expect(billLineAmount({ qty: 2, unit_amount: "" })).toBeNull();
    expect(billLineAmount({ qty: 2, unit_amount: "abc" })).toBeNull();
    expect(billTotals([{ qty: 2, unit_amount: "1500" }, { qty: 1, unit_amount: "" }], null).total).toBe(3000);
  });

  it("converts a foreign total at the entered rate, and has no ZAR total without one", () => {
    const lines = [{ qty: 2, unit_amount: "50.00" }, { qty: 1, unit_amount: "0.01" }];
    expect(billTotals(lines, "18.5")).toEqual({ total: 100.01, totalZar: 1850.19 });
    expect(billTotals(lines, "").totalZar).toBeNull();
    expect(billTotals(lines, "0").totalZar).toBeNull();
  });
});
