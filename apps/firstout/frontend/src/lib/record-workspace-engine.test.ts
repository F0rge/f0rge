import { describe, expect, it } from "vitest";
import type { WorkspaceFilter, WorkspaceQuery } from "./record-workspace-api";
import { applyWorkspaceQuery, mergeWorkspaceSearch, readWorkspaceQuery } from "./record-workspace";

interface Row {
  id: string;
  name: string | null;
  status?: string;
  amount?: number | string | null;
  on_hold?: boolean;
  created_at?: string | null;
}
const FIELDS = [
  { key: "name", type: "text" },
  { key: "status", type: "enum" },
  { key: "amount", type: "number" },
  { key: "on_hold", type: "boolean" },
  { key: "created_at", type: "date" },
];
const query = (patch: Partial<WorkspaceQuery> = {}): WorkspaceQuery => ({
  ...readWorkspaceQuery(new URLSearchParams(), "name"),
  ...patch,
});
const ids = (rows: readonly Row[], patch: Partial<WorkspaceQuery> = {}) =>
  applyWorkspaceQuery(rows, FIELDS, query(patch), (row) => row.id).items.map((row) => row.id);
const where = (...filters: WorkspaceFilter[]) => ({ filters });

describe("applyWorkspaceQuery: the API's filter_rows in the browser", () => {
  // Results come back in the default name order: d (""), c, a, b.
  const rows: Row[] = [
    { id: "c", name: "Oak Chair", status: "open", amount: "12.50", on_hold: false, created_at: "2026-11-30T22:30:00Z" },
    { id: "a", name: "oak table", status: "paid", amount: 3, on_hold: true, created_at: "2026-11-30" },
    { id: "b", name: "Pine bench", status: "OPEN", amount: null, on_hold: false, created_at: null },
    { id: "d", name: "", status: "", amount: 100, on_hold: false, created_at: "2026-12-01T09:00:00+02:00" },
  ];

  it("searches text and enum fields, case-folded, ignoring numbers", () => {
    expect(ids(rows, { q: "  OAK " })).toEqual(["c", "a"]);
    expect(ids(rows, { q: "open" })).toEqual(["c", "b"]);
    expect(ids(rows, { q: "100" })).toEqual([]);
  });

  it("never matches free text on id fields, which stay filterable and sortable", () => {
    const fields = [...FIELDS, { key: "id", type: "text" }, { key: "supplier_id", type: "enum" }];
    const people = [
      { id: "abc-1", name: "Oak", supplier_id: "sup-9" },
      { id: "abc-2", name: "Ash", supplier_id: "sup-8" },
    ];
    const run = (patch: Partial<WorkspaceQuery>) =>
      applyWorkspaceQuery(people, fields, query(patch), (row) => row.id).items.map((row) => row.id);
    expect(run({ q: "abc" })).toEqual([]);
    expect(run({ q: "sup-9" })).toEqual([]);
    expect(run({ q: "oak" })).toEqual(["abc-1"]);
    expect(run(where({ field: "supplier_id", operator: "eq", value: "sup-9" }))).toEqual(["abc-1"]);
    expect(run({ sort: { field: "supplier_id", direction: "asc" } })).toEqual(["abc-2", "abc-1"]);
  });

  it("matches enums case-folded and contains on text", () => {
    expect(ids(rows, where({ field: "status", operator: "eq", value: "open" }))).toEqual(["c", "b"]);
    expect(ids(rows, where({ field: "name", operator: "contains", value: "TAB" }))).toEqual(["a"]);
  });

  it("lets an empty value match only ne, empty and not_empty", () => {
    expect(ids(rows, where({ field: "amount", operator: "ne", value: 3 }))).toEqual(["d", "c", "b"]);
    expect(ids(rows, where({ field: "amount", operator: "lt", value: 1000 }))).toEqual(["d", "c", "a"]);
    expect(ids(rows, where({ field: "amount", operator: "empty", value: null }))).toEqual(["b"]);
    expect(ids(rows, where({ field: "status", operator: "empty", value: null }))).toEqual(["d"]);
    expect(ids(rows, where({ field: "name", operator: "not_empty", value: null }))).toEqual(["c", "a", "b"]);
  });

  it("compares decimal strings as numbers", () => {
    expect(ids(rows, where({ field: "amount", operator: "gt", value: 12 }))).toEqual(["d", "c"]);
    expect(ids(rows, where({ field: "amount", operator: "eq", value: 12.5 }))).toEqual(["c"]);
    expect(ids(rows, where({ field: "amount", operator: "lte", value: "12.50" }))).toEqual(["c", "a"]);
  });

  it("compares booleans", () => {
    expect(ids(rows, where({ field: "on_hold", operator: "eq", value: true }))).toEqual(["a"]);
    expect(ids(rows, where({ field: "on_hold", operator: "ne", value: "true" }))).toEqual(["d", "c", "b"]);
  });

  it("filters dates by the shop's day and sorts them by the full time", () => {
    // 22:30 UTC on the 30th is 00:30 on the 1st in Johannesburg.
    expect(ids(rows, where({ field: "created_at", operator: "eq", value: "2026-12-01" }))).toEqual(["d", "c"]);
    expect(ids(rows, where({ field: "created_at", operator: "lt", value: "2026-12-01" }))).toEqual(["a"]);
    expect(ids(rows, { sort: { field: "created_at", direction: "asc" } })).toEqual(["a", "c", "d", "b"]);
  });

  it("combines conditions with all or any", () => {
    const filters: WorkspaceFilter[] = [
      { field: "status", operator: "eq", value: "open" },
      { field: "on_hold", operator: "eq", value: true },
    ];
    expect(ids(rows, { filters, match: "all" })).toEqual([]);
    expect(ids(rows, { filters, match: "any" })).toEqual(["c", "a", "b"]);
  });

  it("sorts nulls last ascending and first descending, ties by id in both directions", () => {
    const tied: Row[] = [
      { id: "3", name: "same", amount: 1 },
      { id: "1", name: "same", amount: null },
      { id: "2", name: "same", amount: 1 },
      { id: "4", name: "other", amount: null },
    ];
    expect(ids(tied, { sort: { field: "amount", direction: "asc" } })).toEqual(["2", "3", "1", "4"]);
    expect(ids(tied, { sort: { field: "amount", direction: "desc" } })).toEqual(["1", "4", "2", "3"]);
    expect(ids(tied, { sort: { field: "name", direction: "desc" } })).toEqual(["1", "2", "3", "4"]);
  });

  it("sorts numbers numerically and text case-folded", () => {
    expect(ids(rows, { sort: { field: "amount", direction: "desc" } })).toEqual(["b", "d", "c", "a"]);
    expect(ids(rows, { sort: { field: "name", direction: "asc" } })).toEqual(["d", "c", "a", "b"]);
  });

  it("pages after filtering and sorting, with the total of every match", () => {
    const many = Array.from({ length: 30 }, (_, index) => ({ id: String(index).padStart(2, "0"), name: `n${index}` }));
    const page = applyWorkspaceQuery(many, FIELDS, query({ sort: { field: "name", direction: "asc" }, limit: 10, offset: 20 }), (row) => row.id);
    expect(page.total).toBe(30);
    expect(page.items).toHaveLength(10);
    expect(page.matching).toHaveLength(30);
  });

  it("reads a field through getValue", () => {
    const result = applyWorkspaceQuery(
      [{ id: "x", nested: { label: "Deep" } }],
      [{ key: "label", type: "text" }],
      query({ q: "deep", sort: { field: "label", direction: "asc" } }),
      (row) => row.id,
      (row, field) => (field === "label" ? row.nested.label : undefined),
    );
    expect(result.total).toBe(1);
  });

  it("rejects what the API rejects, with its messages", () => {
    const run = (patch: Partial<WorkspaceQuery>) => () => applyWorkspaceQuery(rows, FIELDS, query(patch), (row) => row.id);
    expect(run(where({ field: "colour", operator: "eq", value: "red" }))).toThrow("Unsupported filter field: colour");
    expect(run(where({ field: "name", operator: "gt", value: "a" }))).toThrow("Ranges require a number or date field");
    expect(run(where({ field: "amount", operator: "contains", value: 1 }))).toThrow("Contains requires a text field");
    expect(run(where({ field: "amount", operator: "eq", value: null }))).toThrow("A filter value is required");
    expect(run(where({ field: "amount", operator: "eq", value: "lots" }))).toThrow("Invalid number filter value");
    expect(run(where({ field: "on_hold", operator: "eq", value: "maybe" }))).toThrow("Invalid boolean filter value");
    expect(run(where({ field: "created_at", operator: "eq", value: "30/11/2026" }))).toThrow("Invalid date filter value");
    expect(run({ sort: { field: "colour", direction: "asc" } })).toThrow("Unsupported sort field: colour");
  });
});

