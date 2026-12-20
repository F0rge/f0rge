# Firstout database migrations (Diesel)

`migrations/00000000000000_baseline/up.sql` creates an empty Firstout database that is identical to
what the last Python release (tag `firstout-last-python`) built at Alembic head `153_home_page`:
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

**Going back.** Until the first migration after the baseline, the last Python image works on a
handed-over database unchanged. By hand: stop `firstout-api` on Railway, because two versions must not
write at once, then run the tag's own workflow, which knows the Python image's commands:
`gh workflow run cd.yml --ref firstout-last-python -f app=firstout -f commit=<full sha of the tag>`.
From `main` it fails and Rust stays, because `main` sends `/app/release` to an image without it. After it, go back to an earlier Rust image only: Python's release does
not look at Diesel's table, so it answers `ok` on a schema it does not know. While Python serves, add
no Alembic revision. If one was needed, the next section is the way out.

A later migration that adds a tenant table must create its `organisation_isolation` policy and, when
RLS is already active on the other tables, enable and force it too.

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
