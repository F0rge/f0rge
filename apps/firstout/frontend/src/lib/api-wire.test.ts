import { afterEach, beforeEach, expect, it, vi } from "vitest";

import * as api from "./api";
import { downloadApiFile } from "./download";
import { bindStaffTab, setStaffTokenGetter } from "./staff-fetch";

vi.mock("./download", () => ({ downloadApiFile: vi.fn(async () => {}) }));

const fetch = vi.fn<typeof globalThis.fetch>();
let releaseTab = () => {};
beforeEach(() => {
  fetch.mockReset().mockImplementation(async () => new Response("{}"));
  vi.stubGlobal("fetch", fetch);
  setStaffTokenGetter(async () => "token");
  releaseTab = bindStaffTab("tab-1", () => {});
});
afterEach(() => {
  releaseTab();
  setStaffTokenGetter(null);
  vi.unstubAllGlobals();
});

const { signal } = new AbortController();
const file = new File(["x"], "bill.pdf", { type: "application/pdf" });
const statement = { closing_balance_zar: "0.00", closing_date: "2026-01-31" };
const AUTH = { authorization: "Bearer token", "x-firstout-tab": "tab-1" };
const JSON_HEADERS = { ...AUTH, "content-type": "application/json" };

const sku = { our_ref: "R1", name: "Oak table", design: "Oak" };
const route = { from_location_id: "l1", to_location_id: "l2" };
const item = { sku_id: "s1", qty: 2 };
const sources = { location_id: "l1", invoice_id: "i1", layby_id: "lb1", sales_order_id: "so1" };
const goodsBack: api.CreateStockReturnPayload = { invoice_id: "i1", location_id: "l1", reason: "damaged", disposition: "restock", lines: [] };
const layby: api.CreateLaybyPayload = { customer_id: "c1", location_id: "l1", due_date: "2026-02-01", hold_stock: false, deposit_amount: "0", tender: "cash", lines: [] };

