//! The embedded migrations, and what a release or an operator runs around them. See
//! `db/README.md`. `domain::release` decides; this file only asks and does.

use diesel::{
    connection::SimpleConnection,
    migration::{Migration, MigrationConnection, MigrationSource},
    pg::Pg,
    prelude::*,
    sql_types::{BigInt, Bool, Text},
};
use diesel_migrations::{EmbeddedMigrations, MigrationHarness, embed_migrations};
use uuid::Uuid;

use super::schema::release_migration_receipts as receipts;
use crate::domain::{
    error::{Error, Result},
    release::{BASELINE, Policy, Receipt, Recorded, refuse},
};

const MIGRATIONS: EmbeddedMigrations = embed_migrations!("db/migrations");

const DIESEL_VERSIONS: &str = "__diesel_schema_migrations";

/// Tables the server reads but must never change. Alembic's stays until it is retired.
const METADATA: [&str; 3] = [
    "release_migration_receipts",
    DIESEL_VERSIONS,
    "alembic_version",
];

/// Tables newer than the operator's first grants. Every release grants them again, so that a
/// host without default privileges cannot leave one out. A migration that adds a table adds
/// it here.
const GRANTED_TABLES: [&str; 20] = [
    "bill_attachments",
    "books_period_events",
    "held_sale_operations",
    "held_sales",
    "home_layouts",
    "materials",
    "mcp_action_activity",
    "mcp_operations",
    "mcp_token_activity",
    "mcp_tokens",
    "payment_allocations",
    "record_workspace_batches",
    "sales_staff",
    "sku_categories",
    "sku_materials",
    "stock_reservation_changes",
    "stock_reservations",
    "storefront_catalogue_events",
    "storefront_stock_request_reports",
    "till_baskets",
];

/// The key Python's release command locks too, so the two can never run together.
const RELEASE_LOCK: i64 = 488_949_456_493_427;

#[derive(QueryableByName)]
struct Answer {
    #[diesel(sql_type = Bool)]
    answer: bool,
}

#[derive(QueryableByName)]
struct Name {
    #[diesel(sql_type = Text)]
    name: String,
}

fn names(conn: &mut PgConnection, sql: &str) -> QueryResult<Vec<String>> {
    let rows: Vec<Name> = diesel::sql_query(sql).load(conn)?;
    Ok(rows.into_iter().map(|row| row.name).collect())
}

fn table_exists(conn: &mut PgConnection, table: &str) -> QueryResult<bool> {
    let row: Answer =
        diesel::sql_query("SELECT to_regclass('public.' || quote_ident($1)) IS NOT NULL AS answer")
            .bind::<Text, _>(table)
            .get_result(conn)?;
    Ok(row.answer)
}

// Migrating.

/// The versions compiled into this program, in order.
pub fn versions() -> Result<Vec<String>> {
    let migrations: Vec<Box<dyn Migration<Pg>>> =
        MIGRATIONS.migrations().map_err(Error::Internal)?;
    let mut versions: Vec<String> = migrations
        .iter()
        .map(|migration| migration.name().version().to_string())
        .collect();
    versions.sort();
    Ok(versions)
}

/// The reviewed policy of this image.
pub fn policy() -> Result<Policy> {
    Policy::read(
        include_str!("../../../db/release_policy.json"),
        &versions()?,
    )
}

/// Runs every pending migration as the owner.
pub fn run_pending(owner: &mut PgConnection) -> Result<usize> {
    owner
        .run_pending_migrations(MIGRATIONS)
        .map(|ran| ran.len())
        .map_err(Error::Internal)
}

/// Records the baseline as applied, without running it.
pub fn adopt_baseline(owner: &mut PgConnection) -> Result<()> {
    owner.setup()?;
    diesel::sql_query("INSERT INTO public.__diesel_schema_migrations (version) VALUES ($1)")
        .bind::<Text, _>(BASELINE)
        .execute(owner)?;
    Ok(())
}

