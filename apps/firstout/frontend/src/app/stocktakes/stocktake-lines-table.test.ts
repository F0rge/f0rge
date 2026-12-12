import { QueryClientProvider } from "@tanstack/react-query";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, it, vi } from "vitest";

import type { StocktakeLine } from "@/lib/api";
import { createQueryClient } from "@/lib/query-client";
import { StocktakeLinesTable, stocktakeLineValue } from "./stocktake-lines-table";

const search = vi.hoisted(() => ({ value: "" }));
vi.mock("next/navigation", () => ({
  usePathname: () => "/stocktakes",
  useRouter: () => ({ push() {}, replace() {} }),
  useSearchParams: () => new URLSearchParams(search.value),
}));
vi.mock("@/lib/auth", () => ({
  useAuth: () => ({ loading: false, user: { id: "u", role: "owner", team: { id: "t" }, permissions: [] } }),
}));

const line = (id: string, expected: number, counted: number | null, category: string | null = "Sofas") => ({
  id, sku_id: `sku-${id}`, our_ref: `REF-${id}`, our_barcode: `BC-${id}`, name: `Item ${id}`, category,
  expected_qty: expected, counted_qty: counted, variance: counted === null ? null : counted - expected,
}) as StocktakeLine;
const lines = [line("a", 2, null), line("b", 2, 2, "  "), line("c", 2, 1)];

it("derives the Show state and a blank category from the saved count", () => {
  expect(lines.map((entry) => stocktakeLineValue(entry, "count_state"))).toEqual(["uncounted", "matched", "variance"]);
  expect(stocktakeLineValue(lines[1], "category")).toBeNull();
  expect(stocktakeLineValue(lines[0], "our_ref")).toBe("REF-a");
});

function render(query: string, drafts: Record<string, number | ""> = {}) {
  search.value = query;
  return renderToStaticMarkup(createElement(QueryClientProvider, { client: createQueryClient() }, createElement(StocktakeLinesTable, {
    rows: lines,
    context: {
      drafts, skuIds: lines.map((entry) => entry.sku_id),
      categories: [{ value: "Sofas", label: "Sofas" }],
      canMutate: true, busy: false, onDraftChange() {}, onCountedBlur() {},
    },
  })));
}

it("filters by the Show quick filter under its own URL prefix and keeps the count inputs", () => {
  const html = render(`count.filters=${encodeURIComponent(JSON.stringify([{ field: "count_state", operator: "eq", value: "variance" }]))}`, { c: 1 });
  expect(html).toContain("REF-c");
  expect(html).not.toContain("REF-a");
  expect(html).not.toContain("REF-b");
  expect(html).toContain('id="stocktake-counted-c"');
  // The variance column reads the draft being typed.
  expect(html).toMatch(/font-weight:600">-1<\/span>/);
});

it("shows every line without a filter, the draft variance included", () => {
  const html = render("", { a: 3, b: 2, c: 1 });
  for (const ref of ["REF-a", "REF-b", "REF-c"]) expect(html).toContain(ref);
  expect(html).toMatch(/font-weight:600">\+1<\/span>/);
});
