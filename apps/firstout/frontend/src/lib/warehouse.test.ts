import { describe, expect, it } from "vitest";

import type { InventorySku } from "./api";
import {
  deliveryActions,
  deliverySource,
  fullQtyReceivePayload,
  inboundStatusOptions,
  onHandAt,
  pickQty,
  receiveLandingSearch,
  receiveState,
  recordSearch,
  stockOnOrderHref,
  transferActions,
  transferDraftValid,
  transferPayloadLines,
  type TransferDraftLine,
} from "./warehouse";

const owner = { permissions: ["users.manage", "stock.transfer", "stock.receive", "till.sell"] };
const warehouse = { permissions: ["stock.transfer", "stock.receive"] };
const till = { permissions: ["till.sell"] };
const books = { permissions: ["books.mutate"] };

const line = (patch: Partial<TransferDraftLine>): TransferDraftLine => ({
  key: "k", skuId: "sku-1", qty: 1, fromBinId: "", toBinId: "", ...patch,
});

describe("transfer actions", () => {
  it("keeps today's permission gating per status", () => {
    expect(transferActions({ status: "draft" }, warehouse)).toEqual({ dispatch: true, receive: false, pdf: true, cancel: true });
    expect(transferActions({ status: "draft" }, till)).toEqual({ dispatch: false, receive: false, pdf: true, cancel: false });
    expect(transferActions({ status: "in_transit" }, till)).toEqual({ dispatch: false, receive: true, pdf: true, cancel: false });
    // Cancelling in transit restocks the source: users.manage (owner) only.
    expect(transferActions({ status: "in_transit" }, warehouse).cancel).toBe(false);
    expect(transferActions({ status: "in_transit" }, owner).cancel).toBe(true);
    expect(transferActions({ status: "in_transit" }, books)).toEqual({ dispatch: false, receive: false, pdf: true, cancel: false });
    expect(transferActions({ status: "cancelled" }, owner)).toEqual({ dispatch: false, receive: false, pdf: false, cancel: false });
    expect(transferActions({ status: "received" }, owner)).toEqual({ dispatch: false, receive: false, pdf: true, cancel: false });
  });

  it("receives the full dispatched quantity of every line", () => {
    expect(fullQtyReceivePayload({ lines: [{ id: "l1", qty_dispatched: 2.5 }, { id: "l2", qty_dispatched: 1 }] as never }))
      .toEqual({ lines: [{ line_id: "l1", qty_received: 2.5 }, { line_id: "l2", qty_received: 1 }] });
  });
});

describe("transfer draft", () => {
  const inventory = new Map([["sku-1", { locations: [{ location_id: "kv", on_hand: 3 }] } as unknown as InventorySku]]);
  const onHand = (skuId: string) => onHandAt(inventory, skuId, "kv");

  it("caps each line at the source's on-hand stock", () => {
    expect(onHandAt(inventory, "sku-1", "bv")).toBe(0);
    expect(transferDraftValid({ from: "kv", to: "bv", lines: [line({ qty: 3 })] }, onHand)).toBe(true);
    expect(transferDraftValid({ from: "kv", to: "bv", lines: [line({ qty: 4 })] }, onHand)).toBe(false);
  });

  it("needs two different locations, one SKU line and valid quantities", () => {
    expect(transferDraftValid({ from: "kv", to: "kv", lines: [line({})] }, onHand)).toBe(false);
    expect(transferDraftValid({ from: "", to: "bv", lines: [line({})] }, onHand)).toBe(false);
    expect(transferDraftValid({ from: "kv", to: "bv", lines: [line({ skuId: "" })] }, onHand)).toBe(false);
    expect(transferDraftValid({ from: "kv", to: "bv", lines: [line({ qty: "" })] }, onHand)).toBe(false);
    expect(transferDraftValid({ from: "kv", to: "bv", lines: [line({ qty: 0 })] }, onHand)).toBe(false);
    expect(transferDraftValid({ from: "kv", to: "bv", lines: [line({ qty: 1.00001 })] }, onHand)).toBe(false);
    // A blank extra line is ignored, as before.
    expect(transferDraftValid({ from: "kv", to: "bv", lines: [line({}), line({ skuId: "" })] }, onHand)).toBe(true);
  });

  it("drops blank lines and leaves default bins to the server", () => {
    expect(transferPayloadLines([
      line({ qty: 2, fromBinId: "f-default", toBinId: "t-2" }),
      line({ skuId: "" }),
    ], "f-default", "t-default")).toEqual([{ sku_id: "sku-1", qty: 2, from_bin_id: undefined, to_bin_id: "t-2" }]);
  });
});

describe("deliveries", () => {
  const row = { source_type: "invoice", source_number: null, invoice_number: "INV-0012", so_number: null, layby_number: null } as const;

  it("names the source by type and number", () => {
    expect(deliverySource({ ...row, source_number: "INV-0099" })).toBe("Invoice INV-0099");
    expect(deliverySource(row)).toBe("Invoice INV-0012");
    expect(deliverySource({ ...row, source_type: "sales_order", invoice_number: null, so_number: "SO-7" })).toBe("Sales order SO-7");
    expect(deliverySource({ ...row, source_type: "layby", invoice_number: null })).toBe("Layby");
  });

  it("offers the same steps per status as the old row actions", () => {
    expect(deliveryActions("draft", true)).toEqual({ pack: true, cancel: true, load: false, complete: false });
    expect(deliveryActions("packed", true)).toEqual({ pack: false, cancel: false, load: true, complete: true });
    expect(deliveryActions("loaded", true)).toEqual({ pack: false, cancel: false, load: false, complete: true });
    expect(deliveryActions("delivered", true)).toEqual({ pack: false, cancel: false, load: false, complete: false });
    expect(deliveryActions("draft", false)).toEqual({ pack: false, cancel: false, load: false, complete: false });
  });
});

