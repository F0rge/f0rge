import { QueryClientProvider } from "@tanstack/react-query";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, it, vi } from "vitest";

import type { AuthUser } from "@/lib/api";
import { createQueryClient } from "@/lib/query-client";
import { readWorkspaceQuery, workspaceIdentity } from "@/lib/record-workspace";
import PurchaseOrdersPage from "./page";

const user = vi.hoisted(() => ({
  id: "u", role: "owner", display_name: "Owner", team: { id: "t", name: "Team" }, permissions: ["po.raise"],
}));
let search = `record=po-2&purchase-orders.filters=${JSON.stringify([{ field: "status", operator: "eq", value: "open" }])}`;
vi.mock("next/navigation", () => ({
  usePathname: () => "/purchase-orders",
  useRouter: () => ({ push() {}, replace() {} }),
  useSearchParams: () => new URLSearchParams(search),
}));
vi.mock("@/lib/auth", () => ({ useAuth: () => ({ loading: false, user }) }));

const order = (id: string, extra: object) => ({
  id, po_number: id.toUpperCase(), supplier_id: "s-1", supplier_name: "Oak Works", supplier_ref: null,
  status: "open", line_count: 3, needs_sku_count: 0, is_archive: false, ordered_at: null,
  created_at: "2026-12-01T08:00:00Z", updated_at: "2026-12-01T08:00:00Z", ...extra,
});

it("lists orders on the shared grid with the status filter from the URL and the chosen order", () => {
  const client = createQueryClient();
  client.setQueryDefaults(["record-workspace"], { staleTime: Infinity });
  const query = readWorkspaceQuery(new URLSearchParams(search), "-created_at", "purchase-orders");
  client.setQueryData(["record-workspace", workspaceIdentity(user as unknown as AuthUser), "purchase-orders", query, 0], {
    items: [order("po-1", { needs_sku_count: 2 }), order("po-2", { is_archive: true, supplier_ref: "R9" })],
    total: 2, counts: { active: 2, archived: 0 }, revisions: {}, selection_token: null,
    selection_count: 0, selection_ids: [], bulk_available: false,
  });
  const html = renderToStaticMarkup(createElement(QueryClientProvider, { client }, createElement(PurchaseOrdersPage)));
  expect(html).toMatch(/aria-live="polite">2 purchase orders match your filters/);
  // One status tag per row, the SKU warning only on the order that needs it.
  expect(html.match(/cds--tag--gray/g)).toHaveLength(2);
  expect(html).toContain("2 need SKUs");
  expect(html).toContain("Ref R9");
  // The chosen order's row is the active one; every order number opens its row.
  expect(html).toMatch(/aria-current="true">PO-2<span/);
  expect(html).toMatch(/<button type="button" class="[^"]*rowOpen[^"]*">PO-1</);
  expect(html).toMatch(/value="open" selected="">Open<\/option>/);
  // Needs SKUs is a quick filter, not a heading button.
  expect(html).toContain('value="positive">Needs SKUs</option>');
  expect(html).toContain('value="zero">All SKUs matched</option>');
  // ?record= opens that order in the summary pane.
  expect(html).toContain("Loading selected purchase order");
  expect(html).toContain("New purchase order");
});

it("without ?record= the pane waits for the table's first order", () => {
  search = "";
  const html = renderToStaticMarkup(createElement(QueryClientProvider, { client: createQueryClient() }, createElement(PurchaseOrdersPage)));
  expect(html).toContain("Loading selected purchase order");
  expect(html).not.toContain("Select a purchase order to review");
});
