import { QueryClientProvider } from "@tanstack/react-query";
import { createElement, type ComponentType } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { createQueryClient } from "@/lib/query-client";
import { readWorkspaceQuery, workspaceIdentity } from "@/lib/record-workspace";
import { RecordWorkspace } from "./record-workspace";
import type { RecordWorkspaceAdapter } from "./types";
import { createWorkspaceTable } from "./workspace-table";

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