pub fn recorded(conn: &mut PgConnection) -> Result<Recorded> {
    let mut found = Recorded {
        applied: applied(conn)?,
        ..Recorded::default()
    };
    if table_exists(conn, "alembic_version")? {
        let revisions = "SELECT version_num::text AS name FROM public.alembic_version ORDER BY 1";
        found.alembic = Some(names(conn, revisions)?);
    }
    let others = "SELECT table_name::text AS name FROM information_schema.tables
        WHERE table_schema = 'public'
          AND table_name NOT IN ('__diesel_schema_migrations', 'alembic_version') LIMIT 1";
    found.has_tables = !names(conn, others)?.is_empty();
    Ok(found)
}

/// The versions Diesel has recorded, in order; none without its table.
pub fn applied(conn: &mut PgConnection) -> Result<Vec<String>> {
    if !table_exists(conn, DIESEL_VERSIONS)? {
        return Ok(Vec::new());
    }
    let mut versions = names(
        conn,
        "SELECT version::text AS name FROM public.__diesel_schema_migrations",
    )?;
    versions.sort();
    Ok(versions)
}

/// No statement of the current transaction waits long for the running server, or forever.
pub fn bound_waiting(owner: &mut PgConnection) -> Result<()> {
    owner.batch_execute("SET LOCAL lock_timeout = '5s'; SET LOCAL statement_timeout = '10min'")?;
    Ok(())
}

// Locks. Advisory locks belong to one database and end with the connection.

pub fn try_release_lock(conn: &mut PgConnection) -> Result<bool> {
    try_lock(conn, RELEASE_LOCK)
}

pub fn end_release_lock(conn: &mut PgConnection) -> Result<()> {
    unlock(conn, RELEASE_LOCK)
}

/// Whether both connections reach one database, whatever their addresses say: a lock on an
/// unpredictable key held by one must be refused to the other.
pub fn share_database(owner: &mut PgConnection, runtime: &mut PgConnection) -> Result<bool> {
    let (high, _) = Uuid::new_v4().as_u64_pair();
    let key = high.cast_signed();
    if !try_lock(owner, key)? {
        return Err(Error::internal("The probe lock is already held"));
    }
    let separate = try_lock(runtime, key)?;
    if separate {
        unlock(runtime, key)?;
    }
    unlock(owner, key)?;
    Ok(!separate)
}

fn try_lock(conn: &mut PgConnection, key: i64) -> Result<bool> {
    let row: Answer = diesel::sql_query("SELECT pg_try_advisory_lock($1) AS answer")
        .bind::<BigInt, _>(key)
        .get_result(conn)?;
    Ok(row.answer)
}

fn unlock(conn: &mut PgConnection, key: i64) -> Result<()> {
    diesel::sql_query("SELECT pg_advisory_unlock($1)")
        .bind::<BigInt, _>(key)
        .execute(conn)?;
    Ok(())
}

// Receipts.

pub fn receipt(conn: &mut PgConnection, source_commit: &str) -> Result<Option<Receipt>> {
    let found: Option<(String, String)> = receipts::table
        .find(source_commit)
        .select((receipts::schema_revision, receipts::policy_sha256))
        .first(conn)
        .optional()?;
    Ok(found.map(|(schema_revision, policy_sha256)| Receipt {
        schema_revision,
        policy_sha256,
    }))
}

pub fn insert_receipt(
    owner: &mut PgConnection,
    source_commit: &str,
    receipt: &Receipt,
    from: Option<&str>,
) -> Result<()> {
    diesel::insert_into(receipts::table)
        .values((
            receipts::source_commit.eq(source_commit),
            receipts::schema_revision.eq(&receipt.schema_revision),
            receipts::policy_sha256.eq(&receipt.policy_sha256),
            receipts::from_revision.eq(from),
        ))
        .execute(owner)?;
    Ok(())
}

// Grants.

/// The role a connection signed in as.
pub fn session_role(conn: &mut PgConnection) -> Result<String> {
    let row: Name = diesel::sql_query("SELECT session_user::text AS name").get_result(conn)?;
    Ok(row.name)
}

/// An operator's first grants to a new runtime role: every business table, as the runbook
/// has it. Releases use `grant_release_tables`.
pub fn grant_runtime(owner: &mut PgConnection, role: &str) -> Result<()> {
    let quoted = quoted(role);
    owner.batch_execute(&format!(
        "GRANT USAGE ON SCHEMA public TO {quoted};
         GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA public TO {quoted};"
    ))?;
    restrict_metadata(owner, role)
}

