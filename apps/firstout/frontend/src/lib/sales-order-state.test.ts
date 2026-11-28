import { describe, expect, it } from "vitest";

import { depositProblem, invoiceLinkLabel, remainingOnOrder, salesOrderActions, zarToMinorUnits } from "./sales-order-state";

const staff = { permissions: ["sales.orders"] };
const order = { status: "open" as const, is_archive: false, balance: "1000.00", invoice_id: null };

describe("sales order actions", () => {
  it("follows the order status", () => {
    expect(salesOrderActions({ ...order, status: "draft" }, staff)).toEqual({
      confirm: true, addDeposit: false, invoice: false, cancel: true,
    });
    expect(salesOrderActions(order, staff)).toEqual({ confirm: false, addDeposit: true, invoice: true, cancel: true });
    expect(salesOrderActions({ ...order, status: "awaiting_stock" }, staff)).toEqual({
      confirm: false, addDeposit: true, invoice: true, cancel: true,
    });
    for (const status of ["invoiced", "cancelled"] as const) {
      expect(salesOrderActions({ ...order, status }, staff)).toEqual({
        confirm: false, addDeposit: false, invoice: false, cancel: false,
      });
    }
  });

  it("stops deposits once paid in full", () => {
    expect(salesOrderActions({ ...order, balance: "0.00" }, staff).addDeposit).toBe(false);
  });

  it("offers nothing without sales.orders or on imported history", () => {
    const none = { confirm: false, addDeposit: false, invoice: false, cancel: false };
    expect(salesOrderActions(order, { permissions: ["sales.quotes"] })).toEqual(none);
    expect(salesOrderActions({ ...order, is_archive: true }, staff)).toEqual(none);
  });
});

describe("deposit amount", () => {
  it("parses rand to cents", () => {
    expect(zarToMinorUnits("1500")).toBe(150000);
    expect(zarToMinorUnits(" 12.5 ")).toBe(1250);
    expect(zarToMinorUnits("12.345")).toBeNull();
    expect(zarToMinorUnits("-1")).toBeNull();
  });

  it("refuses empty, zero and more than the balance", () => {
    expect(depositProblem("", "100.00")).not.toBeNull();
    expect(depositProblem("0", "100.00")).not.toBeNull();
    expect(depositProblem("100.01", "100.00")).toMatch(/more than/);
    expect(depositProblem("100", "100.00")).toBeNull();
    expect(depositProblem("0.01", "100.00")).toBeNull();
  });
});

describe("remaining on the order", () => {
  it("hands the remainder to the invoice once invoiced", () => {
    expect(remainingOnOrder({ status: "open", balance: "2200.00" })).toBe("2200.00");
    expect(remainingOnOrder({ status: "awaiting_stock", balance: "50.00" })).toBe("50.00");
    expect(remainingOnOrder({ status: "invoiced", balance: "2200.00" })).toBeNull();
    expect(remainingOnOrder({ status: "cancelled", balance: "2200.00" })).toBeNull();
  });

  it("offers no deposit on an invoiced order that the API still reports a balance for", () => {
    expect(salesOrderActions({ ...order, status: "invoiced", balance: "2200.00", invoice_id: "inv" }, staff).addDeposit)
      .toBe(false);
  });
});

describe("invoice link", () => {
  it("names the invoice when the API gives its number", () => {
    expect(invoiceLinkLabel({ invoice_number: "INV-0042" })).toBe("Open INV-0042");
    expect(invoiceLinkLabel({ invoice_number: null })).toBe("Open invoice");
  });
});
