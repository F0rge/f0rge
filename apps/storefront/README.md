# DasKasas storefront

Separate applications for Medusa commerce (`commerce`) and the Next.js public site (`web`).
Firstout is the operational system; its versioned Ops Commerce API is the only source adapter.

The storefront belongs to Railway project **DasKasas**
(`d58a2884-d366-4230-9555-8b7bb4e42d4f`), environment **production**
(`d73ff2d5-816d-4bc8-85b4-71a85b0398fa`). Its app services are `storefront`
and `storefront-commerce`. Nx calls them `daskasas-web` and `daskasas-commerce`.
Repository paths and npm package names retain `storefront` so build and service
references remain stable. Hosting identity is separate from the customer brand.

The Medusa setup began from the [official DTC starter](https://github.com/medusajs/dtc-starter)
at commit `e3a237c` (September 2026). The commerce configuration and bootstrap flow use
that starter's supported Medusa v2.21.1 APIs. Its MIT notice is preserved in
`commerce/LICENSE.medusa-dtc`. The public UI is deliberately implemented with the
repository's Next 16 / React 19 and `@f0rge/ui` rules instead of importing the
starter's Radix components or its password-based account pages.

Customer accounts use Clerk-hosted passwordless sign-in while guest checkout
remains available. Before enabling it, configure the Clerk instance to allow
email-code or email-link sign-in and disable password sign-in. Create a Clerk
JWT template named `storefront_medusa` with these claims:

```json
{
  "aud": "storefront",
  "email": "{{user.primary_email_address}}",
  "email_verified": "{{user.email_verified}}",
  "first_name": "{{user.first_name}}",
  "last_name": "{{user.last_name}}"
}
```

Set `NEXT_PUBLIC_CLERK_PUBLISHABLE_KEY`, `CLERK_SECRET_KEY`, and
`STOREFRONT_CLERK_JWT_TEMPLATE=storefront_medusa` in the web runtime. Set the
same Clerk secret key in commerce, plus `STOREFRONT_CLERK_ISSUER` to the exact
issuer shown by Clerk and `STOREFRONT_CLERK_AUDIENCE=storefront`. Commerce can
use `CLERK_JWT_KEY` instead of the secret key for networkless signature
verification. Keep all private keys server-side. DasKasas exchanges its
server-verified Clerk session for a short-lived Medusa token and never sends
that token to the browser. Saved addresses use Medusa's authenticated `/me`
routes; cart ownership is tied to the Medusa customer ID and is not detached on
logout. No Clerk tenant keys or OTP identities are included in this repository.

Local ports: Firstout API 8003, Medusa 9000, public site 3004. Use separate
PostgreSQL databases for Firstout and Medusa, plus Redis for Medusa. Configure
`OPS_COMMERCE_TOKEN`, `OPS_COMMERCE_COMPANY_ID` (the Firstout team UUID) and
`OPS_COMMERCE_ALLOWED_HOST` on Firstout. Configure the matching values in the
Medusa environment; secrets must stay server-side. The source starts unpublished.
Firstout's former merchandising API was removed; publication now requires an
explicit operator-approved selection of existing, priced source SKUs. Do not
publish all inventory or restore the removed API to fill an empty shop.
See [`docs/catalogue-checkout-verification.md`](docs/catalogue-checkout-verification.md)
for the source-feed checks and isolated checkout walkthrough.

Run Medusa migrations and the first-time bootstrap script before the source sync.
DasKasas supports guest checkout for collection and configured
Gauteng delivery. It applies the configured South African VAT rate to
VAT-inclusive ZAR prices and calculates delivery from server-owned zone/rate
configuration. The approved delivery policy shows the VAT-inclusive Johannesburg rate of
R1,100 and Pretoria rate of R1,300. Configure the matching zone coverage and
rates on the commerce server before taking delivery orders. The included
payment provider is a deterministic local test simulator that takes no real payments.
The paid-order handoff to Firstout is implemented, but the dedicated Firstout
Ops credential and live hosted round-trip are not yet verified.

Card payments and refunds use Paystack hosted checkout through DasKasas's own
Medusa provider. It stays disabled until `PAYSTACK_SECRET_KEY` and
`PAYSTACK_WEBHOOK_SECRET` are set; a live key also needs
`PAYSTACK_LIVE_ENABLED=true`. The `/hooks/paystack` webhook needs a narrowly
reachable commerce ingress. No Paystack account exists yet, so the integration
is tested against the documented API with mocked HTTP and the test-mode
purchase walkthrough remains outstanding. See
[`docs/paystack-checkout.md`](docs/paystack-checkout.md). The earlier Peach
integration never went live and has been removed.

For local development, use independent Firstout and Medusa PostgreSQL databases
and a Redis instance. Copy each `.env.example` to a local `.env`, then set a
disposable Firstout machine token and its Team UUID on both sides. Bind
`OPS_COMMERCE_ALLOWED_HOST` to the hostname used by `FIRSTOUT_OPS_URL`.
The local `.env` files are git-ignored, and so is `commerce/static/`, where
local Medusa file storage writes synced product photos; only the
`.env.example` files are committed.

```bash
cd apps/storefront/commerce
npx medusa db:migrate
npx medusa exec ./src/scripts/bootstrap-storefront.ts
npx medusa exec ./src/scripts/sync-firstout.ts
npm run dev
```

The bootstrap creates a publishable key; copy it from Medusa Admin into the
DasKasas web environment. Start `npm run dev` in `apps/storefront/web` and
visit `http://localhost:3004`. The sync job repeats every minute by default.
[Firstout notifications](docs/catalogue-events.md) can also trigger a sync
after a change. Both paths use the Redis-backed Medusa lock and reject older
source revisions. Keep the machine token only in server environments.

To verify the live boundary, set `STOREFRONT_TEST_SKU_ID` to a published SKU UUID,
then run `npx nx run daskasas-commerce:integration` and
`npx nx run daskasas-web:e2e`. The integration target checks the real Ops
and Medusa APIs, including price/stock parity, field allowlisting, and denial
of a bad service token. The browser target checks navigation and direct 404s.
The Firstout database-backed isolation test is in
`apps/firstout/backend/tests/it/ops_commerce_catalogue.rs`.

For bag and hold development, set the same server-only `STOREFRONT_BFF_SECRET`
(at least 32 characters) in commerce and web. Browser cart identity is a signed,
httpOnly cookie; Medusa's cart API requires the BFF secret even when a cart ID
is known. `STOREFRONT_SYNC_CRON` overrides the schedule. With notifications
enabled and the default stock age limit, reconciliation runs every two minutes.
`STOREFRONT_AVAILABILITY_MAX_AGE_SECONDS` defaults to 300 and
`STOREFRONT_HOLD_TTL_SECONDS` defaults to 1200. Add-to-bag does not reserve stock;
continuing from the bag reserves it until expiry or cancellation. The expired
hold job checks every minute. Stale source data preserves the bag but blocks a
new hold. The operational acknowledgement and pending paid-commitment contract
is described in `../firstout/backend/docs/ops_commerce_availability.md`.

Configure `STOREFRONT_VAT_RATE_PERCENT` on the commerce server (defaults to
15) and set `STOREFRONT_GAUTENG_DELIVERY_ZONES` only after operations approves
each zone and rate. Its JSON entries have an `id`, `name`, non-empty
`cities`, optional `suburbs` and four-digit `postal_codes`, and
`rate_zar`. With no zones configured, delivery is unavailable and free
collection remains available.

The test payment provider is unavailable on public production or hosted
deployments, even if `NODE_ENV` is misconfigured. For local checkout QA only,
set `STOREFRONT_TEST_PAYMENT_ENABLED=true` and
`STOREFRONT_RUNTIME_KIND=local` in the commerce environment while Medusa runs
with `NODE_ENV=development` and `HOST=127.0.0.1`, then rerun the bootstrap.
The npm `dev` and `start` scripts pass `--host 127.0.0.1` explicitly. Direct
Medusa server commands must also specify a single loopback `--host`/`-H`; public,
duplicate, or ambiguous bind options reject test-payment activation.
The database, Redis, public shop URL, all CORS origins, and any Firstout Ops URL
must use loopback hosts; the local values in `commerce/.env.example` satisfy this
contract. Missing or public addresses are treated as hosted. Local database URLs
must be free of query parameters and fragments: connection options can override
the parsed loopback host. Keep test payment off in Railway. The supported
commerce image carries a root-owned hosted marker
outside the writable app directory, so runtime environment changes cannot enable
simulated payments in a release image. This is a release-artifact control, not a
claim to detect arbitrary proxies exposing a local development server.
Checkout preparation persists an order-confirmation capability before
returning the payment session; only its hash is stored with the cart and paid
order, and the browser receives the capability in an httpOnly cookie. A paid
callback can create the order after the browser closes, and duplicate events
are idempotent. The server checks the source price, availability, and delivery
rate before creating a payment session; that displayed quote is then locked
for the test payment attempt. Final order creation independently reserves the
stock or records a paid exception if it can no longer do so.

For live checkout QA, use a disposable local Medusa database and a published
test SKU. Name its database `daskasas_checkout_<fixture>` and set
`STOREFRONT_LOCAL_CHECKOUT_QA=true`; the suite rejects remote web/commerce/database
targets and unrelated databases before opening a connection or changing a cart.
Set `STOREFRONT_TEST_CHECKOUT_SKU_ID` in the Playwright process,
along with its public Medusa key, the BFF secret, and the same disposable
Medusa `DATABASE_URL`. Configure a disposable zone and provide
`STOREFRONT_TEST_DELIVERY_CITY`, `STOREFRONT_TEST_DELIVERY_SUBURB`, and
`STOREFRONT_TEST_DELIVERY_POSTAL_CODE` for its address. Run
`npx playwright test --config playwright.config.ts e2e/checkout.spec.ts` from
`apps/storefront/web`. See `docs/747-live-walkthrough.md` for the exercised
success, recovery, delivery, and database assertions.

For the bag browser test, set `STOREFRONT_TEST_BAG_MULTI_SKU_ID` to a published
SKU with at least two units and `STOREFRONT_TEST_LAST_UNIT_SKU_ID` to one with
exactly one free unit. Set `STOREFRONT_TEST_MEDUSA_PUBLISHABLE_KEY` to the local
public key to test direct cart denial. Run `npx nx run daskasas-web:e2e`
against the disposable live stack. See `docs/746-live-walkthrough.md`.

DasKasas uses published Medusa Store API products. The home page
leads to `/shop` and its category pages, `/shop/<handle>`. Shop all keeps
category, price, availability and sort in the URL. Product cards let shoppers
swipe or use arrow controls to browse the displayed variant’s photos.
Product pages show the selected variant's
price, stock or order lead time, gallery, dimensions, material and care. Medusa
Admin owns the merchandising details described in `commerce/MERCHANDISING.md`.
Firstout decides which pieces are on the shop and in which category: with
`OPS_COMMERCE_AUTO_PUBLISH_ENABLED=true` on `firstout-api`, every photographed
SKU in a mapped Firstout category that staff have not hidden ("Hide from shop")
is synced, and the sync assigns its category. The rule, the mapping and the
go-live order are in `commerce/MERCHANDISING.md`.

Some pieces are sold only in batches: Firstout's "Sold in multiples of" and
"Minimum quantity" arrive through the feed opt-in `include_sell_rules=true` and
are stored as Medusa variant metadata `sell_multiple` and `min_quantity`
(positive integers; absent means 1). The product page works from the piece's
total already in the bag: it offers only quantities that keep that total on the
rule, stepping by the multiple, and caps them at the available stock rounded
down to the multiple (with two chairs of a pair-sold piece in the bag and a
minimum of 4, and eight available, it offers 2 to 6). Under the price, a muted line makes the batch
plain, for example "R 2 450,00 each · sold in pairs · R 4 900,00 per pair", or
"… · minimum 4 · from R 9 800,00" when the minimum is larger than the multiple;
it wraps only between its parts. A piece whose stock or made-to-order capacity
cannot cover the minimum reads "Not available to order" on the product page,
is `OutOfStock` in structured data, has Add to bag disabled, and no longer
counts as in stock for listing cards and the availability filter. The bag and drawer stepper uses the same step
and never drops below the minimum; removing the line is the way down. Commerce
refuses an off-rule quantity before payment: adding or changing a line returns
HTTP 400 ("This piece is sold in pairs." for a multiple of 2, "This piece is
sold in sets of 3." otherwise, "The minimum order for this piece is 4."), which
the bag shows verbatim, and the checkout hold turns an off-rule bag into a
review. Cart completion does not check, and Firstout records a paid order
whatever its quantities. The Paystack webhook does re-run the checkout hold
after payment, so a rule tightened between payment start and the webhook makes
that cart a paid exception for staff rather than an order. Product JSON-LD adds
`eligibleQuantity` when the minimum is above 1. Listing cards still show the
unit price. The `Stepper` in `libs/ui`
takes an optional `step` (default 1) for this.
Set `NEXT_PUBLIC_BASE_URL` in the web environment to the site's public origin
before launch; canonical links use it. Page metadata permits indexing only
when the reviewed owner policy document exists
(`currentCustomerPolicies()` in `web/src/lib/customer-policies.ts`) and the Railway
production environment uses an HTTPS origin, `STOREFRONT_PRIVATE_PREVIEW=off`
and `STOREFRONT_INDEXING_ENABLED=true`. Private preview requires Basic Auth
and adds a no-index response header to every route. Account and checkout
pages remain excluded from indexing.

For discovery browser coverage, publish a representative SKU, a draft SKU,
and a two-variant group in a disposable local environment. Set
`STOREFRONT_TEST_SKU_ID`, `STOREFRONT_TEST_DRAFT_SKU_ID`, and
`STOREFRONT_TEST_GROUP_HANDLE`, then run
`npx nx run daskasas-web:e2e`. The tests skip fixture-dependent cases when
their corresponding IDs are absent.

## Storefront UI foundation

DasKasas customizes the repository's `@f0rge/ui` components, built
with [shadcn/ui](https://ui.shadcn.com/) and [Base UI](https://base-ui.com/).
Both are free under the MIT license ([shadcn/ui license](https://github.com/shadcn-ui/ui/blob/main/LICENSE.md),
[Base UI license](https://github.com/mui/base-ui/blob/master/LICENSE)); the mobile
menu uses the shared Sheet and purchase actions use the shared Button. New app-local
primitive copies or a second component engine are unnecessary.

`web/src/app/style.css` defines the neutral palette of the approved mockup
(`docs/mockup-2026-11-21`, F0rge/f0rge#1000) and imports the shared semantic token
map plus the animation CSS (`tw-animate-css`, `shadcn/tailwind.css`) the shared
primitives use. Rebuilt pages use Tailwind utilities only; the remaining legacy rules
apply to pages wrapped in `.content` until each is rebuilt. Tailwind generates the shared kit's
utilities through `web/postcss.config.mjs`; `tailwindcss` and `@tailwindcss/postcss`
are declared at the existing locked 4.3.2 versions in this workspace.
Typography uses a local system sans-serif stack, without a remote font
request. The wordmark uses the bundled Instrument Serif. The approved homepage and
category photos live under `web/public/merchandising/`. Catalogue cards show the piece's name
in place of a missing photo. The local demo assets
are not substituted for live merchandise. Showroom facts in the footer and on the
home page come from `web/src/lib/showroom.ts`, not the owner policy document.
`/collections` and `/support` permanently redirect to `/shop` and `/help`.

A translucent sticky header keeps navigation available while scrolling. One-time
section reveals, a short gallery fade and gentle card lift add feedback without a
motion dependency. Content remains visible before JavaScript loads, focus cancels
section motion, and reduced-motion preferences disable these animations.

## Railway hosting

The isolated private-preview build, server-only access credentials, cost
estimate, verification steps, and recovery procedure are documented in
[`docs/759-private-hosting.md`](docs/759-private-hosting.md). The checked-in
Dockerfiles and the deploy blocks in `web/project.json` and `commerce/project.json`
belong to the existing DasKasas project (App `daskasas`). A reviewed merge to
`main` that affects them releases both services. Do not point them at the
Firstout or Marrow Railway projects.

## Optional analytics

Optional DasKasas analytics stays off until a visitor accepts it. The browser
adapter sends typed browsing and commerce events to PostHog Cloud EU. Purchases
and refunds are emitted by the server confirmation path, once per opaque order
or refund id. The adapter does not use cookies, persistent identity,
autocapture, or session replay. Before enabling event analytics, use EU project
`292683`, disable GeoIP enrichment and IP retention, and set a USD 5 analytics
billing limit. Then set the public project token as
`NEXT_PUBLIC_POSTHOG_PROJECT_TOKEN`. The token is a public ingestion key, not
an API secret. Without it, the consent controls work but the adapter sends no
requests. Browser events on `https://daskasas.co.za` and
`https://www.daskasas.co.za` are tagged `production`. Other browser origins are
tagged `test`. Server outcomes use the DasKasas production storefront service
identity on Railway and otherwise default to `test`. The server honors
`NEXT_PUBLIC_STOREFRONT_ANALYTICS_ENV` when explicitly set and also supports
`STOREFRONT_RUNTIME_KIND=production` for deployments outside Railway.

The analytics browser test uses the named `STOREFRONT_ANALYTICS_E2E=true` opt-in,
the synthetic Medusa catalogue at `web/e2e/analytics-medusa-fixture.mjs`, and a
test-only public token while intercepting all EU ingestion requests in Playwright.
Start the fixture from `apps/storefront/web` with
`node e2e/analytics-medusa-fixture.mjs`. In a second terminal, start the app with
`MEDUSA_BACKEND_URL=http://127.0.0.1:9011 NEXT_PUBLIC_MEDUSA_PUBLISHABLE_KEY=pk_test_fixture NEXT_PUBLIC_POSTHOG_PROJECT_TOKEN=phc_test_fixture NEXT_PUBLIC_BASE_URL=http://localhost:3004 STOREFRONT_BFF_SECRET=<any 32+ characters> npm run dev -- --webpack`.
The fixture also keeps in-memory carts (no stock check), so `e2e/product.spec.ts`
can add to the bag; `navigation.spec.ts`, `product.spec.ts`, `listing.spec.ts`
(categories, availability filter, sort, counts) and `sell-rules.spec.ts` run
against it without further opt-in. For `sell-rules.spec.ts` the fixture serves
three unlisted pair-sold products, returned only for `handle` or `id` queries
so listing, analytics and related-piece counts are unchanged: Pella Dining Chair
(R 2 450, five in stock), Pella Counter Stool (R 1 850, one in stock) and Pella
Side Chair (R 1 990, minimum 4, nine in stock). The spec covers stepping and the
stock cap on the product page, "Not available to order" with the "cannot cover
the minimum" message, a minimum above the batch size, a bag already off the rule,
bag stepping, and an unchanged piece without rules.
The sub-category shelf specs in `listing.spec.ts` need a second fixture run:
start it with `STOREFRONT_TEST_SUBCATEGORIES=true node e2e/analytics-medusa-fixture.mjs`
and run `STOREFRONT_TEST_SUBCATEGORIES=true npx playwright test --config playwright.config.ts e2e/listing.spec.ts -g "sub-category shelves"`.
It is separate because the extra Dining Room pieces change counts other specs assert.
Then run `STOREFRONT_ANALYTICS_E2E=true npx playwright test --config playwright.config.ts e2e/analytics.spec.ts`.
The test-only token is safe only because the browser test intercepts ingestion;
do not use it for live browsing or a production PostHog project. The tests verify
reject/withdraw behavior, event allowlists, and active-time summaries without
contacting PostHog. Once the EU test project exists, create these initial
saved reports in its UI: accepted page views by `page_key` and campaign; product
impressions and selections by `surface` and `product_id`; search-result count
by `availability` and `sort_order`; and product attention by
`active_seconds` and `product_id`. Label each report that consented visitors are
not a census, and keep denominators on the same consent scope. Search text and
full URLs are intentionally not captured, so reports cannot break them down by
query string. See `docs/757-consented-measurement.md` and
`docs/758-purchase-funnels.md`.
