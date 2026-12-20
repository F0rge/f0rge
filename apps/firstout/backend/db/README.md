# Firstout database migrations (Diesel)

`migrations/00000000000000_baseline/up.sql` creates an empty Firstout database that is identical to
what the last Python release built at Alembic head `153_home_page`. It includes
tables, constraints, indexes, the `citext` and `pg_trgm` extensions, three trigger functions and
their triggers, the `organisation_isolation` policies, and the reference rows the Alembic chain
inserts (home team, locations and floor bins, chart of accounts, category maps, SKU categories,
materials, roles and role permissions). `down.sql` refuses: a release never downgrades a database.

## What the baseline does not contain

| Not in `up.sql` | Who does it |
|---|---|
| `alembic_version`, and any row in `release_migration_receipts` | The old table stays in production until it is retired. `release` writes receipts. |
| Roles and passwords | The operator, once per cluster. |
| Grants to the runtime role | The operator once, for every table. `release` repeats those on the tables added since. |
| `ENABLE` / `FORCE ROW LEVEL SECURITY` | `operator tenant-cutover activate`. |

**The baseline alone does not isolate tenants.** Policies do nothing until RLS is enabled, and the
table owner ignores them until RLS is forced. Run this as the owner after migrating:

```sql
DO $$
DECLARE t text;
BEGIN
    FOR t IN
        SELECT c.relname FROM pg_class c
        WHERE c.relnamespace = 'public'::regnamespace AND c.relkind = 'r'
          AND c.relname NOT IN ('users', 'memberships')
          AND EXISTS (SELECT 1 FROM pg_attribute a WHERE a.attrelid = c.oid AND a.attname = 'team_id')
        ORDER BY 1
    LOOP
        EXECUTE format('ALTER TABLE public.%I ENABLE ROW LEVEL SECURITY', t);
        EXECUTE format('ALTER TABLE public.%I FORCE ROW LEVEL SECURITY', t);
    END LOOP;
END $$;
```

`operator tenant-cutover activate` does this after checking the runtime role, its grants and the
policies.

## The release

`src/bin/release.rs` runs before the host promotes an image. It proves that the owner's and the
server's addresses reach one database, takes the lock Python's release took, and then does
everything in one transaction: migrations, the receipt of this commit, read-only access to the
version tables for the server's role, and the grants on newer tables. It prints one line of JSON;
`refused` means nothing changed. `src/domain/release.rs` decides from the two version tables:

| Diesel's table | `alembic_version` | Other tables | What happens |
|---|---|---|---|
| has the baseline | absent, or exactly `153_home_page` | any | Pending migrations run |
| has the baseline | anything else | any | Refused: Alembic ran after the handoff |
| has a version this image lacks | any | any | Refused: the database is ahead |
| absent or empty | exactly `153_home_page` | some | **Handoff**: the baseline is recorded, not run |
| absent or empty | an older revision | any | Refused: investigate the existing schema under a separately authorized migration plan |
| absent or empty | unknown, none or several | any | Refused |
| absent or empty | absent | some | Refused: unknown database |
| absent or empty | absent | none | Refused unless initializing the schema in an existing empty database |

Create an empty database named `firstout_cd_test_*` before running `--bootstrap-test-database`.
Point the owner and runtime connections at that same database. Provide the full 40-character
Git SHA in the process environment as `SOURCE_COMMIT` (the image already sets it).
This mode initializes the schema, grants and release receipt. The runtime prefers `DIRECT_DATABASE_URL`
over `DATABASE_URL`. Set `MIGRATION_DATABASE_URL` in the process environment to use a separate
owner connection. Otherwise migrations use the runtime connection.

`--schema-only` builds the
schema of a local database and of the image check: one owner, no receipt, no grants, so the server on
it never reports ready. It refuses the handoff, because without the grants step the server's role
could write Diesel's version table. Preserve an existing Alembic volume and select a fresh database for local schema setup.

**Adding a migration.** Add its folder, then its entry in `release_policy.json`: the SHA-256 of
`up.sql`, the new `target_revision`, and `automatic`, which is true only when a release may run it
without an operator. Never edit a released migration. A new table goes into `GRANTED_TABLES` in
`src/infrastructure/db/migrations.rs`.

A later migration that adds a tenant table must create its `organisation_isolation` policy and, when
RLS is already active on the other tables, enable and force it too.

