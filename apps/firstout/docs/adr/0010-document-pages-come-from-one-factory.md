---
status: accepted
date: 2026-12-18
decided-by: Leo (one declared way to build a document's page, as ADR 0008 did for tables)
---

# Document pages come from one factory

Invoices, bills, purchase orders and sales orders each had a page of their own for one document. Every page loaded its document, kept its skeleton and "not found" state, wrote a saved result into the cache and reloaded what it touched, in its own copy of the same code; invoices, bills and purchase orders also each kept a busy flag and an error notice, and invoices and bills a success notice. The copies could drift, and the rules in them are easy to get wrong: a write must wait for a current read, a saved result must not be undone by a load that started before it, and a refresh the API denies must not lose what someone was typing.

- **One factory.** A document's `[id]` page is declared once, at module level, with `createDocumentPage<T, R>(definition)` (`frontend/src/components/document-page/document-page.tsx`). It owns loading, the skeleton, the missing state, the page's notices, and writes (`run`, `save`, `current`, `latest`). The page component gets a loaded document and draws it. It stays mounted, drawing nothing, while a refresh is denied (401 or 403), so half-typed notes, lines and dialogs are still there when access returns. How to declare one: [Document pages](../focused-explorer.md#document-pages).
- **Parts, not a layout.** What the documents draw alike is a set of parts beside the factory: heading, skeleton, plain table, standing notices, summary rows, the PDF field and the "Create a SKU" dialog. A page composes them in its own order. The factory does not take a list of sections, because the order, wording and conditions of each document's sections are its content.
- **Two compose pages share their state.** A quote and a new tax invoice both edit a cart that the server prices (ADR 0001), so `useSaleDraft` holds that state once.
- **`useDocumentAction` runs most saves** on these pages, their lists and their forms: busy while it runs, the failure in the page's notice, or thrown on to the confirmation dialog that asked. These keep their own handling, because a dialog holds the busy state and the error, or the save has rules of its own: the four sales order writes, discarding and paying a bill, marking sent, accepting, cancelling, deleting and duplicating a quote in its editor, storefront handoffs, refunds and creating picks on the orders list, saving a new supplier while reading a proforma, and creating a purchase order in the composer.

## What stays outside, and why

- **The quote page is not a `createDocumentPage`.** It is an editor: it starts without an id, becomes the saved quote in place, and never seeds its form from a cached copy. It uses the parts and `useSaleDraft`.
- **The sales order page uses the factory for its reads only.** It takes 6 of the 14 page props (the document, its visibility, locations, the user, `store` and `refresh`) and none of the write handling, since each of its writes happens in an `ActionModal`. It is declared this way so all four document pages load and fail alike, not because it saves much there.
- **Proformas have no document page.** They open in the list's details pane. "Read a proforma" is a one-way form that ends in a purchase order; it uses the parts.
- **Bill, purchase order and proforma forms keep their own state.** A bill line has an account and its own VAT choice, a purchase order line has a supplier code and a factory amount, a proforma line has a match to confirm. Only single fields and the SKU dialog are the same.
- **Differences with a business reason stay in the page**: VAT columns and totals, deposits, landed cost, approval and voiding, cost masking, what an imported document may show, and which buttons each permission gives.
- **Skeletons keep their own columns.** Some list fewer columns than the loaded table; changing that would change the screen.

## Considered options

- **One configurable page for all six types** (sections, totals and actions as data). Rejected: the documents share a shape, not content (2.6% repeated text across the frontend), and the configuration would be as long as the pages and harder to read.
- **`useMutation` for the writes.** Not now: a mutation pauses while the browser is offline, where these pages show the failure at once.

## Consequences

- A new document type starts from `createDocumentPage`. A new plain table inside a document uses `DocumentTable`; a list that someone searches or pages through is still a data table (ADR 0008).
- While a refresh is denied, the last document stays in the page's memory. A page must return null after its hooks when `visible` is false, and gate any query built from the document on it, so nothing of the document reaches the screen or a request.
