import { QueryClientProvider } from "@tanstack/react-query";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";

import { createQueryClient } from "@/lib/query-client";

import { createDocumentPage, type DocumentPageProps } from "./document-page";
import { DocumentTable, textFields } from "./document-parts";

vi.mock("next/navigation", () => ({ useParams: () => ({ id: "7" }), useRouter: () => ({ push() {} }) }));
vi.mock("@/lib/auth", () => ({ useAuth: () => ({ user: { id: "u" } }) }));

type Doc = { number: string };

describe("createDocumentPage", () => {
  const related = { pending: false };
  const Page = createDocumentPage<Doc>({
    queryKey: (id) => ["documents", id],
    load: async () => ({ number: "never" }),
    loadFailure: "Failed to load.",
    refreshes: [["documents"]],
    useRelated: () => related,
    Loading: () => "skeleton",
    Missing: ({ error }) => `missing: ${error}`,
    Page: ({ data, visible, current }: DocumentPageProps<Doc>) =>
      visible ? `${data.number} ${current ? "current" : "refreshing"}` : "(mounted)",
  });

  function paint(prepare: (client: ReturnType<typeof createQueryClient>) => void = () => {}, Screen = Page) {
    const client = createQueryClient();
    client.setDefaultOptions({ queries: { retry: false, retryOnMount: false } });
    prepare(client);
    return renderToStaticMarkup(createElement(QueryClientProvider, { client }, createElement(Screen)));
  }

  it("shows the skeleton without a document, and the kept copy while it refreshes", () => {
    expect(paint()).toBe("skeleton");
    expect(paint((client) => client.setQueryData(["documents", "7"], { number: "DOC-7" }))).toBe("DOC-7 refreshing");
  });

  it("keeps the skeleton over the mounted page while a related load is pending", () => {
    related.pending = true;
    expect(paint((client) => client.setQueryData(["documents", "7"], { number: "DOC-7" }))).toBe("skeleton(mounted)");
    related.pending = false;
  });

  it("with `top`, draws the one back button around the skeleton and around the page", () => {
    const Framed = createDocumentPage<Doc>({
      queryKey: (id) => ["documents", id], load: async () => ({ number: "never" }), loadFailure: "Failed.", refreshes: [],
      Loading: () => "skeleton", Missing: () => "missing",
      top: { back: { href: "/documents", label: "Back to documents" }, Heading: ({ data }) => `<${data.number}>` },
      Page: () => "page",
    });
    expect(paint(undefined, Framed)).toMatch(/<div style="align-self:flex-start"><button[^>]*>← Back to documents<\/button><\/div>skeleton/);
    expect(paint((client) => client.setQueryData(["documents", "7"], { number: "DOC-7" }), Framed))
      .toMatch(/<div><button[^>]*>← Back to documents<\/button>&lt;DOC-7&gt;<\/div>page/);
  });

  it("says why a document could not load", () => {
    const failed = (message: string) => paint((client) => {
      client.getQueryCache().build(client, { queryKey: ["documents", "7"] })
        .setState({ status: "error", error: new Error(message), fetchStatus: "idle" });
    });
    expect(failed("Invoice not found")).toBe("missing: Invoice not found");
    expect(failed("")).toBe("missing: Failed to load.");
  });
});

describe("DocumentTable", () => {
  const table = (rows: { id: string; qty: number }[]) => renderToStaticMarkup(createElement(DocumentTable<{ id: string; qty: number }>, {
    title: "Lines",
    rows,
    rowKey: (row) => row.id,
    empty: "Nothing yet.",
    columns: [{ header: "Line", cell: (row) => row.id }, false, { header: "Qty", cell: (row) => row.qty }],
  }));

  it("leaves out a falsy column and spans the empty row over the rest", () => {
    expect(table([]).match(/<th /g)).toHaveLength(2);
    expect(table([])).toMatch(/colSpan="2"[^>]*>Nothing yet\./i);
    expect(table([{ id: "a", qty: 0 }])).toMatch(/>a<\/td><td[^>]*>0<\/td>/);
  });
});

it("a text field reads its draft value and patches only its own key", () => {
  const patch = vi.fn();
  const field = textFields({ name: "Oak", notes: "", qty: 2 }, patch)("name");
  field.onChange({ target: { value: "Ash" } });
  expect(field.value).toBe("Oak");
  expect(patch).toHaveBeenCalledWith({ name: "Ash" });
});
