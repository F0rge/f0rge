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
