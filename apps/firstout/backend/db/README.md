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
| absent or empty | an older revision | any | Refused: release the last Python commit first |
| absent or empty | unknown, none or several | any | Refused |
| absent or empty | absent | some | Refused: unknown database |
| absent or empty | absent | none | Refused, unless told to create it |

`--bootstrap-test-database` creates a database named `firstout_cd_test_*`. `--schema-only` builds the
schema of a local database and of the image check: one owner, no receipt, no grants, so the server on
it never reports ready. It refuses the handoff, because without the grants step the server's role
could write Diesel's version table. Recreate a local database that Alembic built.

**Adding a migration.** Add its folder, then its entry in `release_policy.json`: the SHA-256 of
`up.sql`, the new `target_revision`, and `automatic`, which is true only when a release may run it
without an operator. Never edit a released migration. A new table goes into `GRANTED_TABLES` in
`src/infrastructure/db/migrations.rs`.

A later migration that adds a tenant table must create its `organisation_isolation` policy and, when
RLS is already active on the other tables, enable and force it too.

## Going back to Python

The recovery window ends when Firstout applies a Diesel migration beyond the baseline, when Alembic changes, or when Python compatibility with data written by Rust is no longer established. Recovery changes the API and frontend images without running migrations or downgrading the database.

Before enabling the transition, Leo verifies the Railway environment and both active Python-era service deployments. Record their shared, successful `main` commit and exact registry manifest digests in the Firstout GitHub environment as `FIRSTOUT_PYTHON_RECOVERY_COMMIT`, `FIRSTOUT_PYTHON_API_DIGEST` and `FIRSTOUT_PYTHON_FRONTEND_DIGEST`. Validate the database schema, Alembic head, roles and grants, then verify the pending [provider requirements](#provider-rehearsal). Set `FIRSTOUT_TRANSITION_APPROVED=true` only after that evidence is accepted. These variables are part of the proposed cutover policy.

For a separately authorized recovery, check the deployed Rust commit, fresh schema/role evidence, both pinned Python Artifacts, and the known-good commands. In particular, verify the live Alembic marker is still exactly `153_home_page`, Diesel has only the baseline, and Python can read any relevant Rust-written records. Recheck that the paired Rust frontend runs the same commit, both services are healthy, and Railway can pull both the target and current image digests. Prevent concurrent provider changes while CD runs. From the current `main` workflow, dispatch:

```bash
gh workflow run cd.yml --ref main -f app=firstout \
  -f commit=<approved-python-sha> -f recover_from=<running-rust-sha>
```

Leave the Rust API running before dispatch. CD verifies the input, trusted first-parent history, both live deployments and image digests, and the Rust readiness receipt for the baseline before touching either service. It removes the API deployment and waits for the deployment ID to reach `REMOVED` and for the active set to clear. It starts the digest-pinned Python API with its Uvicorn command, then releases the pinned Python-era frontend with its standalone Node command. Both must pass their health checks. A failed recovery tries to restore the saved Rust deployment pair with migrations suppressed, applying the same API writer fence. After success, check readiness and the agreed business probes.

If CD reports incomplete recovery or an unresolved mutation, inspect the reported deployment IDs, configured image, actual active deployments and request outcome before another dispatch or provider action. Keep the second runtime down until the first is confirmed gone. An ambiguous request that did not become observable within the wait can require provider intervention. Any direct provider recovery needs separate authorization.

### Provider rehearsal

Before cutover, prove on an authorized equivalent setup that the production credential class can read the deployment snapshot and active set and remove, patch and redeploy the necessary deployments. Confirm that `REMOVED` plus an empty active set means every writer is gone, and check its timing after a lost response. Verify that Railway preserves the `repository:commit@sha256:digest` source identity, reports the matching registry digest and deployment command snapshot, and that redeploying a removed digest-pinned deployment with empty pre-deploy settings works. The local simulation supplies expected behavior. Provider verification and the read-only production database checks remain separate.

## If Alembic gained a revision

This happens only after a fallback to Python that added a revision. Every Rust release then answers `"Alembic changed this database after the handoff"`. The database
is undamaged and Python keeps serving. Do not edit either version table and do not drop Diesel's: the
release then refuses for another reason. Bring the baseline up to that revision instead.

This is the only reason to edit a released migration, and only while `alembic_version` exists.
**Once that table is retired, never do this**: a database with the old baseline would count as current
and lack the new schema.

The example adds `154_example`. `$SCRATCH` is a disposable PostgreSQL 18, never a deployed database.
Run everything in one shell, from `apps/firstout/backend`, with PostgreSQL 18's `psql` and `pg_dump`.

1. After a fallback, look at the deployed database (read-only, with Leo's authorisation):

   ```bash
   psql "$MIGRATION_DATABASE_URL" -Atc "SELECT 'diesel', version FROM __diesel_schema_migrations
     UNION ALL SELECT 'alembic', version_num FROM alembic_version"
   ```

   It must print exactly `diesel|00000000000000` and `alembic|154_example`. **Stop if there is another
   Diesel version**: Python then changed a schema it did not know, and this recipe does not cover that.
   If it prints `alembic|153_home_page`, Python never released the revision: release that Python commit
   first, or leave the revision out of the new baseline.

2. Let the Python that has the revision build the reference, and print the revision's SQL:

   ```bash
   SCRATCH=postgresql://postgres:postgres@127.0.0.1:55432
   PYTHON_COMMIT=<full sha of the Python commit that has 154_example>
   git worktree add --detach ../../../../firstout-python "$PYTHON_COMMIT"
   psql $SCRATCH/postgres -c "CREATE ROLE reference_app LOGIN NOSUPERUSER NOBYPASSRLS PASSWORD 'x'" \
     -c "CREATE DATABASE firstout_cd_test_reference" -c "CREATE DATABASE firstout_baseline"
   (cd ../../../../firstout-python/apps/firstout/backend && uv sync --frozen &&
     SOURCE_COMMIT=$PYTHON_COMMIT DATABASE_URL=${SCRATCH/postgres:postgres/reference_app:x}/firstout_cd_test_reference \
     MIGRATION_DATABASE_URL=$SCRATCH/firstout_cd_test_reference \
     uv run python -m app.commands.release_migrate --bootstrap-test-database &&
     uv run alembic upgrade 153_home_page:154_example --sql > /tmp/154.sql)
   ```

   Alembic cannot print a revision that queries the database first. Write its SQL by hand then; step 4
   proves it.

3. Edit four places:
   - `db/migrations/00000000000000_baseline/up.sql`: append the SQL, without `BEGIN`, `COMMIT` and the
     `UPDATE alembic_version`, and name `154_example` in the first line;
   - `src/domain/release.rs`: `ALEMBIC_HEAD`;
   - `db/release_policy.json`: the baseline's new checksum, from
     `shasum -a 256 db/migrations/00000000000000_baseline/up.sql`;
   - `src/infrastructure/db/migrations.rs`: a new table goes into `GRANTED_TABLES`.

4. Build the new baseline, rewrite `schema.rs` and compare. Both comparisons must print nothing. The
   second finds a missing row. It does not see a link to the wrong row, because all IDs look alike.

   ```bash
   DATABASE_URL=$SCRATCH/firstout_baseline diesel migration run
   schema() { pg_dump --schema-only --no-owner --no-privileges --exclude-table=public.alembic_version \
     --exclude-table=public.__diesel_schema_migrations "$SCRATCH/$1" | grep -vE '^\\(un)?restrict '; }
   diff <(schema firstout_cd_test_reference) <(schema firstout_baseline)
   rows() { pg_dump --data-only --column-inserts --exclude-table=public.alembic_version \
     --exclude-table=public.__diesel_schema_migrations --exclude-table=public.release_migration_receipts \
     "$SCRATCH/$1" 2>/dev/null | grep '^INSERT' |
     sed -E "s/'[0-9]{4}-[0-9]{2}-[0-9]{2} [0-9:.]+(\+00)?'/TIME/g; s/'[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}'/ID/g" | LC_ALL=C sort; }
   diff <(rows firstout_cd_test_reference) <(rows firstout_baseline)
   ```

5. Run `cargo test`, clean up, and merge. The release prints `"adopted_revision":null`,
   `"applied_revisions":[]` and `"status":"ok"` after a fallback, and
   `"adopted_revision":"154_example"` when it is the first handoff.

   ```bash
   psql $SCRATCH/postgres -c "DROP DATABASE firstout_cd_test_reference" -c "DROP DATABASE firstout_baseline" \
     -c "DROP ROLE reference_app"
   git worktree remove ../../../../firstout-python
   ```

Recreate local databases that the old baseline built: nothing tells them apart from new ones.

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