## Firstout cutover

The [Firstout exception to P-046](../../../../docs/adr/delivery.md#p-046) keeps commit tags and pins API and frontend deployments by digest. Use `repository:commit@digest` for new deployments. Verify both digests against the intended commit. A rolling release can leave a tag-only source in place when the healthy serving deployment is still the latest, has not changed since preflight and matches the approved commit and digest. For rollback, use the verified serving image even if a failed attempt changed the configured source. A moved or missing tag must never select a different image during recovery. Approval of this policy grants no permission to change production.

Before approving the reviewed squash merge, verify the Railway environment and the live Python API and paired frontend. Record their shared, successful `main` commit and OCI manifest digests in the Firstout GitHub environment as `FIRSTOUT_PYTHON_RECOVERY_COMMIT`, `FIRSTOUT_PYTHON_API_DIGEST` and `FIRSTOUT_PYTHON_FRONTEND_DIGEST`. Validate the database schema, Alembic head, receipts, roles and grants, then complete the [provider rehearsal](#provider-rehearsal).

Prove the old workflow credential boundary before the merge. This workflow uses the distinct `FIRSTOUT_RAILWAY_TOKEN` secret. Under separately authorized operations, drain or cancel older Firstout jobs, revoke every old provider credential reachable by historical Firstout workflows, and remove the old Firstout secret or inherited access at all applicable scopes. Check the original CI and CD rerun routes against that boundary. Historical workflow code and eligibility are unaffected by this change.

The first automatic run of the squash commit that increments `runtimeTransition` can cross from the approved Python pair to Rust. The commit SHA comes from GitHub after the merge. Automatic CD takes the two Rust digests from the image pushes of that same CI attempt. Other pushes, manual Rust dispatches and reruns cannot cross. Existing Rust releases roll once the controller can attribute the running API and frontend to Rust. The Firstout controller requires an already deployed, attributable pair. Provider setup for a fresh environment is separate.

Before that merge, clear **both** the main CI queue and the Firstout CD queue, including older reruns, and coordinate with anyone merging to main or dispatching Firstout. Keep subsequent pushes and dispatches clear until the eligible run has passed both queues and its result is known. Each queue can replace a pending run. A subsequent main push can supersede CI before it produces the image receipts. A newer release request can supersede the pending Firstout CD job even after the correct CI run finishes. If either happens, inspect the exact approved SHA and confirm whether it mutated Railway. Once the outcome is known, a skipped or failed cutover requires renewed preflight and a fresh reviewed generation increment on main.

An ordinary Rust **failed-jobs-only** rerun can leave the successful image push on an earlier attempt. CD requires both receipts from its own attempt and fails before a Railway mutation when they are missing. If the deployed pair and any previous mutation are reconciled, rerun the **entire** ordinary CI workflow so both Firstout image pushes record fresh receipts for the same commit and new run attempt. The ordinary Rust retry rule does not authorize another Python-to-Rust attempt.

## Going back to Python

The recovery window ends when Firstout applies a Diesel migration beyond the baseline, when Alembic changes, or when Python compatibility with data written by Rust is no longer established. Recovery changes the API and frontend images without running migrations or downgrading the database.

For a separately authorized recovery, check the deployed Rust commit, fresh schema/role evidence, both pinned Python Artifacts, and the known-good commands. In particular, verify the live Alembic marker is still exactly `153_home_page`, Diesel has only the baseline, and Python can read any relevant Rust-written records. Recheck that the paired Rust frontend runs the same commit, both services are healthy, and Railway can pull both the target and current image digests. Drain earlier CD jobs and exclude concurrent provider changes. Set the two SHA values from the verified release pair and dispatch the current `main` workflow:

```bash
gh workflow run cd.yml --ref main -f app=firstout \
  -f commit="$APPROVED_PYTHON_SHA" -f recover_from="$RUNNING_RUST_SHA"
```

Leave the Rust API running before dispatch. CD verifies the input, trusted first-parent history, both live deployments and image digests, and the Rust readiness receipt for the baseline before touching either service. It removes the API deployment and waits for the deployment ID to reach `REMOVED` and for the active set to clear. It starts the digest-pinned Python API with its Uvicorn command, then releases the pinned Python-era frontend with its standalone Node command. Both must pass their health checks. A failed recovery tries to restore the saved Rust deployment pair with migrations suppressed, applying the same API writer fence. A failed frontend with an empty latest pointer can be recovered when the exact candidate is confirmed removed and the original frontend is still the sole healthy deployment. After success, check readiness and the agreed business probes.

If CD reports incomplete recovery, pause additional Firstout releases and reconcile the reported deployment IDs, the requested image digests, the configured source and the actual active set for both services. A frontend request may become visible after CD exits. CD leaves the verified new API in place when the frontend cannot be reconciled, so a late frontend start does not undo an API restoration. A mixed pair can still persist. After obtaining separate authorization, trace the pending mutation to a deployment or obtain an authoritative provider outcome. Wait for the pair to settle or cancel the identified candidate and verify terminal state. Restore the selected known-good pair only after that outcome is established. Before changing API runtimes, verify termination of every old writer by exact deployment ID. Confirm both served Artifact digests and health after convergence. If provider state cannot prove the outcome, keep the second runtime down and escalate the incident.

### Provider rehearsal

Before cutover, prove on an authorized equivalent setup that the production credential class can read the deployment snapshot and active set and remove, patch and redeploy the necessary deployments. Confirm that `REMOVED` plus an empty active set means every writer is gone, and check its timing after a lost response. Verify that Railway preserves the `repository:commit@sha256:digest` source identity, reports the registry digest and command snapshot, and that redeploying a removed digest-pinned deployment with empty pre-deploy settings works. Include the omitted pre-deploy field, an already removed candidate with a null latest pointer, and a delayed frontend start. For an OCI index, the controller accepts the pinned index digest and its registry-verified Linux amd64 child. For a direct manifest, it accepts its exact verified digest. Rehearse a rolling retry of the same pinned target with a terminal failed latest and the older deployment still serving. Confirm redeploy returns a new deployment for the expected commands, and that restoration suppresses migrations. The local simulation supplies expected behavior. Provider verification and the read-only production database checks remain separate.

## If Alembic gained a revision

The automated Python recovery window is closed. The controller recognizes `153_home_page` explicitly. A later Alembic revision or Diesel history beyond the baseline requires a separately approved data and release plan. Leave both version tables intact. Reproduce the actual schema and receipts on an isolated PostgreSQL 18 database, compare against the reviewed baseline, and verify forward and rollback compatibility. Any new handoff must update and review the Rust migration policy, the CD classifier and its pins together before exposing another writer. Ordinary dispatch cannot release a later Python revision.

## Regenerating `schema.rs`

Never edit `schema/src/lib.rs` by hand. It is written by the Diesel CLI
(`cargo install diesel_cli --version '~2.3' --locked --no-default-features --features postgres`,
with `PQ_LIB_DIR=/opt/homebrew/opt/libpq/lib` on macOS). From `apps/firstout/backend`, against an
empty scratch database:

```bash
DATABASE_URL=postgres://postgres:postgres@127.0.0.1:55432/<scratch> diesel migration run
```

That applies `db/migrations` and rewrites the file. The widest table (`skus`) has 53 columns, so the
crate needs Diesel's `64-column-tables` feature. The CLI warns that
`tenant_invitations.approved_keys` is `varchar[]`: reading and writing it works, comparing it with
`eq` fails in PostgreSQL.

## How the baseline was produced

1. In an empty database named `firstout_cd_test_*`, run the Python release with separate owner and
   runtime URLs: `python -m app.commands.release_migrate --bootstrap-test-database`.
2. Dump it with the PostgreSQL 18 `pg_dump`:
   `--schema-only --no-owner --no-privileges --exclude-table=public.alembic_version`.
3. Drop comments, `\restrict`, `SET` lines, the `search_path` call (it would break Diesel's own
   unqualified statements later in the session) and `COMMENT ON EXTENSION`.
4. Rewrite `(col)::text = ANY ((ARRAY[...])::text[])` back to `col IN (...)`. PostgreSQL parses its
   own printed form into a different expression, so without this the dumps differ.
5. Add the reference rows. Ids are random and timestamps are the install time, as in Python; the five
   role ids are fixed `uuid5` values.

Proof: the schema dump of a database built from `up.sql` equals the reference dump byte for byte,
and the seeded rows are equal after masking random ids and timestamps.
