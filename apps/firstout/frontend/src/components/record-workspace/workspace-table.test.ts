import { QueryClientProvider } from "@tanstack/react-query";
import { createElement, type ComponentType } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { createQueryClient } from "@/lib/query-client";
import { readWorkspaceQuery, replaceFilters, workspaceIdentity } from "@/lib/record-workspace";
import { RecordWorkspace } from "./record-workspace";
import type { RecordWorkspaceAdapter } from "./types";
import { createWorkspaceTable, type WorkspaceTableDefinition } from "./workspace-table";

const url = vi.hoisted(() => ({ search: "" }));
const user = vi.hoisted(() => ({
  id: "u", role: "owner", display_name: "Owner", team: { id: "t", name: "Team" }, permissions: [],
}));
vi.mock("next/navigation", () => ({
  usePathname: () => "/reports",
  useRouter: () => ({ push() {}, replace() {} }),
  useSearchParams: () => new URLSearchParams(url.search),
}));
vi.mock("@/lib/auth", () => ({ useAuth: () => ({ loading: false, user }) }));

function render<P extends object>(screen: ComponentType<P>, props: P, client = createQueryClient()) {
  return renderToStaticMarkup(createElement(QueryClientProvider, { client }, createElement(screen, props)));
}
const text = (html: string) => html.replace(/<[^>]+>/g, " ").replace(/\s+/g, " ");

interface Line { ref: string; name: string; qty: number; supplier: string | null }
const LinesTable = createWorkspaceTable<Line, { suppliers: string[] }>({
  id: "lines",
  title: "Order lines",
  plural: "lines",
  singular: "line",
  source: { kind: "rows" },
  defaultSort: "ref",
  getRowId: (row) => row.ref,
  getRowLabel: (row) => row.ref,
  empty: { title: "Nothing ordered", description: "Lines appear here once ordered." },
  fields: ({ suppliers }) => [
    { key: "ref", label: "Ref", type: "text" },
    { key: "name", label: "Name", type: "text" },
    { key: "qty", label: "Qty", type: "number" },
    { key: "supplier", label: "Supplier", type: "enum", quick: true, options: suppliers.map((name) => ({ value: name, label: name })) },
  ],
  columns: [
    { key: "ref", label: "Ref", sortable: true, render: (row) => row.ref },
    { key: "qty", label: "Qty", numeric: true, sortable: true, render: (row) => `${row.qty} pcs` },
    { key: "supplier", label: "Supplier", render: (row, { suppliers }) => `${row.supplier ?? "—"} of ${suppliers.length}` },
  ],
});
const lines: Line[] = [
  { ref: "L-1", name: "Oak", qty: 2, supplier: "Maker" },
  { ref: "L-2", name: "Pine", qty: 9, supplier: null },
  { ref: "L-3", name: "Ash", qty: 5, supplier: "Maker" },
];
const props = { context: { suppliers: ["Maker"] }, rows: lines };
/** A context-free table definition, to vary one option at a time. */
const base: WorkspaceTableDefinition<Line, undefined> = {
  id: "lines",
  title: "Lines",
  plural: "lines",
  singular: "line",
  source: { kind: "rows" },
  defaultSort: "ref",
  getRowId: (row) => row.ref,
  getRowLabel: (row) => row.ref,
  fields: [{ key: "ref", label: "Ref", type: "text" }, { key: "qty", label: "Qty", type: "number" }],
  columns: [{ key: "ref", label: "Ref", sortable: true, render: (row) => row.ref }],
};

