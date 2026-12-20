---
status: proposed
date: 2026-12-20
decided-by: Leo asked for the port (2026-12-19); the choices below were made while doing it
---

# The backend is Rust

Firstout's API was a Python one (FastAPI, SQLAlchemy, Alembic). [P-011](../../../../docs/adr/backend.md#p-011) asks existing Python backends to move to Rust gradually. This one moved in one change, because two backends writing one set of books is worse than either. The Python API and its tests define the compatibility target. Paired tests compare both implementations. The purchase-order rules below address cases where the old result depended on line order.

- **Diesel stays synchronous.** [P-013](../../../../docs/adr/backend.md#p-013) names asynchronous Diesel as the planned direction. Not now: a request does all its database work in one transaction on a blocking thread, which is what the rules about locks, row-level security settings and commits need, and a pool of connections already limits how much runs at once. Asynchronous Diesel would add a second pool and runtime behaviour to prove, and save threads the shop does not run out of. The seam is `Db::tx`; business code never sees a pool. Review this if requests start to wait for threads rather than for PostgreSQL.
- **Errors keep the `{"detail": …}` format**, with FastAPI's 422 list. [P-022](../../../../docs/adr/api.md#p-022) wants one format for every API. The frontend, the DasKasas commerce service and MCP clients read this one today, so changing it is a change for them and not part of a port.
- **The generated tables are a crate of their own**, `firstout-schema`. Diesel's table types for 100 tables take most of a build. In their own crate they compile once, and a change to the code does not compile them again. Both crates share one `Cargo.lock`. Nobody edits `schema/src/lib.rs` by hand.
- **HEIC and AVIF photos are read with libheif**, because iPhones send them and the Python accepted them. It is the one C library beside libpq. It decodes files from outside, so uploads are size-limited, decoding has a memory budget, and the image takes libheif from Debian's security updates.
- **Migrations are Diesel's, from one baseline** that equals Alembic's head `153_home_page`. The first Rust release does not run it on the live database; it checks `alembic_version` and records the baseline. `alembic_version` stays until a later release retires it. How, and how to go back: [`backend/db/README.md`](../../backend/db/README.md).
- **Python and Rust must never write at the same time.** When both ran, Python marked orders failed that Rust had already imported. The proposed `runtimeTransition` release path verifies the running deployments and their immutable artifacts. The initial automatic run of the reviewed main commit that increments the transition generation can cross from Python. Python recovery has separate admission. It waits for the old API to be removed before crossing runtimes in either direction, including recovery. That transition incurs downtime from teardown until the replacement passes health checks. Rust-to-Rust releases keep their usual overlap. The outage and provider capability still need rehearsal. [Recovery runbook](../../backend/db/README.md#going-back-to-python)
- **The contract comes from the Rust code.** `openapi.json` is exported and the frontend's types are generated from it. The last contract of the Python is kept as a frozen file, and a test compares the two.

## Purchase-order amounts

Two otherwise identical orders could receive different approval decisions when PostgreSQL returned the lines in different orders. Rounding a running subtotal could hide a small amount above the limit.

**Approval.** When a limit is configured, compare the unrounded rand amount with the limit. Equality passes this check. The existing `users.manage` permission bypasses the limit at both steps.

- **Creation.** Sum quantity times the entered factory price for each line before rounding prices for storage. For foreign suppliers, use the latest positive rate stored for that supplier. If the limit applies and the total exceeds it or the rate is missing, create the order with HTTP 201 and status `pending_approval`. An explicit request for approval or a missing SKU can still require approval independently.
- **Landing.** Take the larger of the stored lines’ factory subtotal and the original submitted factory bill. Use the factory bill currency, which defaults to the supplier currency. For a foreign currency, multiply by the submitted positive exchange rate without rounding. If the limit applies and the total exceeds it, return HTTP 409 and leave the order unchanged.

**Allocation.** Sum the exact factory values, then round the subtotal once as needed to 28 significant digits, using half-even rounding. Use that precision for foreign bill conversion and line arithmetic. Divide the combined factory, freight and clearance cost among the lines by factory value, then divide each share by its quantity. Round each positive unit cost to four decimal places for storage, with ties rounded up. In an eight-line regression case the stored cost is R0.0101 where Python stored R0.0100. The cost on receipt and in the cost history is the same in both line orders.

**Response compatibility.** An immediate response can carry `3.00E+6` where a fresh read returns `3000000.0000`. Both versions of the OpenAPI contract use a fixed-point pattern that rejects five successful scientific-notation values in the regression cases. A replay with a stubbed network response verified the staff transport and amount cells with both generated clients. Clients that enforce the pattern can reject those responses.

## Other intentional differences from Python

### Request handling

- A request with a malformed form from someone who may not make it is answered 401 or 403, not 400: the caller is checked before the body is read.
- A colleague disabled while their photo upload waits for a lock is refused. The Python saved the photo.
- The name of a staff-only price list no longer appears on a customer's documents, and a malformed internal pricing note stays off invoices, credit notes, quotes and portal answers.
- The landing form limits nonzero amounts and rates to 29 whole digits and 16,383 fractional places before applying the storage constraints. A submitted exchange rate of `1e-16384` returns HTTP 422 where Python returned HTTP 500. For valid inputs yielding a unit cost of `3E-16384` or `3E-16385`, Rust returns the calculated cost and stores `0.0000`. Python failed to encode those calculated costs and returned HTTP 500.
- Before uploading any landing PDFs, check that each original bill in its own currency rounds to a positive amount within the four-place database column’s range. If a bill rounds to zero or exceeds that range, the request still returns HTTP 500. This check prevents those two errors from leaving unattached PDFs.
- Signed webhooks with `NaN`, a byte order mark or excessive nesting are refused. JSON bodies must be UTF-8.

### Concurrent requests

- Two first sales at the same moment both complete. The Python saved one invoice and payment without its pick and answered 500. The price: the settings row exists even when the first sale is refused, and a basket priced before that row existed can be asked to confirm its price once.

### Response details

- Some decimals carry the column's scale (`500.00`, not `500`) in answers to creating a quote or layby and accepting a quote.
- `created_at` values within one request rise; the Python gave one request one time.
- Some integer fields have narrower ranges than their Python equivalents. A discount typed `1e1` is stored as `10`.
- Average costs under R0.10 show fewer decimals. Some lists whose order the Python left open have a fixed order.

Some existing errors remain possible, including a 500 when concurrent requests create the same account code.
