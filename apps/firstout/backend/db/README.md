# Firstout database migrations (Diesel)

`migrations/00000000000000_baseline/up.sql` creates an empty Firstout database that is identical to
what the Python release (`app/commands/release_migrate.py`) built at Alembic head `153_home_page`:
tables, constraints, indexes, the `citext` and `pg_trgm` extensions, three trigger functions and
their triggers, the `organisation_isolation` policies, and the reference rows the Alembic chain
inserts (home team, locations and floor bins, chart of accounts, category maps, SKU categories,
materials, roles and role permissions). `down.sql` refuses: a release never downgrades a database.

## What the baseline does not contain

| Not in `up.sql` | Who does it |
|---|---|
| `alembic_version`, and any row in `release_migration_receipts` | The old table stays in production until it is retired. The release step writes receipts. |
| Roles and passwords | The operator, once per cluster. |
| Grants to the runtime role | The release step, on every release. |
| `ENABLE` / `FORCE ROW LEVEL SECURITY` | An explicit activation step, as in Python (`app/commands/tenant_cutover.py`). |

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

A later migration that adds a tenant table must create its `organisation_isolation` policy and, when
RLS is already active on the other tables, enable and force it too.

## Regenerating `schema.rs`

Never edit `src/infrastructure/db/schema.rs` by hand. It is written by the Diesel CLI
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
