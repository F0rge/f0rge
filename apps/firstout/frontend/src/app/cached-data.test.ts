import { onlineManager, QueryClientProvider, type QueryClient, type QueryKey } from "@tanstack/react-query";
import { createElement, type ComponentType } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";

import { BooksHistory } from "@/components/books-history";
import { CostAuditPanel } from "@/components/cost-audit-panel";
import { PurchaseOrderComposer } from "@/components/purchase-orders/composer";
import { SelectedOrder } from "@/components/purchase-orders/selected-order";
import { SalesHistoryTable } from "@/components/records/history-tables";
import { createQueryClient, getCurrentQueryData } from "@/lib/query-client";
import { ApiError, updateCustomer, type AuthUser } from "@/lib/api";
import { queryKeys } from "@/lib/queries";
import { readWorkspaceQuery, workspaceIdentity } from "@/lib/record-workspace";
import BillDetailPage from "./bills/[id]/page";
import BooksPeriodsPage from "./books-periods/page";
import CreditNotesPage from "./credit-notes/page";
import CustomerDetailPage from "./customers/[id]/page";
import InvoiceDetailPage from "./invoices/[id]/page";
import JournalsPage from "./journals/page";
import LaybysPage from "./laybys/page";
import OrdersPage from "./orders/page";
import HomePage from "./page";
import PurchaseOrderDetailPage from "./purchase-orders/[id]/page";
import PurchaseOrdersPage from "./purchase-orders/page";
import ReorderPage from "./reorder/page";
import ReturnsPage from "./returns/page";
import Vat201Page from "./vat201/page";

vi.mock("next/navigation", () => ({
  useParams: () => ({ id: "1" }),
  usePathname: () => "/",
  useRouter: () => ({ push() {}, replace() {} }),
  useSearchParams: () => new URLSearchParams(),
}));
vi.mock("@/lib/auth", () => ({
  useAuth: () => ({
    loading: false,
    user: {
      id: "u", role: "owner", display_name: "Owner", team: { id: "t" },
      permissions: ["users.manage", "books.mutate", "books.journals", "catalogue.mutate", "po.raise", "stock.cost.view"],
    },
  }),
}));

type Cached = [key: QueryKey, data: unknown][];

/** First paint of a screen whose data is kept from an earlier visit and is being refreshed. */
function paint<P extends object>(screen: ComponentType<P>, cached: Cached, props = {} as P) {
  const client = createQueryClient();
  for (const [key, data] of cached) client.setQueryData(key, data);
  return render(client, screen, props);
}

function render<P extends object>(client: QueryClient, screen: ComponentType<P>, props = {} as P) {
  return renderToStaticMarkup(createElement(QueryClientProvider, { client }, createElement(screen, props)));
}

const list = (...items: object[]) => ({ items, total: items.length });
// The mocked user's workspace identity (record-workspace query keys).
const owner = workspaceIdentity({
  id: "u", role: "owner", team: { id: "t" },
  permissions: ["users.manage", "books.mutate", "books.journals", "catalogue.mutate", "po.raise", "stock.cost.view"],
} as unknown as AuthUser);
/** A createWorkspaceTable page cached for its default query (`prefix` is the table id). */
const workspacePage = (resource: string, sort: string, prefix: string, ...items: object[]): Cached[number] => [
  ["record-workspace", owner, resource, readWorkspaceQuery(new URLSearchParams(), sort, prefix), 0],
  { ...list(...items), counts: { active: items.length, archived: 0 }, revisions: {}, selection_token: null, selection_count: 0, selection_ids: [], bulk_available: false },
];
const order = { id: "1", po_number: "PO-1", supplier_id: "s", supplier_name: "Maker", status: "open", lines: [], bills: [], needs_sku_count: 0, created_at: "2026-12-01", source_amounts_known: true, source_currency_known: true };
const supplier = { id: "s", name: "Maker", default_currency: "EUR" };
const purchaseOrder = (status: string): Cached => [
  [["purchase-orders", "detail", "1"], { ...order, status }],
  [["suppliers", "detail", "s"], supplier],
];
const invoice = { id: "1", invoice_number: "INV-1", customer_id: "c", customer_name: "Buyer", status: "unpaid", balance: "10.00", amount_paid: "0.00", amount_credited: "0.00", lines: [] };

