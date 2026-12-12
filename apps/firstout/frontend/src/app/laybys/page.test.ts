import { QueryClientProvider } from "@tanstack/react-query";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, it, vi } from "vitest";

import type { AuthUser } from "@/lib/api";
import { createQueryClient } from "@/lib/query-client";
import { queryKeys } from "@/lib/queries";
import { readWorkspaceQuery, workspaceIdentity } from "@/lib/record-workspace";
import { DEFAULT_SORT } from "./laybys-search";
import LaybysPage from "./page";

const user = vi.hoisted(() => ({
  id: "u", role: "owner", display_name: "Owner", team: { id: "t", name: "Team" }, permissions: ["sales.laybys"],
}));
const search = `laybys.filters=${JSON.stringify([{ field: "customer_id", operator: "eq", value: "c-1" }])}`;
vi.mock("next/navigation", () => ({
  usePathname: () => "/laybys",
  useRouter: () => ({ push() {}, replace() {} }),
  useSearchParams: () => new URLSearchParams(search),
}));
vi.mock("@/lib/auth", () => ({ useAuth: () => ({ loading: false, user }) }));

const layby = (id: string, status: string, due_date: string) => ({
  id, layby_number: id.toUpperCase(), customer_id: "c-1", customer_name: "Jane", location_id: "l-1",
  location_name: "Bedfordview", status, due_date, total_inc_vat: "1000.00", amount_paid: "200.00",
  balance: "800.00", hold_stock: true, items_label: "Oak chair", created_at: "2026-01-01T08:00:00Z",
  updated_at: "2026-01-01T08:00:00Z",
});

it("names the customer filter, marks overdue laybys and keeps Manage", () => {
  const client = createQueryClient();
  client.setQueryDefaults(["record-workspace"], { staleTime: Infinity });
  client.setQueryDefaults(queryKeys.customers, { staleTime: Infinity });
  const query = readWorkspaceQuery(new URLSearchParams(search), DEFAULT_SORT, "laybys");
  client.setQueryData(["record-workspace", workspaceIdentity(user as unknown as AuthUser), "laybys", query, 0], {
    items: [layby("lb-1", "open", "2020-01-01"), layby("lb-2", "ready", "2099-01-01"), layby("lb-3", "completed", "2020-01-01")],
    total: 3, counts: { active: 3, archived: 0 }, revisions: {}, selection_token: null,
    selection_count: 0, selection_ids: [], bulk_available: false,
  });
  client.setQueryData([...queryKeys.customers, "detail", "c-1"], { id: "c-1", name: "Jane Mokoena" });
  const html = renderToStaticMarkup(createElement(QueryClientProvider, { client }, createElement(LaybysPage)));
  expect(html).toContain("Customer is Jane Mokoena");
  expect(html).toContain(">Overdue</span>");
  expect(html).toContain(">Ready for collection</span>");
  expect(html.match(/>Manage</g)).toHaveLength(2);
  expect(html).toContain("R 800.00");
});