pub fn grant_release_tables(owner: &mut PgConnection, role: &str) -> Result<()> {
    let tables = GRANTED_TABLES.join(", ");
    owner.batch_execute(&format!(
        "GRANT SELECT, INSERT, UPDATE, DELETE ON TABLE {tables} TO {}",
        quoted(role)
    ))?;
    Ok(())
}

/// Leaves `role` read access to the metadata tables, and refuses when it can still write one
/// through a membership, PUBLIC, a column or ownership. Default privileges may have granted
/// more when a table was made, which a later GRANT SELECT does not take back. Grants of
/// anyone else are never changed.
pub fn restrict_metadata(owner: &mut PgConnection, role: &str) -> Result<()> {
    let quoted = quoted(role);
    for table in METADATA {
        if !table_exists(owner, table)? {
            continue;
        }
        owner.batch_execute(&format!(
            "REVOKE ALL PRIVILEGES ON TABLE public.{table} FROM {quoted};
             GRANT SELECT ON TABLE public.{table} TO {quoted};"
        ))?;
        if can_write(owner, role, table)? {
            return Err(refuse(
                "Runtime retains inherited, PUBLIC, column or owner write access to release metadata; \
                 review database privileges before deployment",
            ));
        }
    }
    Ok(())
}

fn can_write(conn: &mut PgConnection, role: &str, table: &str) -> Result<bool> {
    let row: Answer = diesel::sql_query(
        "SELECT EXISTS (
            SELECT 1 FROM pg_roles r CROSS JOIN pg_class metadata
            WHERE metadata.oid = $2::regclass
              AND (r.rolname = $1 OR pg_has_role($1, r.oid, 'MEMBER'))
              AND (
                r.rolsuper OR r.rolbypassrls OR metadata.relowner = r.oid
                OR EXISTS (
                    SELECT 1 FROM aclexplode(acldefault('r', metadata.relowner)) p
                    WHERE p.privilege_type <> 'SELECT'
                      AND has_table_privilege(r.oid, metadata.oid, p.privilege_type)
                )
                OR has_any_column_privilege(r.oid, metadata.oid, 'INSERT')
                OR has_any_column_privilege(r.oid, metadata.oid, 'UPDATE')
                OR has_any_column_privilege(r.oid, metadata.oid, 'REFERENCES')
              )
        ) AS answer",
    )
    .bind::<Text, _>(role)
    .bind::<Text, _>(format!("public.{table}"))
    .get_result(conn)?;
    Ok(row.answer)
}

// Row-level security.

/// Turns row-level security on for every tenant table, also for their owner.
pub fn activate_isolation(owner: &mut PgConnection) -> Result<()> {
    owner.batch_execute(
        "DO $$
         DECLARE t text;
         BEGIN
             FOR t IN
                 SELECT c.relname FROM pg_class c
                 WHERE c.relnamespace = 'public'::regnamespace AND c.relkind = 'r'
                   AND c.relname NOT IN ('users', 'memberships')
                   AND EXISTS (SELECT 1 FROM pg_attribute a
                               WHERE a.attrelid = c.oid AND a.attname = 'team_id')
                 ORDER BY 1
             LOOP
                 EXECUTE format('ALTER TABLE public.%I ENABLE ROW LEVEL SECURITY', t);
                 EXECUTE format('ALTER TABLE public.%I FORCE ROW LEVEL SECURITY', t);
             END LOOP;
         END $$;",
    )?;
    Ok(())
}

/// Turns it off again. The policies stay.
pub fn deactivate_isolation(owner: &mut PgConnection) -> Result<()> {
    owner.batch_execute(
        "DO $$
         DECLARE t text;
         BEGIN
             FOR t IN
                 SELECT tablename FROM pg_policies
                 WHERE schemaname = 'public' AND policyname = 'organisation_isolation' ORDER BY 1
             LOOP
                 EXECUTE format('ALTER TABLE public.%I NO FORCE ROW LEVEL SECURITY', t);
                 EXECUTE format('ALTER TABLE public.%I DISABLE ROW LEVEL SECURITY', t);
             END LOOP;
         END $$;",
    )?;
    Ok(())
}

/// A role name cannot be a bound parameter.
fn quoted(identifier: &str) -> String {
    format!("\"{}\"", identifier.replace('"', "\"\""))
}