describe("screens with data from an earlier visit", () => {
  it.each<[string, string, () => string]>([
    ["home", "5 low-stock", () => paint(HomePage, [[["home-summary"], { on_hand_qty: 1, on_order_qty: 1, low_stock_count: 5, open_laybys_count: 0, needs_attention: [], recent_movements: [], open_returns_count: 0, home_currency: "ZAR" }]])],
    ["reorder", "SKU-1", () => paint(ReorderPage, [[["reorder"], [{ sku_id: "1", our_ref: "SKU-1", name: "Table", order_up_to: null, min_order_qty: null, pack_multiple: null }]]])],
    ["journals", "JNL-1", () => paint(JournalsPage, [[["record-workspace", owner, "journals", readWorkspaceQuery(new URLSearchParams(), "-entry_date", "journals"), 0], { ...list({ id: "1", journal_number: "JNL-1", status: "posted", document_type: "manual", entry_date: "2026-12-01", debit_total_zar: "1", credit_total_zar: "1" }), counts: { active: 1, archived: 0 }, revisions: {}, selection_token: null, selection_count: 0, selection_ids: [], bulk_available: false }]])],
    ["returns", "RET-1", () => paint(ReturnsPage, [workspacePage("returns", "-created_at", "returns", { id: "1", return_number: "RET-1", status: "draft", reason: "damaged", created_at: "2026-12-01" })])],
    ["credit notes", "CN-1", () => paint(CreditNotesPage, [workspacePage("credit-notes", "-issue_date", "credit-notes", { id: "1", credit_note_number: "CN-1", invoice_id: "1" })])],
    ["laybys", "LAY-1", () => paint(LaybysPage, [workspacePage("laybys", "-created_at", "laybys", { id: "1", layby_number: "LAY-1", status: "open", due_date: "2027-01-01" })])],
    ["sales orders", "SO-1", () => paint(OrdersPage, [workspacePage("sales-orders", "-created_at", "orders", { id: "1", so_number: "SO-1", status: "open", balance: "0", amount_paid: "0", total_inc_vat: "0" })])],
    ["books periods", "29 Feb 2024", () => paint(BooksPeriodsPage, [[["books-periods"], [{ id: "1", period_from: "2024-02-01", period_to: "2024-02-29", status: "open" }]]])],
    ["VAT201", "29 Feb 2024", () => paint(Vat201Page, [[["vat201-periods"], [{ id: "1", period_from: "2024-01-01", period_to: "2024-02-29", status: "open" }]]])],
    ["purchase orders", "Select purchase order PO-1", () => paint(PurchaseOrdersPage, [workspacePage("purchase-orders", "-created_at", "purchase-orders", order)])],
    ["the order beside the list", "PO-1", () => paint(SelectedOrder, purchaseOrder("open"), { id: "1" })],
    ["a purchase order", "PO-1", () => paint(PurchaseOrderDetailPage, purchaseOrder("open"))],
    ["an invoice", "INV-1", () => paint(InvoiceDetailPage, [[["invoices", "detail", "1"], { invoice }]])],
    ["a bill", "BILL-1", () => paint(BillDetailPage, [[["bills", "detail", "1"], { payments: [], bill: { id: "1", bill_number: "BILL-1", status: "unpaid", currency: "ZAR", attachments: [], lines: [] } }]])],
    ["a customer", "Buyer", () => paint(CustomerDetailPage, [[[...queryKeys.customers, "detail", "1"], { id: "1", name: "Buyer", price_classification: "Retail" }], [[...queryKeys.priceLists, "options"], []]])],
    ["books history", "approved", () => paint(BooksHistory, [[["books-events", { documentType: "bill", documentId: "1" }], [{ id: "1", action: "approved", created_at: "2026-12-01" }]]], { documentType: "bill", documentId: "1" })],
    ["cost history", "Land PO", () => paint(CostAuditPanel, [[["cost-audit", "1"], [{ id: "1", source: "Land PO", created_at: "2026-12-01" }]]], { pinnedSkuId: "1" })],
    ["party history", "Old sofa", () => paint(SalesHistoryTable, [[["sales-history", { customerId: "1" }, { page: 1, pageSize: 25, q: "" }], list({ document_id: "1", description: "Old sofa", qty: "1" })]], { customerId: "1" })],
  ])("%s shows it while refreshing", (_screen, text, html) => {
    expect(html()).toContain(text);
  });

  it("lists purchase orders with one status tag and quiet second lines", () => {
    const html = paint(PurchaseOrdersPage, [workspacePage("purchase-orders", "-created_at", "purchase-orders",
      { ...order, id: "2", po_number: "PO-2", is_archive: true, supplier_ref: "R-9", needs_sku_count: 2 },
      { ...order, needs_sku_count: 3 },
    )]);
    expect(html).toContain('Imported<span class="firstout-sr-only"> history</span> · Ref R-9');
    expect(html).toContain("3 need SKUs");
    expect(html).not.toContain("2 need SKUs");
    expect(html).not.toMatch(/cds--tag[^>]*>Imported history/);
  });

  it("does not take a payment on an invoice balance that is still being refreshed", () => {
    const html = paint(InvoiceDetailPage, [[["invoices", "detail", "1"], { invoice }]]);
    expect(html).toMatch(/<button[^>]*disabled=""[^>]*>Record payment in/);
  });

  it("does not start editing or prefilling an order from the earlier copy", () => {
    const pending = paint(PurchaseOrderDetailPage, purchaseOrder("pending_approval"));
    expect(pending).toContain("PO-1");
    expect(pending).not.toContain('id="po-edit-supplier-ref"');
    const choices: Cached = [[["suppliers", "options"], [supplier]]];
    const open = { open: true, onClose() {}, onCreated() {} };
    expect(paint(PurchaseOrderComposer, choices, open)).not.toContain("Loading supplier choices");
    expect(paint(PurchaseOrderComposer, choices, { ...open, prefillSkuId: "new" })).toContain("Loading supplier choices");
  });
});

