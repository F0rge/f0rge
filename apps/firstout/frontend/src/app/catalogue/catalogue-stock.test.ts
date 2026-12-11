import { QueryClientProvider, type QueryClient } from "@tanstack/react-query";
import { createElement, type ComponentType } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import { createQueryClient } from "@/lib/query-client";
import CataloguePage from "./page";
import StockPage from "../stock/page";

vi.mock("next/navigation", () => ({
  useSearchParams: () => new URLSearchParams(), usePathname: () => "/catalogue",
  useRouter: () => ({ replace() {}, push() {} }),
}));
vi.mock("@/lib/auth", () => ({
  useAuth: () => ({ user: { id: "staff", role: "warehouse", team: { id: "team" }, permissions: [] } }),
}));

function paint(client: QueryClient, screen: ComponentType) {
  return renderToStaticMarkup(createElement(QueryClientProvider, { client }, createElement(screen)));
}

afterEach(() => vi.unstubAllGlobals());

it("requests and caches distinct rows for the catalogue and stock screens", async () => {
  const client = createQueryClient();
  const compact = { id: "chair", name: "Synthetic chair", our_ref: "SKU-C", preferred_supplier_name: "Maker",
    category: "Chairs", subcategory: null, is_kit: false, retail_inc_vat: "115", on_hand: "2", photo_version: "v1" };
  const full = { ...compact, held: "0", available: "2", on_order: "0",
    stock_locations: [{ location_name: "Main warehouse", location_id: "main", on_hand: "2" }] };
  const fetch = vi.fn(async (_url: string, init: RequestInit) => {
    const { projection } = JSON.parse(String(init.body));
    return Response.json({ items: [projection ? compact : full], total: 1, counts: { active: 1, archived: 0 },
      revisions: { chair: "revision" }, bulk_available: true, selection_count: 1, selection_ids: ["chair"], selection_token: "snapshot" });
  });
  vi.stubGlobal("fetch", fetch);
  for (const [screen, expected] of [[CataloguePage, "Maker"], [StockPage, "Main warehouse 2"]] as const) {
    paint(client, screen);
    // SSR registers the screen's queries. Run the new workspace read, then simulate a return visit.
    const pending = client.getQueryCache().findAll({ queryKey: ["record-workspace"] })
      .filter((entry) => entry.state.status === "pending");
    expect(pending).toHaveLength(1);
    await pending[0].fetch();
    const html = paint(client, screen);
    expect(html).toContain("Synthetic chair");
    expect(html).toContain(expected);
  }
  expect(fetch.mock.calls.map(([url]) => url)).toEqual(Array(2).fill("/api/v1/record-workspaces/skus/query"));
  expect(fetch.mock.calls.map(([, init]) => JSON.parse(String(init.body)).projection)).toEqual(["catalogue", undefined]);
  expect(client.getQueryCache().find({ queryKey: ["staff-image", "/api/v1/skus/chair/photo?size=thumb&v=v1"] })).toBeDefined();
  client.clear();
});