describe("createWorkspaceTable with rows from the page", () => {
  beforeEach(() => { url.search = ""; });

  it("sorts, counts and pages the rows by its own prefixed URL keys", () => {
    url.search = "lines.sort=qty&lines.direction=desc&sort=name&section=sales";
    const html = render(LinesTable, props);
    expect(html).toMatch(/<th aria-sort="descending"[^>]*><button[^>]*>Qty/);
    expect(html).toMatch(/<th aria-sort="none"[^>]*><button[^>]*>Ref/);
    expect(text(html)).toContain("3 lines");
    expect(html).toMatch(/aria-live="polite">3 lines/);
    expect(text(html).indexOf("9 pcs")).toBeLessThan(text(html).indexOf("5 pcs"));
    expect(text(html).indexOf("5 pcs")).toBeLessThan(text(html).indexOf("2 pcs"));
    // Runtime context reaches renders and the quick filter's options.
    expect(text(html)).toContain("Maker of 1");
    expect(html).toContain('value="Maker">Maker</option>');
    expect(html).toMatch(/role="region" aria-label="Order lines list table" tabindex="0"/);
  });

  it("filters in the browser and offers Reset when nothing matches", () => {
    url.search = "lines.q=zzz";
    const html = text(render(LinesTable, props));
    expect(html).toContain("0 lines match your filters");
    expect(html).toContain("No lines found");
    expect(html).toContain("Reset filters");
  });

  it("uses the definition's empty wording when the list itself is empty", () => {
    const html = text(render(LinesTable, { ...props, rows: [] }));
    expect(html).toContain("Nothing ordered");
    expect(html).not.toContain("Reset filters");
  });

  it("uses the page's empty wording without rendering it after a failed load", () => {
    const empty = { title: "No statement imported yet", description: "Upload a CSV." };
    expect(text(render(LinesTable, { ...props, rows: [], empty }))).toContain(empty.title);
    const failed = text(render(LinesTable, { ...props, rows: [], empty, error: new Error("Offline") }));
    expect(failed).toContain("Offline");
    expect(failed).toContain("Retry");
    expect(failed).not.toContain(empty.title);
    expect(failed).not.toContain("Nothing ordered");
  });

  it("shows skeleton rows while loading and Retry after a failure", () => {
    const loading = render(LinesTable, { ...props, rows: undefined, loading: true });
    expect(loading).toContain("Loading lines…");
    expect(loading).toContain('<tr aria-hidden="true">');
    const failed = text(render(LinesTable, { ...props, rows: undefined, error: new Error("Offline") }));
    expect(failed).toContain("Could not load records");
    expect(failed).toContain("Offline");
    expect(failed).toContain("Retry");
  });

  it("shows an invalid URL query as the API's error instead of crashing", () => {
    url.search = `lines.filters=${encodeURIComponent(JSON.stringify([{ field: "qty", operator: "eq", value: "lots" }]))}`;
    expect(text(render(LinesTable, props))).toContain("Invalid number filter value");
  });

  it("sorts by the default when the URL names a field it cannot sort by", () => {
    url.search = "lines.sort=nope&lines.direction=desc";
    const html = render(LinesTable, props);
    expect(text(html)).not.toContain("Unsupported sort field");
    expect(html).toMatch(/<th aria-sort="ascending"[^>]*><button[^>]*>Ref/);
    expect(text(html).indexOf("L-1")).toBeLessThan(text(html).indexOf("L-3"));
  });

  it("labels every row checkbox and leaves unselectable rows disabled", () => {
    const html = render(LinesTable, {
      ...props,
      selection: { isSelectable: (row: Line) => row.supplier !== null, renderActions: () => "Order" },
    });
    expect(html).toContain('id="lines-select-page"');
    expect(html).toContain("Select L-1");
    expect(html).toMatch(/id="lines-select-L-2"[^>]*disabled=""|disabled=""[^>]*id="lines-select-L-2"/);
  });
});