/** What each kind of endpoint helper puts on the wire: method, path and query, headers, body. */
it.each<[string, () => Promise<unknown>, string, unknown?]>([
  ["get", () => api.listLocations(), "GET /locations"],
  ["get by id", () => api.getSku("s1"), "GET /skus/s1"],
  ["two ids", () => api.deletePriceListItem("p1", "s1"), "DELETE /price-lists/p1/items/s1"],
  ["bodiless post", () => api.postJournal("j1"), "POST /journals/j1/post"],
  ["action in the path", () => api.billAction("b1", "approve"), "POST /bills/b1/approve"],
  ["create", () => api.createLocation({ name: "A", type: "warehouse" }), "POST /locations", { name: "A", type: "warehouse" }],
  ["update", () => api.updateSku("s1", { name: "Oak" }), "PATCH /skus/s1", { name: "Oak" }],
  ["wrapped payload", () => api.voidPayment("p1", "wrong"), "POST /payments/p1/void", { reason: "wrong" }],
  ["list defaults", () => api.listInvoices(), "GET /invoices?limit=50&offset=0"],
  ["list filters", () => api.listInvoices({ limit: 10, offset: 0, q: " a & b ", status: " ", needs_skus: false, bill_id: "b" }), "GET /invoices?limit=10&offset=0&q=a+%26+b&bill_id=b"],
  ["optional filters", () => api.listSkuUnitCosts({ q: "  ", category: " sofas ", lifecycle: "all" }), "GET /skus/unit-costs?lifecycle=all&category=sofas"],
  ["false is sent", () => api.listSupplierOptions(), "GET /suppliers/options?archived=false"],
  ["repeated filter", () => api.listPicks("till", { openOnly: false, excludeStatus: ["staged", "cancelled"] }), "GET /picks?source_type=till&exclude_status=staged&exclude_status=cancelled"],
  ["free text", () => api.searchAll("oak & ash"), "GET /search?q=oak%20%26%20ash"],
  ["blank optional fields", () => api.startStocktake({ location_id: "l1", category: " " }), "POST /stocktakes", { location_id: "l1" }],
  ["empty body", () => api.confirmPick("k1"), "POST /picks/k1/confirm", {}],
  // Functions that build their own body: blank fields stay out, set ones are trimmed, and a 0 that means something is kept.
  ["product, blank optionals", () => api.createSku({ ...sku, our_barcode: " ", category: "", opening_date: "", carton_count: 0 }), "POST /skus", sku],
  ["product, all set", () => api.createSku({ ...sku, our_barcode: " 6001 ", category: " Sofas ", opening_date: " 2026-01-05 ", carton_count: 1 }), "POST /skus", { ...sku, our_barcode: "6001", category: "Sofas", opening_date: "2026-01-05", carton_count: 1 }],
  ["transfer, blank bins and notes", () => api.createTransfer({ ...route, lines: [{ ...item, from_bin_id: " ", to_bin_id: "" }], notes: "  " }), "POST /transfers", { ...route, lines: [item] }],
  ["transfer, bins and notes", () => api.createTransfer({ ...route, lines: [{ ...item, from_bin_id: " b1 ", to_bin_id: " b2 " }], notes: " fragile " }), "POST /transfers", { ...route, lines: [{ ...item, from_bin_id: "b1", to_bin_id: "b2" }], notes: "fragile" }],
  ["delivery for an invoice", () => api.createDelivery({ ...sources, source_type: "invoice", notes: " gate 2 " }), "POST /deliveries", { source_type: "invoice", location_id: "l1", invoice_id: "i1", notes: "gate 2" }],
  ["delivery for a layby", () => api.createDelivery({ ...sources, source_type: "layby", notes: " " }), "POST /deliveries", { source_type: "layby", location_id: "l1", layby_id: "lb1" }],
  ["delivery for a sales order", () => api.createDelivery({ ...sources, source_type: "sales_order" }), "POST /deliveries", { source_type: "sales_order", location_id: "l1", sales_order_id: "so1" }],
  ["delivered, nothing filled in", () => api.completeDelivery("d1", { delivery_date: " ", tracking_number: "", carrier: "" }), "POST /deliveries/d1/complete", {}],
  ["delivered, all filled in", () => api.completeDelivery("d1", { delivery_date: " 2026-01-05 ", tracking_number: "T1", carrier: "DHL" }), "POST /deliveries/d1/complete", { delivery_date: "2026-01-05", tracking_number: "T1", carrier: "DHL" }],
  ["packed without a carton count", () => api.packDelivery("d1"), "POST /deliveries/d1/pack", {}],
  ["packed with 0 cartons", () => api.packDelivery("d1", 0), "POST /deliveries/d1/pack", { carton_count: 0 }],
  ["return, blank notes", () => api.createReturn({ ...goodsBack, notes: " " }), "POST /returns", goodsBack],
  ["return, notes", () => api.createReturn({ ...goodsBack, notes: " scratched " }), "POST /returns", { ...goodsBack, notes: "scratched" }],
  ["layby, blank notes", () => api.createLayby({ ...layby, notes: "" }), "POST /laybys", layby],
  ["layby, notes", () => api.createLayby({ ...layby, notes: " ring first " }), "POST /laybys", { ...layby, notes: "ring first" }],
  ["adjustment", () => api.createAdjustment({ location_id: "l1", reason: "damage", notes: " " }), "POST /adjustments", { location_id: "l1", reason: "damage" }],
  ["adjustment line without a cost", () => api.addAdjustmentLine("a1", { sku_id: "s1", qty_delta: -2, unit_cost_zar: " " }), "POST /adjustments/a1/lines", { sku_id: "s1", qty_delta: -2 }],
  ["adjustment line with a cost", () => api.addAdjustmentLine("a1", { sku_id: "s1", qty_delta: 2, unit_cost_zar: " 4.50 " }), "POST /adjustments/a1/lines", { sku_id: "s1", qty_delta: 2, unit_cost_zar: "4.50" }],
  ["adjustment line at 0", () => api.patchAdjustmentLine("a1", "n1", { qty_delta: 0, unit_cost_zar: "" }), "PATCH /adjustments/a1/lines/n1", { qty_delta: 0 }],
  ["VAT lock alone", () => api.lockVat201Period("v1", { lock_books: false }), "POST /vat201/periods/v1/lock", {}],
  ["VAT lock with the books", () => api.lockVat201Period("v1", { lock_books: true }), "POST /vat201/periods/v1/lock", { lock_books: true }],
  ["pick staged, nothing chosen", () => api.completePick("k1", { staging_location_id: "", collect_from_showroom: false }), "POST /picks/k1/complete", {}],
  ["receipt without a bin", () => api.receivePurchaseOrder({ purchase_order_id: "po1", location_id: "l1", bin_id: " " }), "POST /receive", { purchase_order_id: "po1", location_id: "l1" }],
  ["journal", () => api.createJournal({ entry_date: " 2026-01-05 ", source: "", memo: " ", lines: [] }), "POST /journals", { entry_date: "2026-01-05", source: "manual", lines: [] }],
])("%s", async (_kind, send, request, body) => {
  await send();
  expect(fetch).toHaveBeenCalledTimes(1);
  const [url, init] = fetch.mock.calls[0];
  expect(`${init?.method ?? "GET"} ${url}`).toBe(request.replace(" ", " /api/v1"));
  expect(init?.credentials).toBe("include");
  expect(Object.fromEntries(new Headers(init?.headers))).toEqual(body === undefined ? AUTH : JSON_HEADERS);
  expect(init?.body ? JSON.parse(String(init.body)) : undefined).toEqual(body);
});

