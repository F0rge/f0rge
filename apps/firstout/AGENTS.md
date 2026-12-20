> Canonical decisions: [`docs/adr/README.md`](../../docs/adr/README.md). Follow [P-005](../../docs/adr/governance.md#p-005) for review/automatic squash merging. A reviewed merge to `main` releases the affected Apps ([P-006](../../docs/adr/governance.md#p-006)). Legacy commands below remain inventory, not approved exceptions.

# Firstout — Agent Instructions

Firstout's own decisions are in [`docs/adr/`](docs/adr/) and its vocabulary in [`CONTEXT.md`](CONTEXT.md); they are canonical for this app alongside the repo-wide register.

Gauteng furniture retailer back office (stock, books, till). Sibling app next to Marrow. **Never** nest this under `apps/marrow/`. **Never** a new repo.

Use the repository [agent guide](../../docs/agents/README.md) and [shared protocol](../../docs/agents/protocol.md). From the repo root, run `node scripts/agents/agents.mjs route <repo-relative-path...>` for the primary and reviewers. The [manifest](../../docs/agents/manifest.json) owns routing, including model/migration, server-contract, test-harness and runtime-infrastructure exceptions.

## Existing UI — IBM Carbon (legacy inventory)

- **This app uses IBM Carbon (`@carbon/react`, `@carbon/styles`, `@carbon/icons-react`).**
- Do **not** import `@f0rge/ui`, `@f0rge/ui/forms`, or `@f0rge/ui/api`.
- Do **not** put Carbon in `libs/ui`. Do **not** run `add-ui-primitive` for Firstout.
- Preserve Firstout's current Carbon integration for maintenance. Marrow follows its [UI kit rules](../../docs/agents/rules/ui-kit.md). These legacy choices are not approved exceptions to the Primer ADR and do not authorize a migration.
- Superdesign: try the Superdesign plugin first for frontend/UI. If the CLI reports credits/quota/paywall/auth failure, skip the canvas, implement Carbon, and record that in the PR. Do not invent extra retries.

## Stack

- Backend: Rust, Actix Web 4, Diesel 2.3 (synchronous, r2d2), PostgreSQL 18. API prefix `/api/v1`. Layers `src/api` → `src/application` → `src/domain`, with `src/infrastructure` behind them: read [the Rust conventions](backend/docs/rust-conventions.md) first; decisions are in [ADR 0011](docs/adr/0011-rust-backend.md). Paths such as `domain/reorder.rs` below are under `backend/src/`.
- Frontend: Next.js App Router `output: 'standalone'`.
- Auth: Clerk sessions for staff and trade customers. Staff API requests require a verified active organisation and local membership; customer requests require an explicit approved portal-access binding.
- No Firstout domain in shared libs.

## Local ports (locked)

| Service | Port |
|---------|------|
| API | `:8003` |
| Frontend | `:3003` |
| Postgres | `:5433` |

Do not use Marrow `:8000/:3000`.

## Own database

The local Compose service still uses PostgreSQL 16 for existing development volumes. Release and integration checks use PostgreSQL 18. Use a separate PostgreSQL 18 database for production-parity checks.

```bash
cd apps/firstout && docker compose up -d postgres
```

`DATABASE_URL=postgresql://firstout:firstout@localhost:5433/firstout`

**Never** reuse Marrow `DATABASE_URL`, `ht-postgres`, Railway `pgvector`, Redis, or the photos bucket.

## Running

Run each command from the repository root. Start the API and frontend in separate terminals.

Use the following setup only for an empty, disposable development database. Verify the effective connection settings in the process environment and the backend's `.env` first. The runtime prefers `DIRECT_DATABASE_URL` over `DATABASE_URL`. A process-level `MIGRATION_DATABASE_URL` overrides the migration destination.

```bash
(cd apps/firstout && docker compose up -d postgres)
(cd apps/firstout/backend && cargo run --bin release -- --schema-only)
(cd apps/firstout/backend && PORT=8003 cargo run)
(cd apps/firstout/frontend && npm run dev)  # port 3003
```

Compose can reuse a PostgreSQL 16 volume. If Alembic initialized it, preserve it and select a separate empty database. Point the API and schema setup at that same database as its owner, including any direct or migration URL override. Only a full release can adopt an existing Alembic database. Follow the [database handoff guide](backend/db/README.md) for that operation. Local schema setup skips grants and the release receipt. Check `/api/v1/health` for liveness. Production readiness at `/api/v1/ready` requires the full release.

### Identity bootstrap and Clerk authentication

On startup, if the `users` table is empty the API seeds one team (`Firstout`) and one owner from env:

- `SEED_OWNER_EMAIL` (default `owner@example.com`)
- `SEED_OWNER_PASSWORD` (default `change-me-owner`)

`SEED_BOOT_FIXTURES` (default **false**) creates these role users if the email is missing, plus the disabled storefront system user and the Walk-in customer. Keep it false on the live service. Empty databases still run the owner bootstrap above. When the flag is true, the role users are idempotent and the owner is never replaced:

| Email | Role | Password env | Default |
|-------|------|--------------|---------|
| `till@example.com` | till | `SEED_TILL_PASSWORD` | `change-me-till` |
| `books@example.com` | books | `SEED_BOOKS_PASSWORD` | `change-me-books` |
| `warehouse@example.com` | warehouse | `SEED_WAREHOUSE_PASSWORD` | `change-me-warehouse` |
| `buyer@example.com` | buyer | `SEED_BUYER_PASSWORD` | `change-me-buyer` |

Staff sign in at `/clerk-login`; `/login`, `/forgot-password`, and `/reset-password` redirect there. The backend validates the Clerk bearer token, active organisation, local membership, and tenant host. Trade customers use `/trade/login` and their separately approved customer-access binding.

Local password login and reset endpoints remain compatibility routes that return a Clerk-directed error. Logout clears historical `firstout_session` cookies, while the frontend signs out of Clerk. Preserve existing password hashes, token rows, user IDs, grants, and migrations for import verification and recovery; seed passwords do not provide a local sign-in path. The stored `session_ttl_hours` setting is retained as legacy data and does not control Clerk sessions.

For local authentication, copy `apps/firstout/backend/.env.example` to `.env` and configure the Clerk test instance and frontend key. `CLERK_ENABLED=true`, an HTTPS `CLERK_ISSUER`, approved `CLERK_AUTHORIZED_PARTIES`, and an operator-activated `TENANT_ISOLATION_MODE=enforced` are required; disabled or incomplete configuration denies authentication. For activation or recovery, read [the multitenancy runbook](docs/multitenancy-deploy-runbook.md) and [Clerk-only cutover checks](docs/clerk-only-cutover.md); preserve the shared `FRONTEND_PROXY_SECRET`. Provider setup or an operator activation requires its own scoped approval.

### Permissions (F5)

Authorisation is a **permission catalog**, not role-tuple checks. `users.role` is a string slug matching `roles.slug`. Five built-in roles are **presets**. Owner is immutable (`is_system`, `is_owner_preset`); `has_permission` short-circuits for owner. Custom roles are named bundles (`POST /api/v1/roles`). Clerk establishes identity; the local permission catalog remains authoritative.

**Catalog** (`domain/permissions.rs`): `users.manage`, `settings.mutate`, `catalogue.mutate`, `po.raise`, `stock.receive`, `stock.transfer`, `stock.adjust`, `stock.cost.view`, `till.sell`, `till.discount`, `sales.returns`, `sales.refunds`, `sales.laybys`, `sales.quotes`, `sales.orders`, `sales.deliveries`, `sales.customers`, `sales.price_override`, `books.mutate`, `books.journals`.

| Preset | Keys |
|--------|------|
| **owner** | all catalog keys; cannot strip; cannot demote last owner |
| **buyer** | `catalogue.mutate`, `po.raise`, `stock.cost.view` |
| **warehouse** | `stock.receive`, `stock.transfer`, `stock.adjust`, `sales.returns`, `sales.quotes`, `sales.deliveries`, `till.discount` (no `stock.cost.view`, no `till.sell`). `sales.quotes` also allows mark-sent, accept, cancel, and hold stock. |
| **till** | `till.sell`, `till.discount`, `sales.returns`, `sales.laybys`, `sales.quotes`, `sales.orders`, `sales.deliveries`, `sales.customers` (no `stock.cost.view`) |
| **books** | `books.mutate`, `books.journals`, `sales.customers`, `stock.cost.view`, `sales.refunds` (no `till.sell`) |

`GET /auth/me` returns `role` plus `permissions: list[str]`. Missing `stock.cost.view` nulls inventory `unit_cost_zar`, SKU `last_landed_cost_zar` and transfer line `unit_cost_zar` (every Transfers response, the MCP actions that run those routes and the `transfers` workspace rows); journals with an Inventory line (other than supplier bills) are left out of `GET /journals`, `GET /journals/{id}` and its post and void routes (404), the journals report and CSV, the `journals` workspace, the MCP `journals_find` action and the MCP actions that run those routes (audit-log links to a journal carry only its id and are not filtered); account balances, the profit and loss, balance sheet and trial balance stay readable by any signed-in user as period totals; cost-audit is 403. Purchase-order line prices and landed cost, purchase-order landing-bill amounts, `fx_to_zar`, the commercial PO PDF and the stock valuation report stay readable by any signed-in user (Leo's decision, 2026-11-30). Every sale document prices through Sale line pricing (`domain/sale_line_pricing.rs`, [ADR 0001](docs/adr/0001-one-price-rule-for-sale-documents.md)). A new or changed line discount on any of them needs `till.discount`, capped by `max_till_discount_percent` unless the user has `users.manage` (409 otherwise); a unit price other than the resolved one needs `sales.price_override`, held only by the owner preset ([ADR 0002](docs/adr/0002-discount-and-price-override-authority.md)). The same key lets a user sell a quantity that breaks a SKU's sale quantity rule (see [S5 prices](#s5-prices), [ADR 0005](docs/adr/0005-sale-quantity-rule.md)).

Reads (list/get/PDF/reports) stay **any authenticated** unless noted. Mutate keys below replace the old owner\|warehouse\|… matrices.

### Removed: Nia, Canvas, lookbooks, storefront exceptions

Nia (the in-app assistant), Canvas (`/canvas`), lookbooks, and storefront-exception admin are removed. Do not rebuild them. There is no `nia.use` / `nia.admin`, no OpenRouter key, and no Jspreadsheet.

Staff storefront-product admin (`/product-groups`) is also removed. Medusa owns public merchandising, apart from the category and name the ops feed supplies. Keep the ops-commerce feed: `GET /api/v1/ops-commerce/v1/products` returns names, tax-inclusive prices and stock. With `OPS_COMMERCE_AUTO_PUBLISH_ENABLED` off it returns SKUs with `skus.storefront_published`; with it on it returns every photographed SKU whose category has a shop section that is not hidden (`skus.storefront_hidden`, the "Hide from shop" switch in the SKU's Shop section, `catalogue.mutate`), each with its `shop_category`. The shop section is `sku_categories.shop_category` on the SKU's top-level category (`skus.category_id`), set in Settings → Categories; it no longer depends on the category's name. `SHOP_CATEGORIES` in `domain/shop_categories.rs` is only the list of valid section slugs. With `include_sell_rules=true` each product also carries `sell_multiple` and `min_quantity`; the keys are absent otherwise, the same opt-in pattern as `include_swatch`. See `backend/docs/ops_commerce_availability.md`. `skus.storefront_published` and `product_groups` stay in the database: the feed filters on the flag while the setting is off and always groups variants by `product_groups`. `GET /api/v1/ops-commerce/v1/checkout-safety` stays and, once authorized, returns `checkout_allowed: true`. A missing or failing checkout-safety response pauses shop checkout.

### Playground seed (disposable local demos)

Env-gated, default **off**. When `SEED_PLAYGROUND=true`, startup creates a coherent demo path if it is not already present (markers: supplier `Playground Imports` / SKU `PG-TABLE`, then demo pack `PG-SOFA`, then sofa catalogue `VEL-SOFA-LONDON`, then BI pack `VEL-BI-V1`):

suppliers + SKUs (ZAR, VAT 15%) → proforma PDF → PO → transit → land → receive 2 at Kramerville → two-step transfer 1 table to Bedfordview (draft → dispatch → receive) → customer invoice (paid) + till cash sale of that table → USD FX bill + 3-line bank CSV (two matched, one unmatched). A later pack adds high-end sofa SKUs with Unsplash photos (local files under `backend/data/playground_photos/`), extra customers, a trade invoice, a sofa layby, and a Minotti ZAR bill.

**BI pack (`VEL-BI-V1`):** ~110 extra SKUs (sofas, dining, beds, outdoor, coffee/side tables, lighting, accessories, storage) with Unsplash/Pexels photos, 12 Gauteng-facing suppliers, 32 JHB/PTA retail+trade customers. **Every on-hand or sold unit is purchased first:** catalogue-only SKU create (no opening stock) → PO → on-water → land → receive at Kramerville → F2 transfer to Bedfordview before till/layby. Fast movers, dead stock (aged `location_stock.updated_at`), and overstocked high-value lines (~R100k+ at cost) are included so sales and stock reports have signal. Idempotent — existing DBs still get later packs on the next boot if their marker SKU is absent.

**Lead times:** Italy/EU factories 6–14 weeks (`lead_time_days` 49–90) vs local SA 2–5 weeks (14–28). `preferred_supplier_id` + `supplier_ref` set on every BI SKU; fast/normal get `reorder_min`. PO `ordered_at` is `received_at − lead_days` so a 12-week sofa is never received-and-sold the same week. Till/layby dates are after the Bedfordview receive.

**Backdate limits:** till/PO/transfer services stamp "now"; the pack then writes `tax_invoices.issue_date`, `payments.paid_on`, PO lead timestamps, transfer timestamps, and dead-stock `location_stock.updated_at`. Journals and stock-movement audit rows stay at seed-run time. Books `InvoiceCreate` does not move stock — BI books invoices are AR-only (no `sku_id`) so sales-by-SKU does not claim units still on hand. SKU sales signal comes from till + completed laybys.

**Demo access:** use Clerk test identities with verified links to the seeded users and memberships. Fixture passwords do not authenticate. Walk stock → proforma → PO → receive → transfer → till → books.

For a demo, start one API process with `SEED_BOOT_FIXTURES=true` and `SEED_PLAYGROUND=true`. Use a fresh database in a disposable, isolated PostgreSQL 18 instance, a restricted runtime role and dedicated empty file storage. Start from a clean process environment and a working directory without a `.env` file. The API reads missing settings from that file, even when the process environment is empty. Set `DATABASE_URL` explicitly to the disposable instance's loopback endpoint. Check for inherited libpq settings such as `PGHOSTADDR` and `PGSERVICE`, `DIRECT_DATABASE_URL` or query-string endpoint overrides, and bucket settings before launch. A loopback URL can reach a forwarded database. Keep both seed flags false on the live service.

## S2 locations

Endpoints: `GET/POST /api/v1/locations`, `PATCH /api/v1/locations/{id}`. Archive via `is_archived`; no DELETE.

| Action | Permission |
|--------|------------|
| List locations | any authenticated |
| Create / update / archive | `stock.receive` |

The Diesel baseline and startup defaults provide Kramerville (warehouse) and Bedfordview (showroom).

## F0 warehouse bins

Bins are children of a location (row × bay × level). Quantity lives on `bin_stock`; `location_stock.on_hand` is always the rollup. **Unit cost stays on `location_stock.unit_cost_zar`** (weighted average) — no per-bin cost.

Every location has a default **FLOOR** bin (`code=FLOOR`, `row_code=F`, `bay=1`, `level=1`). Seed and `LocationService.create` add it; migration `029_warehouse_bins` backfills existing locations and copies `location_stock.on_hand` onto that bin.

- **API:** `GET/POST /locations/{id}/bins`, `POST /locations/{id}/bins/grid` (idempotent; skip existing row/bay/level), `PATCH /locations/{id}/bins/{bin_id}` (`is_archived` / `is_default`). Scan payload is bin `code`. List includes archived. Mutate: `stock.receive`. Read: any authenticated role.
- **Grid codes:** `{row}-{bay:02d}-{level}` e.g. `A-01-1`.
- **Print / scan:** `printHtml` (blob URL + `window.open(url, "_blank")` — never `noopener`). Bin labels and catalogue SKU labels render JsBarcode CODE128 (`code` / `our_barcode`). Layby receipts use the same helper (no barcode). Receive/WMS type-or-scan matches bin `code` (case-insensitive).
- **Stock:** omitted `bin_id` / `from_bin_id` / `to_bin_id` uses the active default. Archived bins cannot receive. Cannot archive the default without assigning another first. Same-location bin-to-bin is out of v1.
- **Transfers:** optional `from_bin_id` / `to_bin_id` on each line; dest on-hand rises only on dest receive (F2).
- **Stocktake** stays location-scoped; variance applies to the default bin (no `stocktake_lines.bin_id`).

| Action | Permission |
|--------|------------|
| List bins | any authenticated |
| Create / grid / archive / set default | `stock.receive` |

## F2 two-step transfers

Internal stock move is a **document**, not a one-shot qty swap. Dest on-hand rises **only** on dest receive. In-app Transfer Note PDF (`GET /{id}/pdf`). **No email.**

Endpoints (authenticated staff): `GET/POST /api/v1/transfers`, `GET /transfers/{id}`, `POST /transfers/{id}/dispatch`, `GET /transfers/{id}/pdf`, `POST /transfers/{id}/receive`, `POST /transfers/{id}/cancel`.

Numbering: `TRF-0001`. Status: `draft` | `in_transit` | `received` | `cancelled`. Cancel is a status change (no DELETE).

- **Create draft** (`require_transfer` = `stock.transfer`): no stock movement. Same from/to → 400. Till cannot create or dispatch (403).
- **Dispatch:** draft → in_transit. Decrements **source** only (`apply_outgoing_qty`, bin or default). Does **not** increment dest. Captures dispatcher + timestamp and source `unit_cost_zar` on each line. Stocktake lock either end → 409. Over-qty / archived → 409.
- **Receive** (`require_transfer_receive` = `stock.transfer` or `till.sell`): v1 qty_received must equal qty_dispatched. Increments dest via `apply_incoming_qty` using the dispatch unit cost. Stamps receiver + `received_display_name`. Buyer/books → 403.
- **Cancel:** draft = `require_transfer`, no stock. in_transit = owner only, restock source. received = reject.

| Action | Permission |
|--------|------------|
| List / get / PDF | any authenticated (line `unit_cost_zar` needs `stock.cost.view`) |
| Create draft / dispatch | `stock.transfer` |
| Receive | `stock.transfer` or `till.sell` |
| Cancel draft | `stock.transfer` |
| Cancel in transit | `users.manage` |

Migration: `031_two_step_transfers`.

## Shop-floor qty patterns (A / B / C)

- **A carton_count**: same SKU ships in N cartons; qty is sellable units. Stock, till, PO qty, and books qty stay sellable. Packing sheet and invoice PDF may print a generated carton total when `carton_count > 1`.
- **B kit BOM**: virtual parent (`sku_bom_lines`); stock/pick are components. Till explodes the BOM: if **100% of every component** is at the posted showroom, consume there (F1). Otherwise `KitRequiresPickError` (HTTP 409, `detail.code` `kit_requires_pick`) unless a confirmed/picking/staged pick for the same kit×qty is posted (`pick_id` or `pick_ids` on the sale). The payload names each blocked kit (`sku_id`, `sku_code`, `sku_name`, location, `reason` `missing_parts` or `split_pick`). Invoice is one line at the parent price. A SKU is a kit if it has ≥1 BOM line. Parent has no `on_hand` write on till.
- **C inner pack**: supplier carton of N eaches — **not in this ticket** (PO line later).

## V2-S2 stocktakes

Endpoints (all under `/api/v1`, authenticated staff):

- **Stocktakes:** `GET/POST /stocktakes`, `GET /stocktakes/{id}`, `PATCH /stocktakes/{id}/lines/{line_id}` (`counted_qty` is required; send a nonnegative quantity to count or `null` to clear), `POST /stocktakes/{id}/lookup` (`{barcode}` exact `our_barcode`), `POST /stocktakes/{id}/complete`, `POST /stocktakes/{id}/cancel`. No pause endpoint.

Start snapshots SKUs at that location (`expected_qty` = on-hand or 0). Optional `category` is a case-insensitive exact match on `skus.category` and limits the sheet to that category (for example Sofas). `skus.category` always holds the name of the SKU's top-level managed category ([V2-S8](#v2-s8-sku-category-sub-category-materials-and-colour)); the start form lists active top-level categories with their SKU counts and sends the name. Omit it, or send a blank, to count every SKU. A category with no SKUs returns 409 `"No SKUs in that category"` and does not lock the location. Status `in_progress`. 409 `"Location is locked for stocktake"` if that location already has an in-progress stocktake, including when the open count is only one category. The lock is still the whole location.

**Location lock:** while `in_progress`, receive into the location, transfer from **or** to the location, and till sale at the location return 409 `"Location is locked for stocktake"`.

Complete only from `in_progress`. Lines with `counted_qty` set apply `delta = counted - expected` via stock movements (audit source `stocktake`); **uncounted lines are skipped** (on-hand unchanged). SKUs outside the category are not on the sheet, so their on-hand does not change. Then `completed` and unlock. Cancel only from `in_progress` → `cancelled`, no stock writes. No GL. The response includes `category` (`null` means all SKUs).

| Action | Permission |
|--------|------------|
| List / get stocktakes | any authenticated |
| Start, count, lookup, complete, cancel | `stock.receive` |

## V2-S3 stock adjustments

Endpoints (all under `/api/v1`, authenticated staff):

- **Adjustments:** `GET/POST /adjustments`, `GET /adjustments/{id}`, `POST /adjustments/{id}/lines` (`{sku_id, qty_delta, unit_cost_zar?}`), `PATCH /adjustments/{id}/lines/{line_id}`, `DELETE /adjustments/{id}/lines/{line_id}` (204), `POST /adjustments/{id}/complete`, `POST /adjustments/{id}/cancel`.

Draft at a location; complete applies on-hand and one balanced journal. Reasons: `opening`, `damage`, `theft`, `count_fix`, `write_off`. Status: `draft` | `completed` | `cancelled`.

**qty_delta** (service): never 0. `opening` must be > 0; `damage` / `theft` / `write_off` must be < 0; `count_fix` any non-zero.

**GL by sign** (always; CoA includes **3000 Opening balances / equity**):

- Increases: Dr `1300` Inventory, Cr `3000` Opening balances
- Decreases: Dr `5000` COGS, Cr `1300` Inventory
- Mixed: both pairs when each total > 0 (skip a pair if that total is 0)

Create and complete return 409 `"Location is locked for stocktake"` while a stocktake is in progress at that location. Archived location → conflict. Cancel from `draft` only; no stock, no GL. `unit_cost_zar` required on complete for increases when location cost is missing, and for decreases when location cost is missing (`"unit cost required"`). Audit source `adjustment`.

| Action | Permission |
|--------|------------|
| List / get adjustments | any authenticated |
| Create, lines, complete, cancel | `stock.receive` |

## V2-S4 CSV import

Endpoints (authenticated staff): `POST /api/v1/imports/preview`, `POST /api/v1/imports/commit`. Multipart: `inventory` CSV required, `soh` CSV optional, optional JSON strings `inventory_map` / `soh_map`. No GET. **`catalogue.mutate`** (`require_catalogue_mutate`). Warehouse-only SOH import is deferred.

Preview is in-memory (200 even with row errors; 400 only if a file is unreadable or empty). Commit re-parses the files; any row error → 400; otherwise one transaction: inventory then SOH.

**Inventory columns:** our_ref, name, category, retail_inc_vat required; barcode, cost_zar and sub_category optional. Category must name an existing active top-level category (case- and accent-insensitive) or the row errors `"Unknown category 'X'. Add it in Settings first."`; longer than 64 characters errors `"Category must be 64 characters or fewer"`. The import never creates a category. The optional sub-category column (headers `sub_category`, `sub category`, `sub-category`, `subcategory`) must name a child of the row's category (`"Unknown sub-category 'Y'. Add it in Settings first."`, same 64 limit). On update without that column, a sub-category that still fits the category stays; a changed category clears it. Preview and commit share the validation. Create-or-update by exact `our_ref`. Create uses `design = csv:{our_ref}`, `fabric = -`, `our_barcode = barcode or csv:{our_ref}`. Retail inc-VAT is stored as `retail_ex_vat` via `inc_to_ex`.

**SOH columns:** our_ref, location, qty required; unit_cost_zar optional. Location is an active case-insensitive name match. SKU must exist in the DB or in the same inventory file. **SET** on-hand to qty (not add). Increase needs a unit cost from the SOH column, inventory `cost_zar`, or existing location cost (`"unit cost required to increase stock"`). Audit source `import`. In-progress stocktake at that location → 409 `"Location is locked for stocktake"`.

| Action | Permission |
|--------|------------|
| Preview / commit CSV import | `catalogue.mutate` |

## V2-S8 SKU category, sub-category, materials and colour

Categories and materials are managed lists (migration `120_sku_catalogue_lists`, tables `sku_categories`, `materials`, `sku_materials`). **Nothing creates a category or material implicitly**: only the two list APIs below, the migration's backfill and new-tenant signup do. SKU create/update, CSV import, the PO line create-SKU path, document intake and the curated import all refuse or leave empty an unknown name. Seeds and fixtures create theirs first (tests use `tests/it/support/factories/catalogue.rs`).

- **Categories:** `GET /api/v1/categories?lifecycle=active|archived|all` (default `active`) returns the tree: top-level categories, each with `subcategories`, `sku_count` (non-archived SKUs), `shop_category`, and `sales_account` (`{code, name}` from `category_account_maps` by name; `null` when unmapped, which posts to the 4000/5000 fallback; a sub-category shows its parent's), plus `shop_sections` (valid slugs and labels). `POST /api/v1/categories` `{name, parent_id?, shop_category?}`, `PATCH /api/v1/categories/{id}` `{name?, is_archived?, shop_category?}`. No DELETE.
  - Two levels only: a sub-category cannot have children (409), and `parent_id` cannot change after create (409). Names are unique among active rows at the same level, case- and accent-insensitive (409).
  - `shop_category` only on top-level rows and only a known slug (the Settings screen stages a change with its consequence and sends it on Save), else a 422 field error on `shop_category` (`"Only a top-level category can have a shop section."` / `"Unknown shop section 'x'."`). Other refusals (duplicate name, in use, archived parent, move, posting name taken) are plain-message 409s. Changing it bumps `updated_at` on that category's SKUs so the feed revision moves.
  - Archive is refused while active SKUs use the category or sub-category (409 `"<n> active SKU(s) use this …"`). Archiving a top-level category also archives its sub-categories; restoring it does not restore them.
  - Renaming a top-level category rewrites `skus.category` for its SKUs (archived ones included) and the matching `category_account_maps` row in one transaction, without bumping SKU `updated_at`. 409 if another posting entry already has the new name.
- **Materials:** `GET /api/v1/materials?lifecycle=`, `POST /api/v1/materials` `{name, family}`, `PATCH /api/v1/materials/{id}` `{name?, family?, is_archived?}`. `family` is one of `fabric`, `leather`, `wood`, `stone`, `metal`, `glass`, `woven`, `other`. Names are unique among active rows, accent-insensitive ("Boucle" beside "Bouclé" is 409). Archiving is always allowed: SKUs keep an archived material, but it cannot be newly picked. `sku_count` counts SKUs carrying it as main or other material. Renaming a material rebuilds, in the same transaction, the finish label of every SKU in the team (archived included) whose main material it is and whose `fabric` still equals the label derived from the old name; hand-typed legacy labels are left alone, and SKU `updated_at` is not bumped (the feed sends neither). If a rebuilt label would duplicate another SKU's design and finish, the rename is refused with 409 `"Renaming to '<new>' would give SKUs the same design, colour and material: <REF-A> and <REF-B>. Change one of them first."` and nothing changes.
- **List permissions:** read any authenticated; create/change `catalogue.mutate`. Every list query also filters `team_id`, on top of RLS. New tenants get the default materials (`DEFAULT_MATERIALS` in `domain/catalogue_lists.rs`; the baseline migration holds its own frozen copy) and one top-level category per `CATEGORY_MAPS` name.
- **SKU fields** (`SkuCreate`, `SkuUpdate`, `SkuResponse`): `category_id`, `subcategory_id` (must be a child of `category_id`; the database enforces it, so set or clear both in one flush), `colour_name` (max 64, blank = null), `main_material_id`, `other_material_ids` (ordered, max 20; on update the full new list). Responses add the names: `category`, `subcategory`, `main_material` and `other_materials` (`{id, name, family, is_archived}`). Changing category clears a sub-category that no longer fits. Archived categories and materials already on a SKU stay, and other edits still save.
- **`skus.category` stays** as a read model and always equals the top-level category's name, so ledger posting, reports, stocktakes and `GET /skus?category=` (case-insensitive exact match) keep reading the string.
- **`skus.fabric` stays** (not null) as a derived finish label. On create, on any update whose `colour_name` or `main_material_id` differs from the stored value, and on any update that sends `fabric`, it becomes `"{colour_name} {main material name}"` trimmed when either exists, else the sent `fabric`, else `-`. It keeps the `(design, fabric)` unique, purchase order documents, document-intake matching and history working. Resending an unchanged colour or material (including `colour_name: null` on a SKU without one) leaves a backfilled free-text label alone. A material rename rebuilds derived labels (above). The 409 for a duplicate reads `"Another SKU already has this design, colour and material."` The PO PDF and packing sheet label the value `Finish:` and hide `-`.
- **Deprecated inputs** kept for existing API clients and MCP tools: `category` (a name, resolved case- and accent-insensitively to an active top-level category, as are CSV and document-intake names; unknown → 422 `"Unknown category 'X'. Add it in Settings first."`; disagreeing with `category_id` → 422) and `fabric` (used only while the SKU has neither colour name nor main material). The Firstout UI sends only `category_id` and never `fabric`.
- **Field errors** on these rules are 422 in FastAPI's own shape (`detail[].loc = ["body", "<field>"]`, every failure of one request together), so the UI maps them like schema errors.
- **Backfill (migration 120)**: one top-level category per distinct Postgres `lower(btrim(category))` over `skus` and `category_account_maps` (the key the unique index and the old feed use). The spelling kept prefers SKU spellings over map-only ones, then the most active SKUs, then the most SKUs, then byte order; `skus.category` is rewritten to it. Shop section from `SHOP_CATEGORIES` by that key. Main material came from the first of `fabric`, `design`, `name` that names a default material, and colour name from `fabric` with that material word removed, both conservatively: a text naming two materials, a material word next to `faux`, `pu`, `vegan`, `look`, `effect` and similar (no material at all), a colour-capable material followed by a colour word ("Ash Grey": read as a colour), a placeholder fabric, or leftover words that are not colour words or modifiers gave null. Expect SKUs with an empty colour name or main material.
- **Startup re-link** (`sku_classification.relink_sku_categories`, run per team at startup (`application/startup.rs`) after `ensure_category_chart()`): repairs SKUs an older image wrote after migration 120. A SKU whose `skus.category` text matches a top-level category (`lower(btrim())`, active before archived) but whose `category_id` is null or different is re-linked, its text set to the category's spelling, and a sub-category that no longer fits cleared; blank text with a link set clears the link. Text matching no category keeps its wording but loses any stale link (category and sub-category cleared), so it posts through the fallback and is off the shop; nothing is created, and the names are logged as a warning (up to 20). Text that differs from its linked category only by accents is left alone. Idempotent; with nothing to fix it is one query. Repaired rows get a new `updated_at`, so the feed revision moves. The read-only operator check is in [`docs/sku-flow.md`](docs/sku-flow.md#release-order).
- **Prices:** the customer's `price_classification` selects stockist, wholesale, decorator, or retail ex VAT (S5). Retail is shown including VAT.

## V2-S9 till

- **Line discount:** optional `discount_percent` (0–100, default 0) per sale line; discounted unit price stored on the invoice line.
- **Tender:** `cash` | `card` | `deposit` — deposit records tender on `payments` only (Dr 1100 / Cr 1200, same as cash/card); no PSP, no 2300 (laybys own deposits).
- **VAT:** 15% on discounted ex-VAT subtotal (unchanged).
- **Returns:** process return is UI-only in S9; backend returns API unchanged (V2-S5).
- **Camera scan:** HTTPS (Railway) or localhost; type-in fallback if camera is denied.

## V2-S10 customers CRM

Endpoints (all under `/api/v1`, authenticated staff):

- **Customers:** `GET/POST /customers`, `GET /customers/{id}`, `PATCH /customers/{id}`.

Extends the existing `customers` table (no second customer entity). Books invoices, repeating invoices, and laybys use `GET/POST /customers`. There is no `/contacts` API or Books Contacts page.

**Columns:** `customer_type` (`retail` | `trade`, default `retail`), `price_tier` (default `standard`), `phone` (nullable), `credit_limit` (nullable Numeric 14,2), `on_hold` (bool, default false), `on_hold_reason` (nullable, 512).

**Aggregates** (computed, never stored overdue bit): `open_invoices_count`, `open_invoices_zar`, `overdue_invoices_count`, `overdue_invoices_zar`, `last_purchase_date` (`max(tax_invoices.issue_date)`), `active_laybys_count`, `active_laybys_zar`. Open = positive invoice `balance` (after payments and credit notes, [ADR 0007](docs/adr/0007-credit-notes-settle-the-invoice-balance.md)); invoices in credit are skipped, never netted against others. Overdue when open balance and (`due_date` passed, or legacy null `due_date` with `issue_date + 30`). New invoices snapshot `due_date` from customer `payment_terms_days` else team default (30). Customer `payment_terms_days` patchable on profile fields. Aged AR differs on purpose: it also lists invoices in credit (see S7 Reports).

**List filters** (AND): `GET /customers?overdue=&active_layby=&on_hold=` — `overdue` = `overdue_invoices_count > 0`, `active_layby` = `active_laybys_count > 0`.

**Till / books credit gate:** named customer `on_hold`, or `credit_limit` set and `open_invoices_zar + sale/invoice total_inc_vat > credit_limit` → 409 `{"code": "customer_credit_blocked", "message": "Customer is on hold" | "Customer exceeds credit limit"}` on till sales and books invoice create. Walk-in is skipped. Override keys on till (and books invoice create): `credit_override` + non-empty `credit_override_reason`. Override allowed only with `users.manage` OR `po.raise` (403 otherwise; 400 if override without reason). Audit on the invoice `books_events` CREATED row: `note` = `credit override: {reason}` (no new books action enum).

| Action | Permission |
|--------|------------|
| List / get customers | any authenticated |
| Create customers; PATCH name/phone/type/tier | `sales.customers` |
| PATCH `credit_limit` / `on_hold` / `on_hold_reason` | `users.manage` OR `po.raise` (till with only `sales.customers` → 403) |
| Till / invoice credit override | `users.manage` OR `po.raise` |

Migrations: `017_v2_s10_customers_crm`, `034_customer_credit`.

## V2-S13 SKU supplier prices

Extends `skus` (no second table). Columns: nullable `preferred_supplier_id` (FK `suppliers.id`, `ON DELETE SET NULL`), nullable `lead_time_days`. `supplier_ref` already exists — PATCH via `SkuUpdate` (set or clear with `null`).

`last_landed_cost_zar` is **computed** on read from the latest `unit_cost_audit` row for that SKU where `source` is `land` or `receive` only (opening, correction, import, etc. do not count). `SkuResponse` also includes `preferred_supplier_name` (lookup).

`PATCH /api/v1/skus/{id}` fields: identity (`our_ref`, `our_barcode`, `name`, `design`), the classification fields ([V2-S8](#v2-s8-sku-category-sub-category-materials-and-colour)), `preferred_supplier_id`, `lead_time_days`, `supplier_ref`, `reorder_min`, `order_up_to`, `do_not_reorder` ([V2-S12](#v2-s12-reorder)), `sell_multiple`, `min_sell_qty` ([S5](#s5-prices)), plus price fields. Duplicate `our_ref` / `our_barcode` / design + finish → 409. Unknown `preferred_supplier_id` → 404 `"Supplier not found"`. Null clears nullable fields via `model_fields_set`. Identity uniqueness checks pass `exclude_id` so unchanged values are not treated as collisions.

| Action | Permission |
|--------|------------|
| List / get SKUs (incl. supplier fields) | any authenticated (`last_landed_cost_zar` needs `stock.cost.view`) |
| PATCH supplier / lead time / supplier_ref | `catalogue.mutate` |
| Get supplier price rows | any authenticated (prices need `stock.cost.view`) |
| Replace supplier price rows | `catalogue.mutate` (prices also need `stock.cost.view`) |

**Supplier price rows** (`sku_supplier_prices`): `GET /api/v1/skus/{id}/supplier-prices` lists them, preferred supplier first, then by name. `PUT /api/v1/skus/{id}/supplier-prices` `{"rows": [{supplier_id, supplier_sku?, latest_price?, fixed_price?, min_order_qty?, pack_multiple?}]}` replaces all rows (max 50; rows not listed are deleted, listed rows update in place) and returns the new list. Rows carry `supplier_name`, `supplier_is_archived`, `is_preferred` and `updated_at`. `min_order_qty` and `pack_multiple` (≥ 1, nullable) drive reorder rounding ([V2-S12](#v2-s12-reorder)). Prices are null without `stock.cost.view`; such a caller may still change `supplier_sku` and the quantities, but sending a non-null price or dropping a priced row is 403 `"Changing supplier prices needs stock.cost.view"`. Duplicate, unknown or newly added archived supplier → 422; archived SKU → 409.

Migration: `018_v2_s13_sku_supplier` (columns on `skus`); `120_sku_catalogue_lists` (`min_order_qty`, `pack_multiple`).

## V2-S11 deliveries

Fulfillment tracking only — till/layby already moved stock. **No stock movement. No journal.**

Endpoints (all under `/api/v1`, authenticated staff):

- **Deliveries:** `GET/POST /deliveries`, `GET /deliveries/{id}`, `POST /deliveries/{id}/pack` (optional `{carton_count}`), `POST /deliveries/{id}/load`, `PATCH /deliveries/{id}/tracking`, `POST /deliveries/{id}/complete` (optional `{delivery_date, tracking_number, carrier}`), `POST /deliveries/{id}/cancel`.

Numbering: `DLV-0001`. Status: `draft` | `packed` | `loaded` | `delivered` | `cancelled`. Source: **invoice** with nothing left to collect (`balance` ≤ 0) and not fully credited (`settlement.assert_invoice_fulfillable`, the same gate as invoice picks; lines are invoiced qty less completed returns, an invoice returned in full is refused: `DeliveriesService.deliverable_invoice_lines`), non-cancelled **layby**, or non-cancelled **sales order** (unpaid OK — same gate as layby). One non-cancelled delivery per source. Create copies all source lines (no client-supplied lines). Pack: draft → packed. Load: packed → loaded. Complete: packed or loaded → delivered. Cancel: draft only. No stock and no GL on pack/load/complete.

| Action | Permission |
|--------|------------|
| List / get deliveries | any authenticated |
| Create, pack, complete, cancel | `sales.deliveries` |

Migration: `019_v2_s11_deliveries`.

## V2-S12 reorder

SKU fields (`SkuCreate`, `SkuUpdate`, `SkuResponse`): nullable `reorder_min` (≥ 1), nullable `order_up_to` (≥ 1, and ≥ `reorder_min` when both are set, else 422), `do_not_reorder` (bool, default false; the SKU still sells but never appears on the reorder list; not the same as archived). Supplier price rows carry `min_order_qty` and `pack_multiple` ([V2-S13](#v2-s13-sku-supplier-prices)).

**Reorder math:** `on_hand` = SUM(`location_stock.on_hand`); `on_order` = (`sku_stock.on_order` or 0) + SUM(`po_lines.qty`) on non-archived purchase orders with status **`open`** (draft POs count; on-water qty lives in `sku_stock` only). The SKU overview and the catalogue workspace use the same definition (`crud/sku_stock_figures.on_order_by_sku_id`); reorder computes it in SQL. Listed when `reorder_min IS NOT NULL`, `do_not_reorder` is false, the SKU is not archived and `(on_hand + on_order) < reorder_min`. `order_up_to` changes only the quantity:

- `need_qty = (order_up_to or reorder_min) - on_hand - on_order`.
- `suggested_qty` = `need_qty` rounded up to the preferred supplier's `pack_multiple`, then raised to its `min_order_qty` (itself rounded up to the pack multiple) if lower (`crud/reorder.suggest_qty`). Only the row for the SKU's preferred supplier counts; without one, `suggested_qty = need_qty`.
- `GET /reorder` items add `order_up_to`, `need_qty`, `min_order_qty`, `pack_multiple`. A suggestion was rounded when `suggested_qty != need_qty`; `suggestion_note` says why in words (null otherwise) and the Reorder page shows it.

Endpoints (authenticated staff):

- **Reorder:** `GET /reorder`, `POST /reorder/draft-po` body `{ sku_ids: [uuid, ...], factory_unit_amounts?: { [sku_id]: { supplier_id, amount } } }`. Select at least one SKU.

`POST /reorder/draft-po` groups by `preferred_supplier_id` and uses `PurchaseOrderService.create` for each supplier, with `proforma_id=null` and the normal PO approval rules. Line quantity is `suggested_qty`. An explicit factory unit amount must be positive, use the preferred supplier's currency and match its supplier ID. When omitted, Firstout reuses the latest factory amount for the SKU from an open, on-water, landed or received non-archived PO for that supplier. An amount of 1 without a linked proforma needs fresh confirmation because older reorders wrote it as a fallback. `GET /reorder` flags rows requiring an amount using `requires_factory_unit_amount`. The POST returns 400 for missing amounts before creating any PO. Each selected SKU must be on the reorder list, have a preferred supplier and have a whole `suggested_qty`.

| Action | Permission |
|--------|------------|
| GET reorder list | any authenticated |
| POST draft PO | `catalogue.mutate` |

Migrations: `020_v2_s12_reorder_min`; `120_sku_catalogue_lists` (`order_up_to`, `do_not_reorder`, supplier row quantities).

## V2-S14 mobile WMS

Frontend `/wms` warehouse console. Carbon ContentSwitcher: Receive | Count | Transfer | Pick | Pack | Deliver. Receive/count/transfer wrap existing APIs. Pick lists `source_type=sales_order` picks and scans SKU to confirm/complete. Pack scans into a draft delivery (optional `carton_count`). Deliver loads packed jobs (`POST /deliveries/{id}/load`) then completes with optional tracking. Mutate: `stock.receive` / `stock.transfer` / pick-delivery keys. Nav: Warehouse → Warehouse (phone widths only). Landscape phones keep the console (`viewport.ts`).

## V2-S15 reports (stock and sales)

Richer stock and sales reports under `/api/v1/reports` (authenticated staff). JSON + CSV export for each. All authenticated roles (same as existing S7 reports).

- **Stock valuation:** `GET /reports/stock-valuation`, `GET /reports/stock-valuation/csv` — on-hand &gt; 0 by location × SKU (`on_hand × unit_cost_zar`).
- **Aged stock:** `GET /reports/aged-stock`, `GET /reports/aged-stock/csv` — buckets `0-90`, `91-180`, `180+` days from `location_stock.updated_at` (180+ cutoff matches home `aged_stock_value_zar`).
- **Sales by SKU:** `GET /reports/sales-by-sku?from=&to=`, `GET /reports/sales-by-sku/csv` — invoice lines with non-null `sku_id` in date range (till + books). Books lines without `sku_id` are omitted.
- **Sales VAT summary:** `GET /reports/sales-vat?from=&to=`, `GET /reports/sales-vat/csv` — period totals from all `tax_invoices` (`invoice_count`, `subtotal_ex_vat`, `vat_amount`, `total_inc_vat`, `amount_paid`).

**No sales-by-location:** `tax_invoices` have no `location_id` — location-scoped sales reporting would need a schema change (out of scope).

| Action | Permission |
|--------|------------|
| All V2-S15 reports + CSV | any authenticated |

## V2-S5 returns / RMA

Endpoints (all under `/api/v1`, authenticated staff):

- **Returns:** `GET/POST /returns`, `GET /returns/{id}`, `POST /returns/{id}/complete`, `POST /returns/{id}/cancel`.

Draft return against a tax invoice. Complete creates a **partial or full credit note** (one CN per invoice), which reduces the invoice's `balance` ([ADR 0007](docs/adr/0007-credit-notes-settle-the-invoice-balance.md)), and optionally restocks till-sale SKUs. Status: `draft` | `completed` | `cancelled`. Numbering: `RTN-0001`.

**Dispositions:** `restock` (till sales only — invoice lines must have `sku_id`) restores on-hand at `location_id` and posts COGS reverse (Dr 1300, Cr 5000) on the same CN journal. `write_off` posts CN sales reverse only (no stock movement).

One non-cancelled return per invoice. Cannot create if invoice already has a credit note. Cancel from `draft` only; no CN; a new return may then be created.

Complete restock while a stocktake is `in_progress` at that location → 409 `"Location is locked for stocktake"`.

| Action | Permission |
|--------|------------|
| List / get returns | any authenticated |
| Create / complete / cancel | `sales.returns` |

## V2-S6 laybys

Endpoints (all under `/api/v1`, authenticated staff):

- **Laybys:** `GET/POST /laybys`, `GET /laybys/{id}`, `GET /laybys/{id}/pdf`, `POST /laybys/{id}/payments`, `POST /laybys/{id}/complete`, `POST /laybys/{id}/cancel`. The HTML receipt is available to print.

Customer layaway with optional stock hold at a showroom. Numbering: `LB-0001`. Status: `open` | `ready` | `completed` | `cancelled` (overdue is derived from `due_date`, not stored).

**Deposits:** `layby_payments` table (not `payments`). GL Dr `1100` Bank, Cr `2300` Customer deposits on create and further payments. Account **2300** seeded via `ensure_customer_deposits()` and migration `014_v2_s6_laybys`.

**hold_stock=true:** showroom only; decrements on-hand at create (`UnitCostAuditSource.layby`); restocked on cancel; no second decrement on complete. **hold_stock=false:** on-hand unchanged until complete.

Complete (from `ready` only): tax invoice, Dr AR / Cr sales / Cr VAT; apply deposits Dr `2300` Cr AR; COGS Dr `5000` Cr `1300`; set `invoice_id`. Cancel: refund Dr `2300` Cr `1100` when `amount_paid > 0`.

Stocktake lock at location → 409 `"Location is locked for stocktake"` on hold create/cancel and on complete when not holding.

| Action | Permission |
|--------|------------|
| List / get laybys | any authenticated |
| Create, pay, complete, cancel | `sales.laybys` |

## V2-S7 home hub KPIs

`GET /home` (authenticated staff) extends the S10 summary with hub KPIs and attention lists. Existing fields (`on_order_*`, `on_hand_*`, `home_currency`) unchanged.

**KPI fields:** `aged_stock_value_zar` (on-hand value where `location_stock.updated_at` ≤ now−180 days), `open_laybys_count` / `open_laybys_balance_zar` (status `open`|`ready`), `low_stock_count` (SKUs with total on-hand 1–2 inclusive), `open_returns_count` (returns status `draft`).

**`needs_attention`** (max 8, skip empty groups): low-stock SKUs (3), in-progress stocktakes (2), draft returns, overdue laybys (`open` + `due_date` &lt; today), unmatched bank import lines.

**`recent_movements`** (max 10): newest `unit_cost_audit` rows — `source`, title (`sku.our_ref` or `note`), detail (`source` + location name when present), `created_at`.

| Action | Permission |
|--------|------------|
| Home summary | any authenticated |

## Home page widgets

The Home page is a fixed library of twelve widgets that each person arranges for themselves. Code: `home.rs` in each layer, tests `tests/it/home_widgets.rs`. Each widget reuses the definition of the page it summarises; the tests compare the two.

- **Layout:** `GET/PUT /home/layout` reads and replaces the signed-in person's own page (`home_layouts`, one row per person per business). `widgets: null` is the default page. A stored widget a later release removed, or an invalid Running low rule, is dropped on read, never an error. Not offered to MCP (`ui-preference`).
- **Needs ordering** (`GET /home/needs-ordering`): see [CONTEXT.md](CONTEXT.md). Sold = unheld lines of open and awaiting-stock sales orders plus open and ready laybys that hold no stock; kit lines count as their BOM components, so a kit is never listed. On hand = positive balances at active showrooms and warehouses less live till and held-sale reservations; on order = `on_order_by_sku_id`. Deposits split each document's amount paid over all its lines by value incl. VAT, to the cent (`split_cents`). Archived products and products this business does not have are skipped.
- **Running low** (`GET /home/running-low?max_on_hand=&days=&include_do_not_reorder=`): invoiced quantities as on Sales by SKU over the last `days` shop days including today; same on hand as above; a sold kit counts as its components; `days_left = floor(on hand × days / sold)`; a product without a lead time gets 30 days, flagged.
- **Best sellers** (`GET /home/best-sellers`): the sales documents of the performance widget, so the same invoices, days and branch rule as `/home/performance`. A location of another business or an archived one is 404.
- **Orders in progress, Arriving, Stock age:** open sales orders by their delivery (loaded = on the way, packed = packed; delivered ones only wait for an invoice and are left out); open purchase-order lines expected on order date plus the product's lead time (unknown without one; `later_units` beyond eight weeks); the Stock valuation report's rows aged by the last purchase-order receipt, costs null without `stock.cost.view`.
- **Money owed, Bills to pay, Cash:** the Invoices summary's owing and overdue rules, the Bills summary's owing bills (approved or awaiting approval) and statuses, and live payments by the day paid as on the Payments page.
- **Shoppers waiting:** the shop sends counts per product, never who, to `PUT /ops-commerce/v1/stock-requests` (service credential like its neighbours; duplicates 422). Each report replaces the one row per business (`storefront_stock_request_reports`); `shoppers_as_of` is null until a shop has reported.

| Action | Permission |
|--------|------------|
| Layout, Needs ordering, Running low, Orders in progress, Arriving, Stock age | any authenticated |
| Best sellers (and `/home/performance`, `/home/low-stock`) | `books.mutate`, `catalogue.mutate` or `po.raise` |
| Money owed, Bills to pay, Cash | `books.mutate` |

## S3 catalogue (suppliers, proformas, SKUs)

Endpoints (all under `/api/v1`, authenticated staff):

- **Suppliers:** `GET/POST /suppliers` — `{ name, default_currency? }` (currency defaults to USD).
- **Proformas:** `GET /proformas`, `POST /proformas` (multipart: `supplier_id`, `invoice_number`, `invoice_date`, optional `currency`, file field `file`), `GET /proformas/{id}`, `GET /proformas/{id}/file` (PDF streamed via `serve_stored_pdf`; no S3 302).
- **SKUs:** `GET/POST /skus`, `GET /skus/{id}`, `PATCH /skus/{id}` (identity, category, prices, supplier fields), `DELETE /skus/{id}` (204; 409 if stock/orders/sales history), `POST /skus/{id}/photo` (field `photo`), `GET /skus/{id}/photo`, `GET /skus/{id}/overview`, `GET/PUT /skus/{id}/supplier-prices` ([V2-S13](#v2-s13-sku-supplier-prices)).
- **Categories, materials:** `GET/POST /categories`, `PATCH /categories/{id}`, `GET/POST /materials`, `PATCH /materials/{id}` ([V2-S8](#v2-s8-sku-category-sub-category-materials-and-colour)).
- **Search:** `GET /search?q=` (header search; at most 20 hits). SKU hits carry `category`, `has_photo`, `photo_version`, `retail_inc_vat`, `available`, `is_kit`, `sell_multiple`, `min_sell_qty`. `%`, `_` and `\` in the term are literal.

**Staff SKU photos** (`GET /skus/{id}/photo?slot=&size=&v=`, any authenticated; `application/stored_files.rs`): `size=thumb` (longest edge 160 px) or `card` (640 px) returns a small JPEG made on the first request and kept under the tenant's `derived/` storage prefix; without `size` it is the stored photo. Screens ask for a size; documents and the shop feed use the stored photo. Every SKU response a photo is drawn from carries `photo_version` (null without a photo), which changes when any of the SKU's photos changes. With the current version as `v` the browser keeps the image for a year; otherwise it revalidates with the `ETag`. Versions, ETags and small copies come from the storage key alone, so **a new or replaced photo must be stored under a new key**. The database connection is released before storage is read. `GET /settings/logo` revalidates the same way.

**SKU overview** (`GET /skus/{id}/overview`, any authenticated; archived SKUs return normally): one call for the SKU panel and full view: `sku` (`SkuResponse`), `stock`, `supplier_prices`, `is_kit`, `used_in_kits`, `activity`. Stock figures:

- `on_hand`: sum of `location_stock.on_hand` over locations with positive stock, every location type; `locations` lists them with bins.
- `held`: stock already taken off the shelf for open sales orders (`held_qty` on `open`/`awaiting_stock` orders) and laybys holding stock (`open`/`ready`), with `held_documents`. Holds already decremented on-hand, so `held` is context, not a subtraction.
- `available`: `StockAvailability.company_available` (on hand at active showroom and warehouse locations minus live till reservations), floored at 0. Search and the catalogue workspace return the same figure.
- `on_order`: the reorder definition ([V2-S12](#v2-s12-reorder)).
- `next_arrival`: earliest non-archived PO with the SKU that is `landed`, then `on_water`, then `open`. `expected_on` is the order date plus the SKU's `lead_time_days`, only for an `open` PO with both known; otherwise null.
- `activity`: the 15 newest `unit_cost_audit` rows (source, label, location, date, note). These rows have no quantities.

Unit costs (SKU, per location, activity) and supplier prices are null without `stock.cost.view`.

**SKU workspace** (`POST /record-workspaces/skus/query`, read by any authenticated staff member; behind Catalogue and Stock on hand). Rows (`WorkspaceSkuRow`) carry `on_hand`, `held`, `available`, `on_order` (string quantities), `below_reorder_min` and `stock_locations`. Beyond the text and boolean catalogue fields, filterable and sortable: `on_hand`, `held`, `available`, `on_order`, `retail_inc_vat` (number); `below_reorder_min`, `do_not_reorder`, `is_kit`, `is_sellable` (boolean); `material` and `stocked_at` (`text_any`). Definitions:

- `held` and `on_order` are the SKU overview's figures (`infrastructure/db/sku_stock_figures.rs`).
- `stocked_at` matches the names of the locations where the SKU has stock above zero (archived locations included, as the By location column shows); `eq` / `ne` are case-insensitive exact names, `ne` also matches SKUs with no stock anywhere.
- `below_reorder_min` is the reorder list's stock condition (`infrastructure/db/reorder.rs`): `reorder_min` set and every location's signed balance plus on order below it. It ignores `do_not_reorder` and archive state, which the reorder list also excludes, and its on-hand can differ from the row's `on_hand` (positive locations only) when a location is below zero.
- Figures are fetched in one bulk query each per page, or once for all candidates when a filter or the sort uses them; costs stay null without `stock.cost.view`.

**Other SKU-creating paths** follow the V2-S8 rules: the PO line create-SKU (`POST /purchase-orders/{id}/lines/{line_id}/sku`, `PoLineSkuCreate` gains the classification fields, `fabric` optional) and document intake (the LLM category hint is matched to an existing category, returned as `category` + `category_id`, or both null).

**S1 opening stock:** optional on `POST /skus`: `opening_location_id`, `opening_qty` (≥ 1), `opening_unit_cost_zar` (> 0), `opening_date` (defaults to today). If any opening field is set, location, qty, and unit cost are required. Requires `catalogue.mutate`. Writes location on-hand and cost audit source `opening`; no GL. Unit-cost blend matches receive. Omit all opening fields for a catalogue-only create (SKU is not in `GET /inventory`). Catalogue-only SKUs can be `DELETE`d; SKUs with `location_stock`, orders, or sales history return 409 `"Cannot delete a SKU that has stock, orders, or sales history."`

UI labels distinguish **Our barcode** from **Supplier ref** — never conflate them.

| Action | Permission |
|--------|------------|
| List suppliers / proformas / catalogue | any authenticated |
| Create / update / delete SKU, file proforma, create supplier | `catalogue.mutate` |

No purchase orders, landed cost, quantities, or wholesale/retail pricing in S3.

## S4 purchase orders (PO, packing sheet, transit, land, receive)

Endpoints (all under `/api/v1`, authenticated staff):

- **Purchase orders:** `GET/POST /purchase-orders`, `GET /purchase-orders/{id}`, `GET /purchase-orders/{id}/packing-sheet` (PDF), `POST /purchase-orders/{id}/on-water`, `POST /purchase-orders/{id}/land` (multipart: `fx_to_zar`, three bill fields + PDFs).
- **Receive:** `POST /receive` — JSON `purchase_order_id`, `location_id`.
- **Inventory:** `GET /inventory` — on-order, on-hand, sellable, unit costs per location.

| Action | Permission |
|--------|------------|
| List/get PO, packing sheet, inventory | any authenticated (inventory costs need `stock.cost.view`) |
| Create PO, on-water, land | `catalogue.mutate` |
| Receive | `stock.receive` |

PO numbers are sequential `PO-0001` (our ref, not supplier). Optional `proforma_id` must match PO supplier.

**Landed cost allocation (value-weighted by factory line):**

1. Convert factory, freight, and clearance **bill amounts** to ZAR. If a bill's currency is `ZAR`, use the amount as-is. Otherwise multiply by `fx_to_zar` (ZAR per 1 unit of that currency).
2. Each PO line has `factory_unit_amount` (supplier/factory currency) and `qty`. Line weight = `qty * factory_unit_amount` (must be > 0).
3. `line_share = line_weight / sum(line_weights)`.
4. `line_landed_zar = line_share * (factory_zar + freight_zar + clearance_zar)`.
5. `unit_cost_zar = line_landed_zar / qty` — must be a positive Decimal.

Factory bills default to `supplier.default_currency` (else USD). Freight/clearance store currency per bill. Home currency ZAR. Inventory unit cost lives on received units / location stock. `sellable` is true only when `on_hand > 0` (on-order is never sellable).

On receive, blend unit cost at a location by quantity-weighted average: when adding stock to an existing `LocationStock` row, `new_cost = (old_on_hand × old_cost + incoming_qty × incoming_cost) / (old_on_hand + incoming_qty)`; if `old_on_hand` is 0 or `old_cost` is null, use the incoming cost.

## F7 actual lead times

Four nullable timestamptz stamps on `purchase_orders`: `ordered_at`, `on_water_at`, `landed_at`, `received_at`. First write wins (do not overwrite). Create sets `ordered_at` from `created_at` after flush. Migration `035_po_lead_timestamps` backfills `ordered_at` from `created_at` only — **never** invent water/land/received from `updated_at`. Historical received POs may only have `ordered_at`; prefer n=0 over fake days.

Reports (any authenticated — do **not** require `stock.cost.view`):

- `GET /api/v1/reports/supplier-lead-times` + `/csv`
- `GET /api/v1/reports/sku-lead-times` + `/csv`

Include only `status=received` with both `ordered_at` and `received_at`. Calendar days (`received_at.date() − ordered_at.date()`). **Median not mean** (`statistics.median`; `{10,20,100}` → 20). `median_last_3_days` is the median of the three newest by `received_at` (or all if n&lt;3). Multi-SKU POs share the same PO clock. `manual_lead_time_days` is read-only `Sku.lead_time_days` for comparison — **never PATCH** it from receive or reports. Do not change `#542` reorder math. All four stamps are on `PurchaseOrderResponse`.

## F8 SKU ABC / Pareto criticality

Revenue-based ABC on ex-VAT sales (`InvoiceLine.ex_vat`). Credit notes are **not** netted (#545 parity). Any authenticated — no `stock.cost.view`.

- `GET /api/v1/reports/sku-criticality?from=&to=` + `/csv` — optional `from`/`to` (same aliases as sales-by-sku); default last 12 calendar months through today inclusive.
- **A class** = cumulative value share ≤ 80% (value band, not top 20% of SKU count). **B** ≤ 95%, else **C**. `hits_50pct_band` marks the first SKU crossing 50% cumulative share. Header: `sku_count_for_50pct`, `sku_count_for_80pct`, `top_sku_share_pct`. Category rollup uses `Sku.category` (`null` → `Uncategorised`). Pure rank logic in `domain/abc.rs`.

## F9 multi-location kit pick

Location-scoped (not bin). No email. Reuse `stock.transfer` / `till.sell` / `sales.deliveries` — do **not** invent `picks.mutate`.

**Settings** (`team_settings`): `always_prefer_warehouse` (bool, default true), `pick_priority` (JSONB list of location UUID strings, default `[]` = derive). PATCH uses existing `settings.mutate`.

**Allocator** (`allocate` in `domain/picks.rs`, pure, no DB): walk `pick_priority` if set (skip missing/archived); else warehouse then showroom, `name` ASC within type. `always_prefer_warehouse` drains **all warehouse-type** locations first (not the name “Kramerville”). Never allocate more than on-hand or need. In-transit is already off `on_hand` (F2 dispatch) — no second ATP. Non-warehouse qty while warehouse has leftover the user skipped, or any non-warehouse qty while warehouse is short → `needs_confirm`. Shortfall is `qty_short`.

**Documents:** `picks` numbered `PCK-0001`; status `draft | confirmed | picking | staged | cancelled`; source `invoice | layby | till | sales_order`. `kit_sku_id` / `kit_qty` nullable (required for BOM parents). Optional `sales_order_line_id` (one active pick per SO line). Lines + allocations. `transfers.pick_id` SET NULL.

**API** `/api/v1/picks`: GET list/get/pdf any authenticated (`?source_type=`). Every pick response states what the pick is for (`sku_id`, `sku_our_ref`, `sku_name`, `qty`: the kit, or the first line without one), `listed_allocations_short` (the allocations listed on a line add up to less than it needs; archived locations are not listed, so this can be true while every line's own `qty_short` is 0 and confirming is not refused), and `is_till_commitment` (a confirmed till kit pick no sale has used yet); clients read these and do not derive them. POST/PATCH/confirm/complete/cancel: any of `stock.transfer`, `till.sell`, `sales.deliveries`. Preview explodes F1 BOM, no persist, 400 if not a kit. Invoice origin: same gate and quantities as invoice deliveries ([V2-S11](#v2-s11-deliveries)). Sales-order origin: kit lines explode; non-kit is one PickLine for the sellable SKU (no “SKU is not a kit”). Confirm requires full allocation; if `needs_confirm` and `confirm_split` is not true → 409 `"confirm_split required"`. Complete creates F2 transfers toward default staging (first warehouse in pick_priority / derived order — never a hardcoded UUID/name) and dispatches; dest on-hand rises only on receive. Non-kit sales-order picks skip F2 when stock was already held. If every allocation is already at one showroom and `collect_from_showroom` (or all already at staging), skip transfers and set `staged`. One delivery (components, no stock move) when invoice/layby/sales order exists. Till-origin skips delivery until `invoice_id` is set. Receive of the last pick transfer sets `staged` and creates that delivery. Cancel draft/confirmed only.

**Till:** kit not 100% at the posted showroom and no matching pick → 409 `detail.code` `kit_requires_pick` with one entry per blocked kit (do not decrement only Bedfordview). `reason` is `missing_parts` when a component is short everywhere, otherwise `split_pick`. Matching pick (`pick_id` or `pick_ids`): no showroom component decrement; set `pick.invoice_id`; COGS from allocation locations or showroom cost; missing cost → 409, do not steal stock.

v1 is location not bin.

## S5 prices

Endpoints: `PATCH /api/v1/skus/{id}` with optional ex-VAT or inc-VAT fields for stockist, wholesale, decorator, and retail. Source of truth columns on `skus`: `stockist_ex_vat`, `wholesale_ex_vat`, `decorator_ex_vat`, `retail_ex_vat` (ex-VAT stored; inc-VAT derived on read at 15%). Cin7 PriceTier1 is Stockist, PriceTier2 is Wholesale, PriceTier3 is Decorator (all already ex VAT). Cin7 PriceTier4 is Retail including 15% VAT and is stored with `inc_to_ex`. `customers.price_classification` is Stockist, Wholesale, Decorator, or Retail (default Retail). Till, quotes, sales orders, and invoices use that tier. A hand-made price list still overrides. Lists named `Cin7 Tier N` or `Cin7 Stockist` / `Cin7 Wholesale` / `Cin7 Decorator` / `Cin7 Retail` do not. A missing tier price falls back to Retail and stores a line warning. Retail (and a walk-in) is the only classification whose unit price is shown including VAT. `customers.price_tier` stays as the Cin7 label and does not select the price. `customer_type` stays: Retail is `retail`, the other three are `trade`.

**Sale quantity rule** ([ADR 0005](docs/adr/0005-sale-quantity-rule.md)): each SKU has `sell_multiple` ("Sold in multiples of", default 1) and `min_sell_qty` ("Minimum quantity", default 1; the database keeps it ≥ 1 and a multiple of `sell_multiple`). On create an omitted minimum equals the multiple; on update a changed multiple raises a stored minimum that no longer fits to the next valid multiple; an explicit off-grid minimum is 422 `"Minimum quantity must be a multiple of N"`. Sale line pricing checks every SKU line on every sale document: a line breaks the rule when `qty % sell_multiple != 0` or `qty < min_sell_qty`.

- **Previews** (till, quote, layby, invoice) return per line `quantity_rule` (the plain message, whenever the line breaks the rule) and `blocked_by: "quantity_rule"` when the user may not break it. A permission block takes precedence in `blocked_by`.
- **Saving or completing** refuses with 409 `{"detail": {"code": "sale_quantity_rule", "message", "lines": [{sku_id, our_ref, name, qty, sell_multiple, min_sell_qty, message}]}}`, listing every offending line: till sale, quote create/edit, layby create, books invoice create, trade-portal order. A 403 for a permission block comes first.
- **Who may break a batch:** `sales.price_override` (the owner preset). They see the message as a notice. The trade portal has no authority; the draft reprice uses system authority and is never refused.
- **Not checked:** free-text lines; a kit's components (the kit line uses the kit SKU's own rule); a saved line whose SKU and quantity are unchanged (so a tightened rule never blocks an existing document); quote acceptance into a sales order, layby completion and repeating-invoice runs, which do not re-price; storefront paid-order intake, which records the order whatever its quantities.
- **Till kept quantities:** `POST /till/price-preview` and the till sale accept optional `quote_id` and `basket_id` (the UI sends both on the preview as well as the sale, or the preview would block a line the sale accepts). A line whose SKU and quantity match the quote's line or the held basket's `kept_qty` is not checked; a changed quantity, a repeated line or an added line is. A quote's quantities count only when the quote belongs to this team, can still be sold (draft, sent or expired) and its customer is the sale's customer, and each quoted line covers one sale line. Selling a loaded quote to a different customer is still allowed; its quantities are then checked like any new line. Only the quantity is kept: prices and discounts are authorised afresh. Holding a sale stores `kept_qty` on a held line only if its quantity met the rule at that moment or the holder has `sales.price_override` (or the basket already carried it), so holding is never a way round the rule. `kept_qty` lives in the JSONB lines of `held_sales` and `till_baskets` (no migration), is never returned on a held sale or a basket and cannot be set by a client; another user's `basket_id` is 404. Held sales from before this release carry no `kept_qty` and are checked.
- `GET /portal/catalogue` items (`PortalCatalogueItem`) always carry `sell_multiple` and `min_sell_qty` (1 and 1 without a rule); the quantity inputs on the till, quotes, new invoice, laybys and the trade portal step by the multiple and start at the minimum (an override holder may type any quantity; a barcode scan still adds 1 and the preview flags it).

- **VAT:** 15% hardcoded (V1). Home currency **ZAR**. No SARS API.
- **Rounding:** store ex-VAT; display inc-VAT = `ex * 1.15` rounded half-up to the cent (`Decimal("0.01")`, `ROUND_HALF_UP`). Editing inc-VAT converts to ex-VAT with `inc / 1.15` rounded half-up to the cent.
- **Worked examples:** 100.00 ex → 115.00 inc; 2300.00 inc → 2000.00 ex; 2500.00 inc → 2173.91 ex.
- **Roles:** PATCH prices requires `catalogue.mutate`; GET is any authenticated role.
- **Quotes:** staff documents `GET/POST /quotes`, `GET/PATCH /quotes/{id}`, `POST /quotes/{id}/mark-sent`, `POST /quotes/{id}/accept`, `POST /quotes/{id}/cancel`, `GET /quotes/{id}/pdf`. Number `QT-0001`. Customer required (seeded Walk-in for unnamed floor quotes). Status `draft | sent | accepted | expired | cancelled`. PDF title **Quote** / `Quote No`. Mutate: `sales.quotes` (till + owner presets). Quote does not hold stock. Responses carry `sales_order_id` / `so_number` once accepted. The quote editor offers Mark sent (draft), Accept and Cancel (draft or sent); an accepted quote links to its order.

**Sales orders:** `GET /orders`, `GET /orders/{id}`, `POST /orders/{id}/confirm`, `POST /orders/{id}/payments`, `POST /orders/{id}/invoice`, `POST /orders/{id}/cancel`. Number `SO-0001`. Accept quote copies lines and optionally holds stock at a **warehouse or showroom** (not layby showroom-only) via `apply_outgoing_qty` (`UnitCostAuditSource.sales_order`). Insufficient on-hand → `awaiting_stock` (no 409 except stocktake lock). Deposits `cash|eft` only: Dr 1100 Cr 2300 on `sales_order_payments` — never till `tender=deposit`. Remainder invoice posts full SO totals, applies deposits Dr 2300 Cr 1200, leaves remaining AR open; no second stock-out if already held. Mutate: `sales.orders`. Responses carry `invoice_number` once invoiced, and `storefront_handoff_status` (`pending | processing | stock_conflict | imported | failed`; null for non-storefront orders). `POST /orders/{id}/invoice` is 409 for a storefront order whose handoff is not `imported` (its import invoices it). UI: `/orders/[id]` (lines, held stock, deposits; Add deposit, Confirm, Invoice, Cancel, the last two behind a confirmation; storefront orders get no Cancel, no Add deposit and no Invoice before the handoff is imported). An order needs `location_id` from accept or confirm to be invoiced (400 `"Location is required to issue remaining stock"` for unheld lines) and nothing sets it later, so both screens require one.

**Trade portal:** Clerk customer identities have explicit approved bindings to `customer_portal_users`; they are separate from staff users and memberships. Staff issue `POST /customers/{id}/portal-invitations`; signed-in customers accept through `POST /portal/invitations/accept` and select approved access from `GET /portal/organisations`. Business requests include the selected `X-Firstout-Portal-Access` ID. `GET /portal/me`, `GET /portal/catalogue`, and `POST/GET /portal/orders` retain their behavior: orders create a **draft SO**, with no hold until staff confirm. Local `/portal/login` rejects passwords; `/portal/logout` clears historical cookies. UI `/trade/login` and `/trade/catalogue` has no back-office rail.

**Settings caps.** `GET/PATCH /api/v1/settings` exposes nullable `max_till_discount_percent` (0–100) and `po_approval_threshold_zar` (≥0). A null value disables that cap. A new positive Till discount without `till.discount` returns 403. With that permission, exceeding the cap returns 409 unless the caller has `users.manage`.

[Firstout ADR 0011](docs/adr/0011-rust-backend.md#purchase-order-amounts) defines the purchase-order calculations. Creation uses the last positive supplier rate for foreign orders. When a cap applies to the buyer, exceeding it or lacking a required rate at creation yields HTTP 201 and a numbered `pending_approval` order. Landing treats the stored line subtotal and the submitted factory bill as amounts in the factory bill currency. It converts the larger amount using the submitted rate for foreign currency. Exceeding the applicable limit returns 409 with no change. Equality passes. Only `users.manage` bypasses the cap. A missing SKU or explicit approval request can still require approval. Approving or rejecting a pending order via `POST /purchase-orders/{id}/approve` or `/reject` requires `users.manage` and changes its status to `open` or `rejected`. Approval requires complete lines.

**Customer classification:** Stockist, Wholesale, and Decorator customers are charged that SKU column, shown excluding VAT, with VAT added on the document total. Retail customers and the till walk-in are charged `retail_ex_vat`, and the unit price is shown including VAT. The stored line amount stays ex VAT, so the VAT total matches the previous retail calculation. A hand-made price list still overrides the tier. Cin7-generated lists do not. Changing classification does not rewrite draft quotes or draft sales orders until `POST /api/v1/customers/{id}/reprice-drafts`. Issued invoices are never rewritten.

## S6 ledger (books)

Document-centric double-entry in ZAR. Every invoice, credit note, bill, and payment posts a balanced journal. Payments **record** cash/bank movement only — no PSP, EFT origination, or email.

**Seller particulars (tax invoice face):** from `GET/PATCH /api/v1/settings` (`legal_name`, `trading_name`, `address`, `vat_number`, optional bank lines). Company logo: `GET/POST /api/v1/settings/logo` (`settings.mutate`; replace allowed; storage key not exposed on settings JSON — optional `has_logo`). `GET /settings/logo` any authenticated (presign redirect or JPEG bytes). PDFs draw logo top-right via ReportLab `ImageReader`; missing/corrupt bytes skip silently (never 500). PDFs and live VAT201 draft read seller fields from settings; locked VAT201 period snapshots are unchanged.

**Numbering:** `document_sequences` table — `allocate()` under row lock inside the creating transaction. Defaults: `INV`, `CN`, `BILL`, `PAY`, `PO`, `DLV`, `RTN`, `JE`, `LB`, `TRF`, `PCK`, `QT`, `SO` (padding 4). Prefix editable via settings; `next_value` read-only on GET. Auto-posted GL journals keep `journal_number` null.


| code | name | type |
|------|------|------|
| 1100 | Bank (`is_bank`; default CSV recon) | asset |
| 1110 | Credit card (`is_bank`) | asset |
| 1120 | Petty cash (`is_bank`) | asset |
| 1130 | Inventory clearing (`is_bank`) | asset |
| 1140 | Supplier clearing (`is_bank`) | asset |
| 1200 | Accounts receivable | asset |
| 1300 | Inventory | asset |
| 2100 | Accounts payable | liability |
| 2200 | VAT control | liability |
| 2300 | Customer deposits | liability |
| 3000 | Opening balances | equity |
| 4000 | Sales (unmapped fallback) | income |
| 4010–4070 | Sales – Seating/Tables/Storage/Decor/Bedroom/Dining/Outdoor | income |
| 5000 | Cost of goods sold (unmapped fallback) | expense |
| 5010–5070 | COGS – same categories | expense |
| 5110–5170 | Stock adj – same categories | expense |
| 5210–5270 | Count var – same categories | expense |
| 6100 | Foreign exchange gain/loss | expense |

SKU `category` maps to those P&L accounts via `GET/PUT /api/v1/category-maps` (seeded; owner/books can upsert). Till/layby/adj/CN post to the mapped codes when the SKU has a category; books invoices without `sku_id` still use 4000. Category maps stay keyed by category name (`skus.category`, the top-level name): renaming a top-level category in Settings → Categories renames its map row in the same transaction, and Ledger → Category posting adds entries only for managed categories that have none (`/ledger?posting=1` opens it). Extra accounts are added by `ensure_category_chart()` on startup, followed by the SKU category re-link ([V2-S8](#v2-s8-sku-category-sub-category-materials-and-colour)).

**Numbering:** `INV-0001`, `CN-0001`, … via `document_sequences` (row lock; prefix editable in settings). Auto-posted GL keeps `journal_number` null.

Endpoints (all under `/api/v1`, authenticated staff):

- **Accounts:** `GET/POST /accounts`, `PATCH /accounts/{id}` — list includes `balance_zar` (debits − credits on posted journal lines), `tax_treatment` (`none` | `vat15`), and `is_bank`. Extra bank codes 1110–1140 are seeded by `ensure_bank_accounts()`.
- **Category maps:** `GET/PUT /category-maps` — SKU category → sales/COGS/stock-adj/count-var codes. Mutate: `books.mutate`.
- **Customers (books):** invoice, repeating invoice, and layby customer pickers use `GET/POST /customers`. Suppliers stay on `GET/POST /suppliers`. There is no `/contacts` merge view.
- **Invoices:** `GET/POST /invoices`, `GET /invoices/{id}`, `GET /invoices/{id}/pdf`. Responses carry `amount_credited` and `balance` (`total_inc_vat − amount_paid − amount_credited`, negative when the customer is in credit); `payment_status` and `status` read `credited` when credit notes cover the whole invoice ([ADR 0007](docs/adr/0007-credit-notes-settle-the-invoice-balance.md)).
- **Repeating invoices:** `GET/POST /repeating-invoices`, `GET/PATCH /repeating-invoices/{id}`, `POST /repeating-invoices/{id}/run` — run-now only (no cron, no email). Posted invoices have no draft status.
- **Credit notes:** `GET/POST /credit-notes`, `GET /credit-notes/{id}`, `GET /credit-notes/{id}/pdf` — one CN per invoice; reverses AR/sales/VAT and adds its total to the invoice's `amount_credited` (the only writer). PDF reuses the tax-invoice canvas with title Credit Note.
- **Bills:** `GET/POST /bills`, `GET/PATCH/DELETE /bills/{id}`, `GET /bills/accounts`, `POST /bills/{id}/submit|approve|void|archive|restore`, `POST/GET/DELETE /bills/{id}/attachments` — each line has an account (default 1300 Inventory; `GET /bills/accounts` lists the others allowed: the team's own expense and asset accounts) and optional input VAT at the team's rate, snapshotted per line. Approval posts Dr each line's account (net) and 2200 (VAT), Cr AP (gross); foreign bills convert at the user-entered `fx_to_zar`. A bill not yet approved can be edited in full or discarded; an approved one changes only due date and notes, and is taken out of the books with void (reversal on its posting date). Attachment GET streams bytes via `serve_stored_pdf` (same-origin; no S3 302).
- **Payments:** `GET/POST /payments`, `GET /payments/{id}/pdf` — `direction: in` (invoice, ZAR) or `out` (bill, foreign FX). Response includes `fx_gain_loss_zar` (positive = gain, negative = loss). An `in` payment or bank-import allocation is refused once the invoice's `balance` is ≤ 0: a fully credited invoice names its credit note, any other says "Invoice is already fully paid".
- **Journals:** `GET/POST /journals`, `GET /journals/{id}`, `POST /journals/{id}/post`, `POST /journals/{id}/void` — drafts excluded from CoA/P&L; void posts a reversing journal and keeps the original. Mutate: `books.mutate`.
- **Journal CSV (SimplePay):** `POST /journal-imports/preview` and `/commit` (multipart `file`); source `import:simplepay`; same-month 409. UI on `/ledger` under Import payroll CSV.
- **Books history:** append-only `GET /books-events?document_type=&document_id=` (`invoice` | `bill` | `payment` | `journal`). Journal post + void = two rows on the original id. No PATCH/DELETE.
- **Books screens.** The date range and comparison travel in the URL. The team setting `financial_year_start_month` defaults to 3 (March). `GET /reports/ledger?from=&to=` gives account movements and balances, the monthly series and profit and loss. It applies the journal visibility scope and omits stock cost and profit figures without `stock.cost.view`. The screens also withhold the full balance sheet and trial balance in that case. Existing aggregate API access stays unchanged.
- **Period checks.** `GET /reports/pre-lock?from=&to=` shows late postings and how far imported bank lines are matched. `GET /reports/vat-sources/{period_id}` returns live documents and VAT events. Locked VAT snapshots preserve totals only. `POST /books-periods/lock-through` (`books.mutate`) locks up to twelve complete months atomically and refuses a range that cuts across an existing period.
- **Books periods (wave 2):** `GET/POST /api/v1/books-periods`, `GET /{id}`, `POST /{id}/lock` (`books.mutate`), `POST /{id}/reopen` (`users.manage` + reason). Independent of VAT201 — no snapshot sync. VAT201 lock may opt in (`lock_books: true`) to lock a matching books period in the same transaction; reopening VAT201 does not unlock books. Locked period covering a date blocks GL posting (invoice, bill, payment, journal, credit note, till sale, layby complete) and stock movement posting (PO receive, transfer dispatch, transfer receive) with 409 `"Books period is locked for this date"`. Does **not** lock PO land, stocktake, or adjustments. `users.manage` is not a bypass.
- **Audit hub (wave 2):** `GET /api/v1/audit/events?limit=&offset=` merges books + optional cost rows (newest first). Cost rows only when caller has `stock.cost.view` (omitted silently otherwise). **Skips VAT201 events** in v1. Per-document `GET /books-events` unchanged.

| Action | Permission |
|--------|------------|
| List accounts, invoices, repeating invoices, bills, payments, journals | any authenticated |
| Mutate CoA, invoices, repeating invoices, CN, bills, payments, journals | `books.mutate` |

Example invoice create:

```json
POST /api/v1/invoices
{
  "customer_id": "<uuid>",
  "issue_date": "2026-09-01",
  "lines": [{ "description": "Dining table", "qty": 1, "unit_ex_vat": "1000.00" }]
}
```

PDF: `GET /api/v1/invoices/{id}/pdf`

## S7 bank reconciliation, reports, VAT201 draft

Bank CSV import, payment matching, financial reports, and VAT201-shaped draft for manual eFiling entry. **Never** calls SARS or eFiling APIs.

### SA bank CSV column map

The importer accepts UTF-8 CSV with a header row. Column names are matched case-insensitively:

| Purpose | Accepted headers |
|---------|------------------|
| Date | `Date`, `Transaction Date`, `Posting Date`, `Value Date` |
| Description | `Description`, `Narrative`, `Details`, `Transaction Description` |
| Reference (optional) | `Reference`, `Ref`, `Transaction Reference` |
| Signed amount | `Amount`, `Transaction Amount`, `Signed Amount` — positive = money in, negative = money out |
| Debit / credit | `Debit` + `Credit` (or `Debit Amount` / `Credit Amount`) — credit minus debit |

Date formats: `YYYY-MM-DD`, `DD/MM/YYYY`, `DD-MM-YYYY`. Either a signed **Amount** column **or** separate **Debit** and **Credit** columns is required.

Example fixture:

```csv
Date,Description,Reference,Amount
2026-09-02,Customer payment INV-0001,REF001,1150.00
2026-09-03,Supplier payment BILL-0001,REF002,-1800.00
2026-09-04,Unmatched deposit,REF003,500.00
```

### Endpoints (all under `/api/v1`, authenticated staff)

- **Bank imports:** `GET/POST /bank-imports`, `GET /bank-imports/{id}`, `GET /bank-imports/unmatched-lines`, `GET /bank-imports/unmatched-counts`, `POST /bank-imports/{import_id}/lines/{line_id}/match` — body `{ "payment_id" }` XOR `{ "journal_id" }`. Bank CSV is per recon account (`account_id` on `POST /bank-imports`; omit defaults to 1100). Bank rules (`GET/POST /bank-rules?bank_account_id=`, PATCH/DELETE `/{id}`) are confirm-to-apply (`POST .../apply-rule` `{ rule_id }`); recode journal-matched lines with `POST .../recode` `{ account_id }`.
- **Reports:** `GET /reports/aged-ar?as_of=`, `GET /reports/aged-ap?as_of=`, `GET /reports/profit-loss?from=&to=`, `GET /reports/balance-sheet?as_of=`, `GET /reports/trial-balance?as_of=`, `GET /reports/journals?from=&to=&source=` (source optional), `GET /reports/cash-summary?from=&to=` — plus `/csv` on trial-balance, journals, and cash-summary. `aged-ar` lists every non-zero live invoice `balance`, customers in credit as negative lines, so it reconciles to 1200 apart from journals posted to 1200 directly; `as_of` ages current balances and filters nothing ([ADR 0007](docs/adr/0007-credit-notes-settle-the-invoice-balance.md)).
- **VAT201 draft:** `GET /reports/vat201?from=&to=`, `GET /reports/vat201/csv`, `GET /reports/vat201/pdf` — shaped fields for copy/type-in to eFiling only.
- **VAT201 periods:** `GET/POST /vat201/periods`, `GET /vat201/periods/{id}`, `POST .../lock` (`books.mutate`), `POST .../reopen` (`users.manage` + reason), `GET .../csv` and `/pdf`. Lock snapshots the VAT201 draft for that `from`/`to`. Range `GET /reports/vat201` stays for ad-hoc preview. Never SARS.

Matching a bank line to a payment sets `payments.is_reconciled = true`. Journal matches (manual JE or bank-rule apply) do not mark a payment. Unmatched import lines remain visible. Amount+date suggestions are returned when a payment matches within ±3 days. Per-account unmatched counts: `GET /bank-imports/unmatched-counts`.

| Action | Permission |
|--------|------------|
| List imports, reports, VAT201 draft | any authenticated |
| Upload CSV, match lines | `books.mutate` |

## Archived records

Read APIs (any authenticated user; cost fields are null without `stock.cost.view`): `GET /customers/{id}/addresses|contacts`, `GET /suppliers/{id}/addresses|contacts`, `GET /supplier-prices`, `GET /history/sales` (archive invoices and archive credit notes), `GET /history/purchases` (archive bills), and `GET /stock/by-bin`. UI: `/history` (titled "Archive", in Administration → Data), `/stock-by-bin` (Stock nav), `/suppliers/[id]`, plus addresses, contacts, and sales history on `/customers/[id]`. Migration: `065_cin7_followup`.

## Railway

> **Main-only workflow.** A remote `develop` ref may still exist; it is read-only inventory here, not an approved long-lived branch. Do not open pull requests against it, and do not delete the ref or its ruleset from this file. Railway inspection on 8 November 2026 identified the `production` environment below; recheck live service bindings before infrastructure changes. A reviewed merge to `main` that affects Firstout releases it through [the pipeline](../../.github/deploy/README.md) (P-006), migrations included; provider operations outside the pipeline require task authorization. Branch rules: root [`AGENTS.md`](../../AGENTS.md#git-flow-trunk-based-main-only).

**Own Railway project** — not Marrow `zoological-fulfillment`, not any Marrow environment, not Marrow Postgres/Redis/photos. Do not add `firstout-*` services to the Marrow project. Keep Firstout services and credentials within its own project.

| Resource | ID / URL |
|----------|----------|
| Project `Firstout` | `c76d8df1-d839-454c-a94a-79b930deaf38` |
| Environment `production` (verified 8 November 2026) | `9f7b0c34-bd95-442b-b746-a9791dcc2895` |
| Service `firstout-api` | `77a83033-b75e-4da1-88d0-b6db39bcedaf` |
| Service `firstout-frontend` | `10838be1-7a37-4dfc-810a-8805d040d5d7` |
| Postgres (own, not Marrow pgvector) | `a1a6695d-b8fb-4c79-92a6-664b48bc07e4` |
| Historical bucket reference `firstout-dev` (verify current binding before changes) | `49435225-4849-4132-bb87-66a23c67cdf1` |
| API | https://api.firstout.co.za (`/api/v1/health`, Swagger `/docs`) |
| Frontend | https://firstout.co.za |

- **Capacity:** verify live replicas, region, and limits in Railway before changing them.
- **Deploy blocks:** `apps/firstout/{backend,frontend}/project.json` name the services, health paths and the migration command (`/app/release`, run by Railway before each Release; [how migrations work](backend/db/README.md)). Both services run CI-built images; Railway does not build from the repo.
- **Images:** build context is the repo root. The backend image holds the programs `firstout-backend` (its `CMD`), `release` and `operator`. The deploy block has no `startCommand`: a rollback would send it to the previous image.
- **Auth bootstrap:** on first deploy with empty `users`, seeds owner from `SEED_OWNER_EMAIL` / `SEED_OWNER_PASSWORD` (defaults `owner@example.com` / `change-me-owner`). `SEED_BOOT_FIXTURES` defaults false; set true only to also seed `till@` / `books@` / `warehouse@` / `buyer@example.com`, the storefront system user, and the Walk-in customer. Leave it false on the live API. These records require verified Clerk links and memberships before staff can sign in.
- **Playground dataset:** keep both seed flags false in production. See [Playground seed](#playground-seed-disposable-local-demos) for the isolated local setup.
- **Object storage:** committed notes name the dedicated `firstout-dev` bucket in this project. Verify its current provider binding before any rename; never reuse Marrow `photos` / `photos-dev` or Marrow project buckets. On `firstout-api`: `BUCKET_NAME` / `AWS_ACCESS_KEY_ID` / `AWS_SECRET_ACCESS_KEY` reference `${{firstout-dev.*}}`; `AWS_ENDPOINT_URL_S3` uses the bucket provider’s configured S3 endpoint; `AWS_REGION=auto`. Keep `DATABASE_URL`, the Clerk configuration, and `COOKIE_SECURE` for historical-cookie cleanup. When those AWS vars are unset (local), uploads use `STORAGE_DIR`. Verify the live bucket binding before changing storage configuration.

## V2 shell (issue #530)

Superdesign canvas (try-first; record credits failure in PR if CLI blocks): [Firstout Back Office Home v2](https://superdesign.dev/teams/cb0bbbcd-2f7f-4810-9426-2fbdd5577264/projects/21ee8b12-d1ca-40c6-9b91-312aeb11a9f7) — draft `2d67462c-32c2-4baf-90c8-bdef3893e5bd`. Saved copy: `apps/firstout/frontend/.superdesign/v2-home.html`.

- **UI:** IBM Carbon only — never `@f0rge/ui`, Tailwind, shadcn, or Mantine in this app.
- **Chrome:** Carbon UIShell; content `g10`; SideNav dark via `Theme g100`; main offset `.firstout-main` **16rem expanded / 3rem collapsed** (`data-nav-expanded`).
- **Stub pages:** none remaining (Deliveries and Reorder shipped in V2-S11 / V2-S12).
- **Sidebar:** Home and Till (links), then the groups Sell, Products, Buy, Warehouse, Stock, Books and Reports, then Admin (one link into the Administration shell). Which groups and pages each person sees is decided from their permission keys, never the role name, by one typed table, `NAV_GROUPS` in `frontend/src/lib/nav.ts`: each page has a rule (`everyone`; `actions`, keys that let them work there; `lookup`, keys for which looking things up there is part of the job). A `lookup` match on a page that also has `actions` shows a quiet "view" tag; a group with no visible pages disappears. **Presentation only:** it changes no permission check, and every page stays reachable by URL, header search and in-page links. A new workspace page must be added to `NAV_GROUPS` (breadcrumbs and the expanded group derive from it). Reports keeps Sales and Stock under `/reports?section=sales|stock`. Books reports live under `/statements?tab=`. Old Books report links, `/journals` and `/books-periods` redirect with their queries intact.
- **Administration shell:** Organisation, Settings and its tabs, people and roles, Locations (`/locations`), Settings → Location defaults (`/settings?tab=locations`, the tab formerly called "Locations"), Categories, Materials, MCP tokens, Activity (Audit log; was "Activity & data"), Data (Import at `/import`, Archive at `/history`), My profile. Its navigation shows a page when the existing `canOpenAdminDestination` gate allows it **and** the page's own rule matches; header search still uses only the gate. The sidebar's Admin link opens the first page that person sees from a fixed order (Organisation, Team members, Settings directory, Locations, Categories, Audit log, Archive, Import), else My profile. To add an Administration page: an entry with its rule in `ADMIN_DESTINATIONS` (or `SETTINGS_SECTIONS` for a Settings tab) and a place in `ADMIN_NAV_GROUPS`, both in `frontend/src/lib/admin-navigation.ts`, and its icon in the `icons` map in `frontend/src/components/administration.tsx`. A path listed in `ADMIN_DESTINATIONS` renders inside the Administration shell (`isAdminPath`).

V1 routes (stock, till, books, reports, VAT201, etc.) remain live. V2-S7 home hub KPIs and needs-attention / recent-movements tables ship on `/` via `GET /home`.

## Frontend routes vs API paths

Nav hrefs are not always the API prefix. When debugging network tabs:

**List pagination:** Books and operations list GETs return `{ items: T[], total: number }` with optional query params `limit` (default 50, max 100), `offset` (default 0), and `q` (search). Some lists also accept `status` (purchase orders, laybys, deliveries, returns). Detail GET `/{id}` still returns full documents with nested lines. Frontend data tables page through `createWorkspaceTable` instead: 25 rows by default, sizes 10/25/50/100, from a server source (`POST /record-workspaces/{resource}/query`, which filters, sorts and counts on the API) or a browser source (rows the page already loaded, queried by `applyWorkspaceQuery`). Each table's query sits in the URL under its own prefix (`?orders.page=`).

**New data tables** use `createWorkspaceTable` (`frontend/src/components/record-workspace/`); which tables qualify and which source to pick: [ADR 0008](docs/adr/0008-data-tables-come-from-one-factory.md); how to declare one or add a server resource: [`docs/focused-explorer.md`](docs/focused-explorer.md#data-tables).

| UI route | API prefix (`/api/v1`) |
|----------|------------------------|
| `/login` | Redirects to `/clerk-login`; `/auth/login` rejects local credentials |
| `/forgot-password` | Redirects to `/clerk-login`; `/auth/forgot-password` rejects local reset |
| `/reset-password` | Redirects to `/clerk-login`; `/auth/reset-password` rejects local reset |
| `/catalogue` | `/record-workspaces/skus/query`, `/categories`, `/materials` |
| `/stock` (Stock on hand) | `/record-workspaces/skus/query`, `/locations`, `/suppliers`, `/categories` |
| `/catalogue/[id]` | Deep link: opens `/catalogue` with that SKU in the full view (see below) |
| `/settings/categories` | `/categories` (unmapped rows link to `/ledger?posting=1`) |
| `/settings/materials` | `/materials` |
| `/price-lists` | `/price-lists` |
| `/books` | `/reports/ledger`, `/reports/pre-lock`, aged reports, `/category-maps` |
| `/ledger` | `/reports/ledger`, `/accounts`, `/category-maps`, `/record-workspaces/journals/query`, `/journals`, `/journal-imports`, `/books-events` |
| `/ledger/journals/new` | `/accounts/options`, `/journals`, `/books-periods`, `/settings` |
| `/statements` | Books reports under `/reports`, including `/reports/ledger` |
| `/invoices` | `/invoices`, `/books-events` |
| `/repeating-invoices` | `/repeating-invoices` |
| `/bills` | `/bills`, `/books-events` |
| `/payments` | `/payments`, `/books-events` |
| `/bank-reconciliation` | `/bank-imports`, `/bank-rules` |
| `/proformas` | `/proformas` |
| `/credit-notes` | `/record-workspaces/credit-notes/query`, `/credit-notes` |
| `/till` | `/till` |
| `/transfers` | `/record-workspaces/transfers/query`, `/transfers` (create, dispatch, receive, cancel, PDF) |
| `/picks` | `/record-workspaces/picks/query`, `/picks` (create, preview) |
| `/receive` | `/record-workspaces/inbound-orders/query` (opens on Status = Landed; `?po=<id>` selects that order), `/purchase-orders/{id}`, `/receive` |
| `/transit` | `/record-workspaces/inbound-orders/query`, `/purchase-orders/{id}` |
| `/quotes` | `/quotes` |
| `/orders` | `/record-workspaces/sales-orders/query`, `/orders` |
| `/orders/[id]` | `/orders/{id}` |
| `/trade/login`, `/trade/catalogue` | `/portal` |
| `/wms` | `/receive`, `/stocktakes`, `/transfers`, `/picks`, `/deliveries` |
| `/reports`, `/reports?section=sales\|stock` | `/reports` (a section shows only its tabs) |
| `/vat201` | `/vat201/periods`, `/books-periods`, `/reports/vat-sources/{period_id}`, `/reports/pre-lock` |
| `/stocktakes` | `/stocktakes` |
| `/adjustments` | `/adjustments` |
| `/import` | `/imports` |
| `/returns` | `/record-workspaces/returns/query`, `/returns` |
| `/laybys` | `/record-workspaces/laybys/query`, `/laybys` |
| `/purchase-orders` | `/record-workspaces/purchase-orders/query`, `/purchase-orders` (status counts, detail) |
| `/audit` | `/record-workspaces/audit-events/query` |
| `/stock-by-bin` | `/record-workspaces/stock-by-bin/query` |
| `/history` (Archive) | `/record-workspaces/sales-history/query`, `/record-workspaces/purchase-history/query`, `/record-workspaces/supplier-prices/query` |
| `/customers` | `/customers` |
| `/deliveries` | `/record-workspaces/deliveries/query`, `/deliveries` |
| `/reorder` | `/reorder` |

**SKU panel** ([`docs/sku-flow.md`](docs/sku-flow.md)): on any staff page, `?sku=<id>` docks the SKU panel and `&skuView=full` expands it to the full SKU view; both read `/skus/{id}/overview`. The page underneath keeps its own route and state. Header search (`/search`), `SkuLink`s and catalogue rows set these parameters. A page that rebuilds its own query string drops them unless it wraps it in `withSkuPanelParams` (`lib/sku-panel.ts`). Prefills use a separate parameter, `prefill_sku` (`PREFILL_SKU_PARAM`), so they never dock the panel: `/purchase-orders?new=1&prefill_sku=<id>` opens the composer with that SKU on a line (the panel's Add to purchase order), `/adjustments?prefill_sku=<id>` preselects it for the adjustment (Adjust stock), and `/picks?prefill_sku=<id>&qty=<n>` opens a new pick for that kit (the till's kit-pick link). `/catalogue/{id}` is only a deep link: it replaces itself with `/catalogue?sku=<id>&skuView=full`. There is no separate SKU page and no catalogue edit modal; every field is edited per card in the full view. Panel keys: `↑` `↓` step only while focus is inside the panel, `Enter` expands only when the panel itself has focus, `Esc` goes back from anywhere. The panel docks beside a page only while the page keeps 40rem (640px), or 56rem (896px) for pages that call `useWidePage()` (the cart editor: till, quotes, new invoice); below that it overlays the page (breakpoints in `app/globals.css`). While a card has unsaved edits, in-app links, header-search results, reload and tab close ask first; browser Back does not (the panel replaces history entries).

## Non-goals

Staff can download tax invoices, credit notes and laybys from their document screens.

**In V1 (do not treat as future work):** locations, catalogue, proformas, POs, land/receive, prices, ledger, journals, repeating invoices, bank import (multi-account + rules), reports (incl. trial balance / journal / cash), VAT201 periods, books history, transfers, till, search, home, settings.

Still out of scope: Marrow, auto-email repeating invoices, Gmail OAuth, unofficial WhatsApp, PSP charges, SARS eFiling, raising replicas above hobby 1.

## Rust

Toolchain: `rust-toolchain.toml`. The crate links libpq and libheif (1.19 or newer): `brew install libpq libheif pkgconf` on macOS, `libpq-dev libheif-dev pkg-config` with the plugins `libheif-plugin-libde265` and `libheif-plugin-dav1d` on Debian or Ubuntu.

```bash
npx nx run-many -t format-check,lint,test,build -p firstout-backend,firstout-schema
npx nx run firstout-backend:openapi      # after an API change, then `npm run codegen:api` in frontend/
npx nx run firstout-backend:image        # builds, migrates and starts the image
```

- The tests start a PostgreSQL 18 container, `firstout-rs-test-pg`, and keep it. `FIRSTOUT_TEST_DATABASE_URL` names another disposable server instead.
- `openapi.json` here and in `frontend/` is generated. `tests/it/contract.rs` fails when it is out of date, and compares the API with the last contract of the Python API, a frozen file.
- Migrations: [`backend/db/README.md`](backend/db/README.md). Run `cargo run --bin operator -- --help` in the backend directory or `/app/operator --help` in the image to print usage. Both exit with status 2.

## PRs

Firstout has one environment: production. Pull requests for this app target `main`.