describe("createWorkspaceTable options", () => {
  beforeEach(() => { url.search = ""; });

  it("opens rows from the first cell's button and a row click, and marks the active row", () => {
    const html = render(LinesTable, { ...props, activeId: "L-2", onRowOpen: () => {}, rowOpensDialog: true });
    // Keyboard: the first cell is a button; the active row's says so.
    expect(html).toMatch(/<td[^>]*><button type="button" class="[^"]*rowOpen[^"]*" aria-current="true" aria-haspopup="dialog">L-2<\/button>/);
    expect(html).toMatch(/<button type="button" class="[^"]*rowOpen[^"]*" aria-haspopup="dialog">L-1<\/button>/);
    expect(html).toMatch(/data-record-id="L-2" class="[^"]*active[^"]*openable/);
    expect(html).toMatch(/data-record-id="L-1" class="[^"]*openable/);
  });

  it("opens only the rows canOpenRow allows: no button, no row click on the others", () => {
    const html = render(LinesTable, { ...props, onRowOpen: () => {}, canOpenRow: (row: Line) => row.supplier !== null });
    expect(html).toMatch(/class="[^"]*rowOpen[^"]*">L-1<\/button>/);
    expect(html).not.toMatch(/rowOpen[^"]*">L-2</);
    expect(html).toMatch(/data-record-id="L-1" class="[^"]*openable/);
    expect(html).not.toMatch(/data-record-id="L-2" class=/);
  });

  it("drops the checkbox column when selection.enabled says so for this query", () => {
    const selection = (enabled: boolean) => ({ enabled: () => enabled, renderActions: () => "Raise POs" });
    expect(render(LinesTable, { ...props, selection: selection(true) })).toContain('id="lines-select-page"');
    const off = render(LinesTable, { ...props, selection: selection(false) });
    expect(off).not.toContain("lines-select-");
    expect(off).not.toContain("Raise POs");
  });

  it("highlights the active row without making rows open", () => {
    const html = render(LinesTable, { ...props, activeId: "L-3" });
    expect(html).toMatch(/data-record-id="L-3" class="[^"]*active/);
    expect(html).not.toMatch(/data-record-id="L-1" class=/);
    expect(html).not.toContain("rowOpen");
  });

  it("tells column renders whether the rows are current", () => {
    const Table = createWorkspaceTable<Line>({
      ...base, id: "state",
      columns: [{ key: "ref", label: "Ref", render: (row, _, { current }) => `${row.ref} ${current ? "live" : "stale"}` }],
    });
    expect(text(render(Table, { rows: lines }))).toContain("L-1 live");
    // Refetching rows the page still shows: actions must wait.
    expect(text(render(Table, { rows: lines, loading: true }))).toContain("L-1 stale");
  });

  it("starts on the definition's page size and keeps a valid one from the URL", () => {
    const many = Array.from({ length: 30 }, (_, index) => ({ ref: `L-${String(index).padStart(2, "0")}`, name: "Oak", qty: 1, supplier: null }));
    const Big = createWorkspaceTable<Line>({ ...base, id: "big", defaultPageSize: 100 });
    expect(render(Big, { rows: many })).toContain('data-record-id="L-29"');
    expect(render(createWorkspaceTable<Line>({ ...base, id: "small" }), { rows: many })).not.toContain('data-record-id="L-25"');
    url.search = "big.size=10";
    expect(render(Big, { rows: many })).not.toContain('data-record-id="L-10"');
    expect(() => createWorkspaceTable<Line>({ ...base, id: "odd", defaultPageSize: 30 as 25 })).toThrow(/one of 10, 25, 50, 100/);
  });

  it("labels a number quick filter per field", () => {
    const Table = createWorkspaceTable<Line>({
      ...base, id: "skus", fields: [
        { key: "ref", label: "Ref", type: "text" },
        { key: "qty", label: "Needs SKUs", type: "number", quick: true, allLabel: "All orders", quickLabels: { positive: "Needs SKUs", zero: "All SKUs matched" } },
      ],
    });
    url.search = `skus.filters=${JSON.stringify([{ field: "qty", operator: "gt", value: 0 }])}`;
    const html = render(Table, { rows: lines });
    expect(html).toContain('value="">All orders</option>');
    expect(html).toContain('value="positive" selected="">Needs SKUs</option>');
    expect(html).toContain('value="zero">All SKUs matched</option>');
  });
});