it("leaves an upload's content type to the browser", async () => {
  await api.uploadBankImport(file, " a1 ", statement);
  const [url, init] = fetch.mock.calls[0];
  expect([init?.method, url]).toEqual(["POST", "/api/v1/bank-imports"]);
  expect(Object.fromEntries(new Headers(init?.headers))).toEqual(AUTH);
  const sent = Object.fromEntries((init?.body as FormData).entries());
  expect(sent).toEqual({ file: expect.any(File), account_id: "a1", ...statement });
  expect((sent.file as File).name).toBe("bill.pdf");
});

it("passes a caller's signal, and ignores what React Query adds to a bare function", async () => {
  await api.listHeldSales("l1", signal);
  expect(fetch.mock.calls[0][1]?.signal).toBe(signal);
  const bare = api.listLocations as (context: unknown) => Promise<unknown>;
  await bare({ queryKey: ["locations"], signal });
  expect(fetch.mock.calls[1][0]).toBe("/api/v1/locations");
  expect(fetch.mock.calls[1][1]?.signal).toBeUndefined();
  const mutation = api.approvePurchaseOrder as (id: string, context: unknown) => Promise<unknown>;
  await mutation("po1", { client: {} });
  expect(fetch.mock.calls[2][1]?.body).toBeUndefined();
});

it("names downloads after the document or the report's dates", async () => {
  await api.downloadInvoicePdf("i1", "INV-7");
  expect(vi.mocked(downloadApiFile).mock.lastCall?.slice(0, 2)).toEqual(["/api/v1/invoices/i1/pdf", "INV-7.pdf"]);
  await api.previewQuotePdf("q1", "Q-2");
  expect(downloadApiFile).toHaveBeenLastCalledWith("/api/v1/quotes/q1/pdf", "Q-2.pdf", "open");
  await api.downloadJournalsCsv("2026-01-01", "2026-01-31", " till ");
  expect(downloadApiFile).toHaveBeenLastCalledWith(
    "/api/v1/reports/journals/csv?from=2026-01-01&to=2026-01-31&source=till",
    "journals-2026-01-01-to-2026-01-31.csv",
  );
});

it.each([
  ["a coded rejection", () => Response.json({ detail: { code: "price_conflict", message: "Prices changed" } }, { status: 409 }), 409, "Prices changed"],
  ["a validation error", () => Response.json({ detail: [{ msg: "Field required" }] }, { status: 422 }), 422, "Field required"],
  ["a server failure", () => new Response("", { status: 500 }), 500, "POST /bills/b1/attachments failed (500)"],
  ["a timeout", () => new Response("", { status: 504 }), 504, "POST /bills/b1/attachments timed out"],
])("reports %s", async (_kind, reply, status, message) => {
  fetch.mockImplementation(async () => reply());
  await expect(api.uploadBillAttachment("b1", file)).rejects.toMatchObject({ name: "ApiError", status, message });
});

it("reports a network failure, and resolves a 204 to undefined", async () => {
  fetch.mockRejectedValueOnce(new TypeError("fetch failed"));
  await expect(api.createAccount({ code: "1", name: "A", type: "asset" })).rejects.toMatchObject({ status: 0, message: "POST /accounts failed" });
  fetch.mockResolvedValueOnce(new Response(null, { status: 204 }));
  await expect(api.deleteQuote("q1")).resolves.toBeUndefined();
});
