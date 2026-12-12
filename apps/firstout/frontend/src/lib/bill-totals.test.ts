import { describe, expect, it } from "vitest";

import { billLineAmount, billLineVat, billTotals } from "@/lib/bill-totals";

describe("bill form totals", () => {
  it("rounds each line to cents and adds the rounded lines", () => {
    expect(billLineAmount({ qty: 3, unit_amount: "0.335" })).toBe(1.01);
    expect(billTotals([{ qty: 3, unit_amount: "0.335" }, { qty: 3, unit_amount: "0.335" }], null)).toEqual({
      net: 2.02,
      vat: 0,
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
    expect(billTotals(lines, "18.5")).toMatchObject({ total: 100.01, totalZar: 1850.19 });
    expect(billTotals(lines, "").totalZar).toBeNull();
    expect(billTotals(lines, "0").totalZar).toBeNull();
  });

  it("adds VAT per line, rounded per line, only where chosen", () => {
    const lines = [
      { qty: 1, unit_amount: "100.03", vat: "standard" as const },
      { qty: 1, unit_amount: "0.33", vat: "standard" as const },
      { qty: 1, unit_amount: "0.33", vat: "standard" as const },
      { qty: 1, unit_amount: "50.00", vat: "none" as const },
    ];
    expect(billLineVat(lines[0], "0.15")).toBe(15);
    expect(billLineVat(lines[3], "0.15")).toBe(0);
    // Same figures as the server's mixed-bill test: net 150.69, VAT 15.10, total 165.79.
    expect(billTotals(lines, null, "0.15")).toEqual({ net: 150.69, vat: 15.1, total: 165.79, totalZar: 165.79 });
  });
});