describe("Table.search: a table's query set from outside", () => {
  const status = (value: string) => ({ field: "status", operator: "eq" as const, value });
  const Orders = createWorkspaceTable<Line>({ ...base, id: "orders", defaultSort: "-ref" });
  const read = (search: string) => readWorkspaceQuery(new URLSearchParams(search), "-ref", "orders");
  const current = `record=po-1&new=1&orders.q=oak&orders.page=2&orders.match=any&orders.filters=${JSON.stringify([status("open"), { field: "location_id", operator: "eq", value: "l-1" }])}`;

  it("replaces the table's query, back on page one, keeping other parameters and ?record=", () => {
    const search = Orders.search(current, { q: "", match: "all", filters: [status("landed")] });
    const params = new URLSearchParams(search);
    expect(params.get("record")).toBe("po-1");
    expect(params.get("new")).toBe("1");
    expect(read(search)).toMatchObject({ q: "", offset: 0, match: "all", filters: [status("landed")] });
  });

  it("sets or drops ?record=", () => {
    expect(new URLSearchParams(Orders.search(current, { q: "", filters: [] }, "po-new")).get("record")).toBe("po-new");
    expect(new URLSearchParams(Orders.search(current, {}, null)).has("record")).toBe(false);
  });

  it("replaceFilters swaps conditions on the same fields and requires all of them", () => {
    const overdue = read(Orders.search(current, replaceFilters([status("overdue"), { field: "due", operator: "lt", value: "2026-12-12" }])));
    // "any" would mix the new view with the other location's rows.
    expect(overdue).toMatchObject({ q: "oak", offset: 0, match: "all" });
    expect(overdue.filters).toEqual([
      { field: "location_id", operator: "eq", value: "l-1" },
      status("overdue"),
      { field: "due", operator: "lt", value: "2026-12-12" },
    ]);
  });

  it("writes the definition's prefix and page size", () => {
    const Count = createWorkspaceTable<Line>({ ...base, urlPrefix: "count", defaultPageSize: 100 });
    const search = Count.search("count.page=3&count.filters=[]", { q: "L-7", filters: [] });
    expect(new URLSearchParams(search).get("count.size")).toBe("100");
    expect(readWorkspaceQuery(new URLSearchParams(search), "ref", "count")).toMatchObject({ q: "L-7", offset: 0, limit: 100 });
    expect(() => createWorkspaceTable<Line>({ ...base, urlPrefix: null }).search("", {})).toThrow();
  });
});

interface Customer { id: string; name: string; city: string }
const adapter: RecordWorkspaceAdapter<Customer> = {
  resource: "customers",
  title: "Customers",
  singular: "customer",
  breadcrumb: "Sales",
  description: "People who buy.",
  columns: [
    { key: "name", label: "Customer", sortable: true, render: (item) => item.name },
    { key: "city", label: "City", render: (item) => item.city },
  ],
  filters: [{ key: "name", label: "Name", type: "text" }],
  getTitle: (item) => item.name,
  getSubtitle: (item) => item.city,
};

describe("RecordWorkspace on the shared grid", () => {
  beforeEach(() => { url.search = "record=c2"; });

  it("keeps the identity column, active row and unprefixed URL", () => {
    const client = createQueryClient();
    const query = readWorkspaceQuery(new URLSearchParams(url.search));
    client.setQueryData(["record-workspace", workspaceIdentity(user as never), "customers", query, 0], {
      items: [{ id: "c1", name: "Ada Lovelace", city: "London" }, { id: "c2", name: "Grace Hopper", city: "Arlington" }],
      total: 2, counts: { active: 2, archived: 0 }, revisions: {}, selection_token: null,
      selection_count: 0, selection_ids: [], bulk_available: true,
    });
    const html = render(RecordWorkspace<Customer>, { adapter }, client);
    expect(text(html)).toContain("All customers");
    expect(html).toMatch(/aria-live="polite">2 customers/);
    expect(html).toMatch(/<th aria-sort="ascending"[^>]*><button[^>]*>Customer/);
    expect(html).toContain('data-record-id="c2"');
    expect(html).toMatch(/aria-current="true"[^>]*><span[^>]*aria-hidden="true">GH<\/span><span><strong>Grace Hopper<\/strong><small>Arlington<\/small>/);
    // No bulk actions: no checkbox column.
    expect(html).not.toContain("customers-select-page");
  });
});
