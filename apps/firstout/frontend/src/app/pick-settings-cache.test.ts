import { QueryClientProvider, type QueryClient } from "@tanstack/react-query";
import { createElement, type ComponentType } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";

import { SettingsDraftsProvider } from "@/components/settings-drafts";
import { ApiError, type AppSettings, type PickDocument, type PickLine } from "@/lib/api";
import { pickDefaultsQuery, pickDetailQuery, pickPreviewQuery } from "@/lib/pick-queries";
import { referenceQueries } from "@/lib/queries";
import { createQueryClient } from "@/lib/query-client";
import PickDetailPage from "./picks/[id]/page";
import SettingsPage from "./settings/page";

vi.mock("next/navigation", () => ({
  useParams: () => ({ id: "pick-1" }),
  usePathname: () => "/",
  useRouter: () => ({ push() {} }),
  useSearchParams: () => new URLSearchParams("tab=company"),
}));
vi.mock("@/lib/auth", () => ({
  useAuth: () => ({ user: { permissions: ["stock.transfer", "settings.mutate"] } }),
}));

function paint(client: QueryClient, screen: ComponentType) {
  return renderToStaticMarkup(createElement(QueryClientProvider, { client },
    createElement(SettingsDraftsProvider, null, createElement(screen))));
}

const pickKey = pickDetailQuery("pick-1").queryKey;
const line = { sku_id: "component", sku_our_ref: "", sku_name: "Synthetic component", qty_needed: 1, allocations: [] as PickLine["allocations"] } as PickLine;
const pick = {
  id: "pick-1", pick_number: "PICK-EXAMPLE", kit_sku_id: "kit", sku_id: "kit", sku_our_ref: "", qty: 1, status: "draft", lines: [line],
} as PickDocument;
const settings: AppSettings = {
  legal_name: "Synthetic retailer", home_currency: "ZAR", address: "", vat_number: "", vat_rate: "0.15",
  financial_year_start_month: 3, vat_percent: "15", trading_name: null, cipc_number: null, bank_name: null, bank_account: null,
  bank_branch_code: null, payment_terms_days: 30, default_receive_location_id: null, default_till_location_id: null,
  max_till_discount_percent: null, po_approval_threshold_zar: null, session_ttl_hours: 8, till_hold_hours: 3,
  label_width_mm: 100, label_height_mm: 60, label_show_name: true, label_show_reference: true,
  label_show_barcode: true, label_show_logo: false, defaults_locked: false, warning: null, has_logo: false,
  always_prefer_warehouse: true, document_sequences: [], pick_priority: [],
};

describe("returning to pick and settings screens", () => {
  it("shows a cached pick and its lines before locations and allocation preview arrive", () => {
    const client = createQueryClient();
    client.setQueryData(pickKey, pick);
    const html = paint(client, PickDetailPage);
    expect(html).toContain("PICK-EXAMPLE");
    expect(html).toContain("Synthetic component");
    expect(html).toMatch(/<button[^>]*disabled=""[^>]*>Save allocations/);
    expect(html).toMatch(/<button[^>]*disabled=""[^>]*>Confirm pick/);
    client.clear();
  });

  it.each([401, 403, 503])("responds to a %i refreshing the saved pick defaults", async (status) => {
    const client = createQueryClient();
    client.setDefaultOptions({ queries: { retry: false, refetchOnMount: false, retryOnMount: false } });
    client.setQueryData(pickKey, pick);
    client.setQueryData(referenceQueries.locations.queryKey, []);
    const queryKey = pickDefaultsQuery("pick-1").queryKey;
    const preview = { lines: [] };
    client.setQueryData(queryKey, preview);
    const error = new ApiError(status, "Synthetic preview failure");
    await expect(client.fetchQuery({ queryKey, queryFn: async () => { throw error; } })).rejects.toBe(error);
    const html = paint(client, PickDetailPage);
    expect(html).toContain("Synthetic preview failure");
    expect(html).toContain("Try again");
    if (status === 503) {
      expect(html).toContain("PICK-EXAMPLE");
      expect(html).toMatch(/<button[^>]*disabled=""[^>]*>Confirm pick/);
      await client.fetchQuery({ queryKey, queryFn: async () => preview });
      const recovered = paint(client, PickDetailPage);
      expect(recovered).not.toContain("Synthetic preview failure");
      expect(recovered).not.toMatch(/<button[^>]*disabled=""[^>]*>Confirm pick/);
    } else {
      expect(html).not.toContain("PICK-EXAMPLE");
      expect(html).not.toContain("Synthetic component");
    }
    client.clear();
  });

  it("keeps a saved draft editable after the catalogue kit changes", async () => {
    const client = createQueryClient();
    client.setDefaultOptions({ queries: { retry: false, refetchOnMount: false } });
    // The creation preview reflects today's kit. The saved draft retains its original lines.
    await expect(client.fetchQuery({
      ...pickPreviewQuery("kit", 1),
      queryFn: async () => { throw new ApiError(400, "SKU is not a kit"); },
    })).rejects.toThrow("SKU is not a kit");
    client.setQueryData(pickKey, {
      ...pick,
      lines: [{ ...line, sku_id: "original-leg", qty_needed: 2, allocations: [
        { location_id: "wh", location_name: "Warehouse", qty: 2, on_hand: 7 },
      ] }],
    });
    client.setQueryData(referenceQueries.locations.queryKey, []);
    const html = paint(client, PickDetailPage);
    expect(html).toContain("original-leg");
    for (const action of ["Save allocations", "Confirm pick"]) {
      expect(html).toContain(`>${action}<`);
      expect(html).not.toMatch(new RegExp(`<button[^>]*disabled=""[^>]*>${action}<`));
    }
    client.clear();
  });

  it("allows allocating a non-kit pick from its own current document and locations", () => {
    const client = createQueryClient();
    client.setDefaultOptions({ queries: { refetchOnMount: false } });
    client.setQueryData(pickKey, { ...pick, kit_sku_id: null });
    client.setQueryData(referenceQueries.locations.queryKey, []);
    const html = paint(client, PickDetailPage);
    expect(html).toContain(">Save allocations<");
    expect(html).not.toMatch(/<button[^>]*disabled=""[^>]*>Save allocations/);
    client.clear();
  });

  it("shows settings fetched by the till on the first paint", async () => {
    const client = createQueryClient();
    const fetch = vi.fn(async () => Response.json(settings));
    vi.stubGlobal("fetch", fetch);
    try {
      await client.fetchQuery(referenceQueries.settings);
      expect(paint(client, SettingsPage)).toContain('value="Synthetic retailer"');
      expect(fetch).toHaveBeenCalledTimes(1);
    } finally {
      vi.unstubAllGlobals();
      client.clear();
    }
  });

  it.each([401, 403, 503])("responds visibly to a %i refreshing settings", async (status) => {
    const client = createQueryClient();
    client.setDefaultOptions({ queries: { retry: false, refetchOnMount: false, retryOnMount: false } });
    const queryKey = referenceQueries.settings.queryKey;
    client.setQueryData(queryKey, settings);
    const error = new ApiError(status, "Synthetic read failure");
    await expect(client.fetchQuery({ queryKey, queryFn: async () => { throw error; } })).rejects.toBe(error);
    const html = paint(client, SettingsPage);
    expect(html).toContain("Synthetic read failure");
    if (status === 503) {
      expect(html).toContain('value="Synthetic retailer"');
      expect(html).toContain("Try again");
    } else {
      expect(html).not.toContain("Synthetic retailer");
    }
    client.clear();
  });
});
