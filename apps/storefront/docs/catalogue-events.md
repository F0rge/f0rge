# Firstout catalogue notifications

Firstout records one pending change per business in PostgreSQL. Stock, reservations,
prices, catalogue edits and publication changes update this record in the same
transaction as the edit. A rollback leaves the previous record intact. Several
edits can share one delivery because Medusa always reads the latest catalogue.

When enabled, each Firstout API process checks its configured Ops company's
pending record every five seconds. It releases the database connection before
sending an empty HTTPS
`POST /hooks/firstout/catalogue` to commerce. The request carries a dedicated
bearer credential, `X-Ops-Company-ID` and a UUID in `X-Firstout-Event-ID`.
Medusa validates these before fetching the catalogue from the existing Ops API.
The same locks and stock checks apply to scheduled and event-driven syncs.

HTTP 204 acknowledges a completed sync. Firstout deletes only the matching
company and event ID, so a change made during delivery remains pending.
Delivery is at least once. The receiver remembers the most recent success in
each process. A restart or another replica can cause another authoritative read.

At the default stock age limit, enabling notifications reduces scheduled reads
from 60 to 30 per hour. Each delivered change adds a full sync. Above 30 extra
syncs per hour the total can exceed the old schedule. Compare sync counts,
duration, retries and resource usage during quiet and busy hours after activation.

## Release and activation

1. Confirm Firstout is already running the Rust API and frontend pair and the
   baseline release receipt is healthy. This is a later Diesel migration.
   The [runtime transition guard](../../../.github/deploy/firstout-transition.mjs)
   prevents combining it with the Python cutover. Applying it closes the
   automated Python recovery path. Retain the prior Rust pair for recovery.
2. Deploy both apps with notifications disabled. The migration can safely retain
   a pending event while the sender is off. The existing one-minute sync continues.
   The first sync reapplies prices once for variants missing the source price
   metadata. Later syncs detect a change in the tax-inclusive price even if
   the SKU revision stays the same. Commerce's separate VAT breakdown setting
   (`STOREFRONT_VAT_RATE_PERCENT`) remains unchanged.
3. During an authorised configuration change, put a new random secret of at
   least 32 visible ASCII characters without spaces in
   `FIRSTOUT_CATALOGUE_WEBHOOK_SECRET` on both backend services. Keep the existing
   Ops token separate. Verify that `FIRSTOUT_OPS_COMPANY_ID` in commerce is the
   canonical lowercase UUID configured by `OPS_COMMERCE_COMPANY_ID` in Firstout.
4. Allow the exact POST path through the commerce ingress. Keep other routes
   protected. Set `STOREFRONT_CATALOGUE_WEBHOOK_ORIGIN` on Firstout to the trusted
   commerce HTTPS origin without a path. Redirects are refused. Redeploy the
   receiver first, then the sender. Check for an acknowledgement and verify a
   subsequent authorised catalogue edit in the shop.
5. Keep `STOREFRONT_SYNC_CRON` at its existing value during activation if needed.
   An explicit value takes precedence. Removing the override with a valid receiver
   configuration uses a full sync every two minutes at the default five-minute
   freshness limit. Shorter windows below four minutes retain one-minute polling.
   Reconciliation handles missed changes, reservation expiry without a write and
   other time-based changes. Stale stock still blocks checkout.

## Failure and recovery

The sender waits up to 30 seconds for an acknowledgement. On failure it backs
off from 10 seconds to a maximum of two minutes and keeps the pending event.
Repeated warnings need investigation. Check the ingress path and configuration
for 404, separate credentials for 401 and the company binding for 403. A 503
can mean another notification is running or the sync failed. Check Ops API
availability and the scheduled job. Never log the bearer header.

To disable delivery, remove the origin and secret together from Firstout,
then remove the secret from commerce and restore the previous schedule.
Redeploy each service after changing its variables. The pending event can be
retried when notifications resume. Roll back images using the prior Rust pair
and previous commerce image if needed. Leave the additive schema in place.