describe("picks", () => {
  it("shows a kit's quantity, else the units a sale's pick needs", () => {
    expect(pickQty({ kit_qty: 2, lines: [] })).toBe(2);
    expect(pickQty({ kit_qty: null, lines: [{ qty_needed: 1 }, { qty_needed: 3 }] as never })).toBe(4);
  });
});

describe("inbound orders", () => {
  it("offers only statuses the lifecycle can hold", () => {
    expect(inboundStatusOptions(false)).toEqual([{ value: "on_water", label: "On water" }, { value: "landed", label: "Landed" }]);
    expect(inboundStatusOptions(true)).toEqual([{ value: "received", label: "Received" }]);
  });

  it("lands a bare /receive on landed orders and reads ?po= as the selected record", () => {
    const landed = encodeURIComponent(JSON.stringify([{ field: "status", operator: "eq", value: "landed" }]));
    expect(receiveLandingSearch(new URLSearchParams(""))).toBe(`filters=${landed}`);
    expect(receiveLandingSearch(new URLSearchParams("po=abc"))).toBe(`record=abc&filters=${landed}`);
    expect(receiveLandingSearch(new URLSearchParams("record=abc&sku=s1"))).toBe(`record=abc&sku=s1&filters=${landed}`);
    // Once the workspace has written its state (Reset filters included), the URL wins.
    expect(receiveLandingSearch(new URLSearchParams("sort=created_at&direction=desc&size=25&page=1"))).toBeNull();
    expect(receiveLandingSearch(new URLSearchParams("lifecycle=archived&po=abc"))).toBe("lifecycle=archived&record=abc");
  });

  it("drops the landed default in the Received view, where nothing is landed", () => {
    const landed = JSON.stringify([{ field: "status", operator: "eq", value: "landed" }]);
    const view = (extra: string) => new URLSearchParams(`lifecycle=archived&sort=created_at&direction=desc&size=25&page=1${extra}`);
    expect(receiveLandingSearch(view(`&filters=${encodeURIComponent(landed)}`)))
      .toBe("lifecycle=archived&sort=created_at&direction=desc&size=25&page=1");
    // Key order does not matter; a filter staff chose stays.
    const reordered = JSON.stringify([{ value: "landed", operator: "eq", field: "status" }]);
    expect(receiveLandingSearch(view(`&filters=${encodeURIComponent(reordered)}`))).not.toBeNull();
    const supplier = JSON.stringify([{ field: "status", operator: "eq", value: "landed" }, { field: "supplier_name", operator: "contains", value: "x" }]);
    expect(receiveLandingSearch(view(`&filters=${encodeURIComponent(supplier)}`))).toBeNull();
    expect(receiveLandingSearch(new URLSearchParams(`sort=created_at&filters=${encodeURIComponent(landed)}`))).toBeNull();
  });

  it("says whether a purchase order can be received", () => {
    expect(receiveState({ status: "landed" })).toBe("ready");
    expect(receiveState({ status: "on_water" })).toBe("not_landed");
    expect(receiveState({ status: "received" })).toBe("received");
  });

  it("links Stock on hand filtered to SKUs on order", () => {
    const params = new URLSearchParams(stockOnOrderHref().split("?")[1]);
    expect(stockOnOrderHref().startsWith("/stock?")).toBe(true);
    expect(JSON.parse(params.get("filters") ?? "")).toEqual([{ field: "on_order", operator: "gt", value: 0 }]);
    expect(params.get("sort")).toBe("name");
  });
});

describe("record selection after an action", () => {
  const SKU = "0b6c1d2e-3f40-4a5b-8c6d-7e8f90a1b2c3";
  const status = { field: "status", operator: "eq", value: "landed" };
  const location = { field: "location_id", operator: "eq", value: "kv" };
  const current = new URLSearchParams({
    q: "PO", filters: JSON.stringify([status, location]), sort: "po_number", direction: "asc", size: "25", page: "3", sku: SKU,
  });

  it("keeps the view and pins the record for an action that leaves it open", () => {
    const next = new URLSearchParams(recordSearch(current, "po-1", "-created_at", false));
    expect(next.get("record")).toBe("po-1");
    expect(next.get("page")).toBe("3");
    expect(next.get("lifecycle")).toBeNull();
    expect(JSON.parse(next.get("filters") ?? "")).toEqual([status, location]);
  });

  it("opens the closed view on the record, newest change first, without status filters", () => {
    const next = new URLSearchParams(recordSearch(current, "po-1", "-created_at", true));
    expect(next.get("record")).toBe("po-1");
    expect(next.get("lifecycle")).toBe("archived");
    expect(JSON.parse(next.get("filters") ?? "")).toEqual([location]);
    expect([next.get("sort"), next.get("direction"), next.get("page")]).toEqual(["updated_at", "desc", "1"]);
    expect(next.get("q")).toBe("PO");
    // The shell SKU panel stays open.
    expect(next.get("sku")).toBe(SKU);
  });
});
