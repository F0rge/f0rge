import { describe, expect, it } from "vitest";

import { depositProblem, invoiceLinkLabel, lineStock, remainingOnOrder, SALES_ORDER_STATUS, salesOrderActions, zarToMinorUnits } from "./sales-order-state";

const staff = { permissions: ["sales.orders"] };
const order = {
  status: "open" as const, is_archive: false, balance: "1000.00", invoice_id: null,
  location_id: "kramerville", lines: [{ qty: 2, held_qty: 0 }],
  storefront_handoff_status: null,
};

describe("sales order actions", () => {
  it("follows the order status", () => {
    expect(salesOrderActions({ ...order, status: "draft" }, staff)).toEqual({
      storefront: false, confirm: true, addDeposit: false, invoice: false, invoiceNeedsLocation: false, invoiceBlockedByHandoff: null, cancel: true,
    });
    expect(salesOrderActions(order, staff)).toEqual({
      storefront: false, confirm: false, addDeposit: true, invoice: true, invoiceNeedsLocation: false, invoiceBlockedByHandoff: null, cancel: true,
    });
    expect(salesOrderActions({ ...order, status: "awaiting_stock" }, staff)).toEqual({
      storefront: false, confirm: false, addDeposit: true, invoice: true, invoiceNeedsLocation: false, invoiceBlockedByHandoff: null, cancel: true,
    });
    for (const status of ["invoiced", "cancelled"] as const) {
      expect(salesOrderActions({ ...order, status }, staff)).toEqual({
        storefront: false, confirm: false, addDeposit: false, invoice: false, invoiceNeedsLocation: false, invoiceBlockedByHandoff: null, cancel: false,
      });
    }
  });

  it("stops deposits once paid in full", () => {
    expect(salesOrderActions({ ...order, balance: "0.00" }, staff).addDeposit).toBe(false);
  });

  it("offers nothing without sales.orders or on imported history", () => {
    const none = { storefront: false, confirm: false, addDeposit: false, invoice: false, invoiceNeedsLocation: false, invoiceBlockedByHandoff: null, cancel: false };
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

describe("invoice needs a location", () => {
  it("refuses Invoice on an order with no location and an unheld line", () => {
    const noLocation = { ...order, location_id: null };
    expect(salesOrderActions(noLocation, staff)).toMatchObject({ invoice: false, invoiceNeedsLocation: true });
  });

  it("allows Invoice with no location when every line is already held", () => {
    const allHeld = { ...order, location_id: null, lines: [{ qty: 2, held_qty: 2 }] };
    expect(salesOrderActions(allHeld, staff)).toMatchObject({ invoice: true, invoiceNeedsLocation: false });
  });

  it("never flags it for users who could not invoice anyway", () => {
    expect(salesOrderActions({ ...order, location_id: null }, { permissions: [] }).invoiceNeedsLocation).toBe(false);
  });
});

describe("line stock", () => {
  const live = { status: "open" as const, awaiting_stock: false, location_id: "kram" };
  const line = { qty: 2, held_qty: 0, hold_location_id: null };
  it("reads status first: invoiced lines are issued, cancelled lines show nothing", () => {
    const issued = { qty: 2, held_qty: 2, hold_location_id: "show" };
    expect(lineStock({ ...live, status: "invoiced" }, issued)).toEqual({ kind: "issued", locationId: "show" });
    expect(lineStock({ ...live, status: "invoiced" }, line)).toEqual({ kind: "issued", locationId: "kram" });
    expect(lineStock({ ...live, status: "cancelled" }, issued)).toEqual({ kind: "none" });
  });

  it("shows held, awaiting stock or not held on live orders", () => {
    expect(lineStock(live, { qty: 2, held_qty: 2, hold_location_id: "kram" })).toEqual({ kind: "held", locationId: "kram" });
    expect(lineStock({ ...live, awaiting_stock: true }, line)).toEqual({ kind: "awaiting" });
    expect(lineStock(live, line)).toEqual({ kind: "not_held" });
    expect(lineStock({ ...live, status: "draft" }, line)).toEqual({ kind: "not_held" });
  });
});

describe("deposit input separators", () => {
  it("refuses thousands separators and a trailing point instead of guessing", () => {
    for (const typed of ["1,500", "1 500", "1500."]) {
      expect(zarToMinorUnits(typed)).toBeNull();
      expect(depositProblem(typed, "5000.00")).toMatch(/without spaces or commas/);
    }
  });
});

describe("storefront orders", () => {
  const paid = { ...order, balance: "0.00" };
  it("never offers cancel or deposits, whatever the handoff status", () => {
    for (const status of ["pending", "processing", "stock_conflict", "imported", "failed"] as const) {
      const actions = salesOrderActions({ ...order, storefront_handoff_status: status }, staff);
      expect(actions).toMatchObject({ storefront: true, cancel: false, addDeposit: false });
    }
  });

  it("offers Invoice only once the handoff is imported", () => {
    expect(salesOrderActions({ ...paid, storefront_handoff_status: "imported" }, staff))
      .toMatchObject({ invoice: true, invoiceBlockedByHandoff: null });
    for (const status of ["pending", "processing"] as const) {
      const actions = salesOrderActions({ ...paid, storefront_handoff_status: status }, staff);
      expect(actions.invoice).toBe(false);
      expect(actions.invoiceBlockedByHandoff).toMatch(/still being imported/);
    }
    for (const status of ["stock_conflict", "failed"] as const) {
      const actions = salesOrderActions({ ...paid, storefront_handoff_status: status }, staff);
      expect(actions.invoice).toBe(false);
      expect(actions.invoiceBlockedByHandoff).toMatch(/needs attention/);
    }
  });

  it("explains nothing to users who could not invoice anyway", () => {
    expect(salesOrderActions({ ...paid, storefront_handoff_status: "failed" }, { permissions: [] }).invoiceBlockedByHandoff)
      .toBeNull();
    expect(salesOrderActions({ ...paid, status: "invoiced", storefront_handoff_status: "failed" }, staff).invoiceBlockedByHandoff)
      .toBeNull();
  });
});

describe("status labels", () => {
  it("never shows a raw status word", () => {
    expect(SALES_ORDER_STATUS.awaiting_stock.label).toBe("Awaiting stock");
    expect(Object.values(SALES_ORDER_STATUS).every(({ label }) => /^[A-Z][a-z ]+$/.test(label))).toBe(true);
  });
});
