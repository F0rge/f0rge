---
status: accepted
date: 2026-12-12
decided-by: Leo (one factory for every data table, except tables of a few rows or in a panel or modal)
---

# Data tables come from one factory

Each list page built its own table: its own search box and status dropdown, Carbon `Pagination`, mostly over the list endpoint's `limit`/`offset`, and its own idea of what could be filtered, sorted or kept in the URL. The `RecordWorkspace` directories already did all of that one way. Every data table now does it that way too.

- **One factory.** A data table is declared once, at module level, with `createWorkspaceTable<T, C>(definition)` (`frontend/src/components/record-workspace/workspace-table.tsx`) and drawn by `WorkspaceGrid`, the grid `RecordWorkspace` uses: search, quick and advanced filters with chips, sortable headers, the count heading, loading, empty and error states, optional selection, and paging at 10, 25, 50 or 100 rows. How to declare one: [Data tables](../focused-explorer.md#data-tables).
- **What counts as a data table.** A list someone browses, searches or pages through on its own page or tab: document lists, logs, archive tabs, work queues, the completed stocktake and adjustment histories, and the detail lines of a report. A table stays plain when it usually shows only a few rows, or sits in a sidebar, panel or modal, where filters would crowd what it shows. Applied to today's pages, that leaves plain: the home dashboard tables, commission, sales staff, categories, materials, VAT201 and books periods, profile, MCP tokens, staff invitations, held sales, the bank rules, location bins, ledger category posting and journal import preview modals, the import column map and errors, the purchase-order composer's review lines and an adjustment's own lines, a document's own lines, payments, history, addresses and contacts, workspace details panes, the SKU panel (stock, cost audit, kit components), the customer and supplier history panes, and financial statements and summaries (P&L, balance sheet, trial balance, cash summary, sales VAT summary, age buckets, category criticality).
- **Server source** when the list lives in the database and grows with the business: a read-only record-workspace resource (`POST /record-workspaces/{resource}/query`) filters, sorts and pages on the API, returning the rows the list endpoint returns to that viewer, cost masking included. Document lists (sales orders, laybys, returns, credit notes, purchase orders, journals) filter on the light index (`record_workspace_index.py`) and load full rows for the page with the service's `list_by_ids`. Lists that are already per-viewer SQL projections (audit events, stock by bin, sales and purchase history, supplier prices) go through `REPORTS` (`record_workspace.py`), which calls the endpoint's own service.
- **Rows source** when the page already holds every row for its own reasons: a report response, a stocktake's count lines, a bank import, the reorder list. `applyWorkspaceQuery` (`lib/record-workspace.ts`), a port of the API's `filter_rows`, runs the same query in the browser.

## Considered options

- **Convert every table.** Rejected (Leo): on a table of a few rows, or one in a panel or modal, filters and paging are clutter.
- **Load the whole list endpoint and filter in the browser.** Rejected for database lists: the endpoints page at 100 rows at most, and these lists have no upper bound.
- **Push predicates and the sort into SQL now.** Deferred: the in-memory path is fast enough at today's sizes (below) and keeps one `filter_rows` behind every resource.

## Consequences

- **Ceiling.** A server query reads every candidate row of the business on each request (light-index columns, or the whole report list), then filters and sorts in Python before slicing the page. Measured on this change: under 0.7 s at 20,000 audit events and 11,000 history rows, history growing by about 0.06 ms a row. When a list nears that, move its predicates and sort into SQL at the service boundary (light index first, then the `REPORTS` services) without changing the query contract or the UI. A rows-source table whose page would have to load an unbounded list becomes a server resource instead.
- **URL keys are prefixed per table**, `?orders.q=`, `?orders.page=`, from the table's `id` or `urlPrefix`, so two tables share a page (`/history`, `/bank-reconciliation`, `/reports`) and the page's own parameters survive. `RecordWorkspace` directories keep their unprefixed keys. Links into a table come from `Table.search`, never hand-built keys.
- **Default page size is 25**, unless a table sets `defaultPageSize`. The list endpoints' `limit` no longer drives these pages.
- **Old bookmarks fall back to defaults.** A converted page ignores its old unprefixed keys: `/users?lifecycle=archived` now opens Team members on Active, since the key is `members.lifecycle`.
- A new server resource touches six places across backend and frontend (listed in [Data tables](../focused-explorer.md#data-tables)); a row model missing from the `WorkspaceRow` union makes that resource's query fail with a 500.
