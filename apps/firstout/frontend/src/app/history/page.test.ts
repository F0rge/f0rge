import { QueryClientProvider } from "@tanstack/react-query";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, it, vi } from "vitest";

import type { AuthUser } from "@/lib/api";
import { createQueryClient } from "@/lib/query-client";
import { readWorkspaceQuery, workspaceIdentity } from "@/lib/record-workspace";
import HistoryPage from "./page";

const user = vi.hoisted(() => ({ id: "u", role: "books", team: { id: "t" }, permissions: ["books.mutate"] }));
const search = "tab=purchases&purchases.sort=bill_number&purchases.direction=asc";
vi.mock("next/navigation", () => ({
  usePathname: () => "/history",
  useRouter: () => ({ push() {}, replace() {} }),
  useSearchParams: () => new URLSearchParams(search),
}));
vi.mock("@/lib/auth", () => ({ useAuth: () => ({ loading: false, user }) }));

it("opens the tab in the URL and lists it under its own prefix, cost-masked amounts included", () => {
  const client = createQueryClient();
  client.setQueryDefaults(["record-workspace"], { staleTime: Infinity });
  const query = readWorkspaceQuery(new URLSearchParams(search), "-issue_date", "purchases");
  expect(query.sort).toEqual({ field: "bill_number", direction: "asc" });
  client.setQueryData(["record-workspace", workspaceIdentity(user as unknown as AuthUser), "purchase-history", query, 0], {
    items: [{
      id: "1", bill_id: "b", bill_number: "BILL-7", issue_date: "2020-01-02", supplier_id: "s", supplier_name: "Maker",
      description: "Old chair", qty: 2, currency: "EUR", unit_amount: null, amount_foreign: null,
      fx_rate_known: false, bill_amount_zar: null,
    }],
    total: 1, counts: { active: 1, archived: 0 }, revisions: {}, selection_token: null,
    selection_count: 0, selection_ids: [], bulk_available: false,
  });
  const html = renderToStaticMarkup(createElement(QueryClientProvider, { client }, createElement(HistoryPage)));
  expect(html).toContain("BILL-7");
  expect(html).toContain("No ZAR rate");
  expect(html).toContain('id="purchases-search"');
  // Only the open tab queries and renders its table.
  expect(html).not.toContain('id="sales-search"');
});