describe("refreshing retained records", () => {
  function mountedClient(refreshUser?: () => Promise<void>) {
    const client = createQueryClient(refreshUser);
    // Inspect the same mounted query after each transition without starting another fetch on render.
    client.setDefaultOptions({ queries: { retry: false, refetchOnMount: false, retryOnMount: false } });
    return client;
  }

  it("uses the current cache state when submitting a confirmation opened before a refresh", async () => {
    const client = mountedClient();
    const key = ["bills", "detail", "1"];
    const original = { approval_status: "awaiting_approval" };
    const updated = { approval_status: "approved" };
    const readAtSubmit = () => getCurrentQueryData<typeof original>(client, key);
    try {
      client.setQueryData(key, original);
      expect(readAtSubmit()).toEqual(original);

      await client.invalidateQueries({ queryKey: key, refetchType: "none" });
      expect(readAtSubmit()).toBeUndefined();

      const refresh = client.fetchQuery({ queryKey: key, queryFn: async () => updated });
      expect(readAtSubmit()).toBeUndefined();
      await refresh;
      expect(readAtSubmit()).toEqual(updated);
    } finally {
      client.clear();
    }
  });

  it.each(["invoice", "purchase order"] as const)("keeps a %s readable but locks writes through failure and an offline retry", async (kind) => {
    const client = mountedClient();
    const isInvoice = kind === "invoice";
    const key = [isInvoice ? "invoices" : "purchase-orders", "detail", "1"];
    const data = isInvoice ? { invoice } : { ...order, status: "pending_approval" };
    const screen = isInvoice ? InvoiceDetailPage : PurchaseOrderDetailPage;
    const label = isInvoice ? "INV-1" : "PO-1";
    const action = isInvoice ? "Record payment in" : "Approve";
    const disabled = new RegExp(`<button[^>]*disabled=""[^>]*>${action}<`);
    client.setQueryData(key, data);
    client.setQueryData(["suppliers", "detail", "s"], supplier);
    vi.stubGlobal("fetch", async (path: string) => {
      if (path === "/api/v1/invoices/1") return Response.json(invoice);
      if (path === "/api/v1/purchase-orders/1") return Response.json(data);
      if (path.startsWith("/api/v1/payments") || path.startsWith("/api/v1/credit-notes")) return Response.json(list());
      if (path === "/api/v1/customers/c" || path === "/api/v1/settings") return Response.json({});
      throw Error(`Unexpected fixture request: ${path}`);
    });
    client.mount();
    try {
      await expect(client.fetchQuery({ queryKey: key, queryFn: async () => { throw new ApiError(503, "Temporarily down"); } })).rejects.toThrow("Temporarily down");
      const failed = render(client, screen);
      expect(failed).toContain(label);
      expect(failed).toMatch(disabled);
      if (!isInvoice) expect(failed).not.toContain('id="po-edit-supplier-ref"');

      onlineManager.setOnline(false);
      const retry = client.fetchQuery({ queryKey: key, queryFn: async () => data });
      expect(client.getQueryState(key)?.fetchStatus).toBe("paused");
      const paused = render(client, screen);
      expect(paused).toContain(label);
      expect(paused).toMatch(disabled);
      onlineManager.setOnline(true);
      await retry;
      const recovered = render(client, screen);
      expect(recovered).toContain(label);
      expect(recovered).toContain(`>${action}<`);
      expect(recovered).not.toMatch(disabled);
      if (!isInvoice) expect(recovered).toContain('id="po-edit-supplier-ref"');
    } finally {
      onlineManager.setOnline(true);
      vi.unstubAllGlobals();
      client.unmount();
      client.clear();
    }
  });

  it("locks a previously successful invoice when the first refresh pauses offline", async () => {
    const client = mountedClient();
    const key = ["invoices", "detail", "1"];
    client.setQueryData(key, { invoice });
    onlineManager.setOnline(false);
    try {
      const paused = client.fetchQuery({ queryKey: key, queryFn: async () => ({ invoice }) });
      expect(client.getQueryState(key)).toMatchObject({ status: "success", fetchStatus: "paused" });
      expect(render(client, InvoiceDetailPage)).toMatch(/<button[^>]*disabled=""[^>]*>Record payment in/);
      await client.cancelQueries({ queryKey: key }, { silent: true });
      await expect(paused).rejects.toThrow();
    } finally {
      client.clear();
      onlineManager.setOnline(true);
    }
  });

  it("sends a customer PATCH with only edited fields, including explicitly cleared values", async () => {
    const fetch = vi.fn<(url: string, options: RequestInit) => Promise<Response>>().mockResolvedValue(Response.json({}));
    vi.stubGlobal("fetch", fetch);
    try {
      await updateCustomer("1", { email: "", phone: " 555 ", payment_terms_days: null });
      const [url, options] = fetch.mock.calls[0];
      expect(url).toBe("/api/v1/customers/1");
      expect(options.method).toBe("PATCH");
      expect(JSON.parse(String(options.body))).toEqual({ email: null, phone: "555", payment_terms_days: null });
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it.each([401, 403])("evicts cost and actor data on %i even while identity still grants cost access", async (status) => {
    const refreshUser = vi.fn(async () => {});
    const client = mountedClient(refreshUser);
    const key = ["cost-audit", "1"];
    const sibling = ["cost-audit", "2"];
    const entries = [{ id: "1", new_cost_zar: "739.24", source: "Land PO", changed_by_email: "staff@example.test", created_at: "2026-12-01" }];
    client.setQueryData(key, entries);
    client.setQueryData(sibling, entries);
    client.setQueryData(["locations"], ["shop"]);
    const html = () => render(client, CostAuditPanel, { pinnedSkuId: "1" });
    expect(html()).toContain("staff@example.test");
    const denied = new ApiError(status, "Access denied");
    const fail = () => client.fetchQuery({ queryKey: key, queryFn: async () => { throw denied; } });
    await expect(fail()).rejects.toBe(denied);
    expect(html()).toContain("Access denied");
    expect(html()).not.toContain("739.24");
    expect(html()).not.toContain("staff@example.test");
    expect(client.getQueryData(key)).toBeUndefined();
    expect(client.getQueryData(sibling)).toBeUndefined();
    expect(client.getQueryData(["locations"])).toEqual(status === 401 ? undefined : ["shop"]);
    await expect(fail()).rejects.toBe(denied);
    expect(refreshUser).toHaveBeenCalledTimes(1);
    await client.fetchQuery({ queryKey: key, queryFn: async () => entries });
    expect(html()).toContain("739.24");
    client.clear();
  });
});