describe("prefixed workspace URLs", () => {
  it("reads and writes one table's keys, keeping every other parameter", () => {
    const current = new URLSearchParams("section=sales&tab=2&sku=0123456789abcdef0123456789abcdef&skuView=full&new=1&record=r1&q=other&lines.q=keep");
    const orders = { ...readWorkspaceQuery(current, "-created_at", "orders"), q: "oak", offset: 50 };
    const next = new URLSearchParams(mergeWorkspaceSearch(current, orders, "orders"));
    expect(Object.fromEntries(next)).toMatchObject({
      section: "sales", tab: "2", sku: "0123456789abcdef0123456789abcdef", skuView: "full",
      new: "1", record: "r1", q: "other", "lines.q": "keep",
      "orders.q": "oak", "orders.sort": "created_at", "orders.direction": "desc",
      "orders.size": "25", "orders.page": "3",
    });
    expect(readWorkspaceQuery(next, "-created_at", "orders")).toEqual(orders);
    expect(readWorkspaceQuery(next, "name").q).toBe("other");
  });

  it("replaces a table's old keys, including the legacy archived flag", () => {
    const current = new URLSearchParams("archived=true&filters=%5B%5D&page=4&record=r1&tab=x");
    const next = new URLSearchParams(mergeWorkspaceSearch(current, readWorkspaceQuery(new URLSearchParams()), "", null));
    expect(next.has("archived")).toBe(false);
    expect(next.has("filters")).toBe(false);
    expect(next.has("record")).toBe(false);
    expect(next.get("page")).toBe("1");
    expect(next.get("tab")).toBe("x");
    expect(new URLSearchParams(mergeWorkspaceSearch(current, readWorkspaceQuery(current), "", "r2")).get("record")).toBe("r2");
  });
});
