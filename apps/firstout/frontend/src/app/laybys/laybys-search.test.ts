import { expect, it } from "vitest";

import { readWorkspaceQuery } from "@/lib/record-workspace";
import { DEFAULT_SORT, dueFilters, laybysSearch } from "./laybys-search";

const read = (search: string) => readWorkspaceQuery(new URLSearchParams(search), DEFAULT_SORT, "laybys");

it("turns ?customer= into the table's customer filter and keeps the rest of the URL", () => {
  const search = laybysSearch(
    new URLSearchParams("customer=c-1&new=1&laybys.q=sofa&laybys.page=3"),
    [{ field: "customer_id", operator: "eq", value: "c-1" }],
  );
  const params = new URLSearchParams(search);
  expect(params.get("customer")).toBeNull();
  expect(params.get("new")).toBe("1");
  const query = read(search);
  expect(query.q).toBe("sofa");
  expect(query.offset).toBe(0);
  expect(query.filters).toEqual([{ field: "customer_id", operator: "eq", value: "c-1" }]);
});

it("replaces the Active view with Overdue and keeps unrelated filters", () => {
  const active = laybysSearch(
    new URLSearchParams(`laybys.match=any&laybys.filters=${JSON.stringify([{ field: "location_id", operator: "eq", value: "l-1" }])}`),
    dueFilters(false, "2026-12-12"),
  );
  const overdue = read(laybysSearch(new URLSearchParams(active), dueFilters(true, "2026-12-12")));
  // Every condition must hold: "any" would mix open laybys with other locations.
  expect(overdue.match).toBe("all");
  expect(overdue.filters).toEqual([
    { field: "location_id", operator: "eq", value: "l-1" },
    { field: "status", operator: "eq", value: "open" },
    { field: "due_date", operator: "lt", value: "2026-12-12" },
  ]);
  expect(read(active).filters.at(-1)).toEqual({ field: "due_date", operator: "gte", value: "2026-12-12" });
});
