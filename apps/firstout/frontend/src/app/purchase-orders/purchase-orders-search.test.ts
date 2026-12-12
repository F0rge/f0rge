import { expect, it } from "vitest";

import { readWorkspaceQuery } from "@/lib/record-workspace";
import { NEEDS_SKUS, purchaseOrdersSearch } from "./purchase-orders-search";

const read = (search: string) => readWorkspaceQuery(new URLSearchParams(search), "-created_at", "purchase-orders");
const status = (value: string) => ({ field: "status", operator: "eq" as const, value });
const current = new URLSearchParams(
  `record=po-1&purchase-orders.q=oak&purchase-orders.page=2&purchase-orders.filters=${JSON.stringify([status("open"), NEEDS_SKUS])}`,
);

it("a status tile shows only that status, keeping the selected order", () => {
  const search = purchaseOrdersSearch(current, [status("landed")], { reset: true });
  expect(new URLSearchParams(search).get("record")).toBe("po-1");
  expect(read(search)).toMatchObject({ q: "", offset: 0, filters: [status("landed")] });
});

it("Needs SKUs adds to the current search and filters", () => {
  const search = purchaseOrdersSearch(current, [NEEDS_SKUS]);
  expect(read(search)).toMatchObject({ q: "oak", offset: 0, filters: [status("open"), NEEDS_SKUS] });
});

it("a created order is selected in the unfiltered list", () => {
  const search = purchaseOrdersSearch(current, [], { reset: true, record: "po-new" });
  expect(new URLSearchParams(search).get("record")).toBe("po-new");
  expect(read(search)).toMatchObject({ q: "", filters: [] });
});
