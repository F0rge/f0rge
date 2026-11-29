import { describe, expect, it } from "vitest";

import { acceptedQuoteOrderLink, quoteStateFilterOptions, defaultValidUntil, isQuoteOpen, quoteActions, quoteState } from "./quote-state";

describe("quote state", () => {
  it("reads open quotes past their date as expired and keeps closed statuses", () => {
    expect(quoteState({ status: "draft", valid_until: "2026-11-30" }, "2026-11-21")).toBe("open");
    expect(quoteState({ status: "sent", valid_until: "2026-11-20" }, "2026-11-21")).toBe("expired");
    expect(quoteState({ status: "draft", valid_until: null }, "2026-11-21")).toBe("open");
    expect(quoteState({ status: "converted", valid_until: "2026-11-20" }, "2026-11-21")).toBe("converted");
    expect(isQuoteOpen({ status: "converted" })).toBe(false);
    expect(isQuoteOpen({ status: "accepted" })).toBe(false);
    expect(isQuoteOpen({ status: "expired" })).toBe(true);
  });

  it("is valid for 14 days by default", () => {
    expect(defaultValidUntil("2026-11-21")).toBe("2026-12-05");
  });
});

describe("quote actions", () => {
  const staff = { permissions: ["sales.quotes"] };
  it("offers mark sent on drafts, accept and cancel on draft or sent", () => {
    expect(quoteActions({ status: "draft" }, staff)).toEqual({ markSent: true, accept: true, cancel: true });
    expect(quoteActions({ status: "sent" }, staff)).toEqual({ markSent: false, accept: true, cancel: true });
    for (const status of ["expired", "accepted", "cancelled", "converted"] as const) {
      expect(quoteActions({ status }, staff)).toEqual({ markSent: false, accept: false, cancel: false });
    }
  });

  it("offers nothing without sales.quotes", () => {
    expect(quoteActions({ status: "draft" }, { permissions: ["till.sell"] })).toEqual({
      markSent: false, accept: false, cancel: false,
    });
    expect(quoteActions({ status: "draft" }, null).accept).toBe(false);
  });
});

describe("accepted quote link", () => {
  it("goes straight to its sales order, else to the orders list", () => {
    expect(acceptedQuoteOrderLink({ sales_order_id: "so-1", so_number: "SO-0007" }))
      .toEqual({ href: "/orders/so-1", label: "Open SO-0007" });
    expect(acceptedQuoteOrderLink({ sales_order_id: null, so_number: null }))
      .toEqual({ href: "/orders", label: "Find it in Orders" });
  });
});

describe("status filter per list view", () => {
  it("offers only states each view can hold", () => {
    expect(quoteStateFilterOptions(false).map((o) => o.value)).toEqual(["open", "expired", "cancelled"]);
    expect(quoteStateFilterOptions(true).map((o) => o.value)).toEqual(["converted", "accepted"]);
  });
});
