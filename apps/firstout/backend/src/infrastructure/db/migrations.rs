//! The embedded migrations, and what an operator runs around them. See `db/README.md`.

use diesel::{connection::SimpleConnection, prelude::*};
use diesel_migrations::{EmbeddedMigrations, MigrationHarness, embed_migrations};

use crate::domain::error::{Error, Result};

const MIGRATIONS: EmbeddedMigrations = embed_migrations!("db/migrations");

/// Tables the server reads but must never change.
const METADATA: [&str; 2] = ["release_migration_receipts", "__diesel_schema_migrations"];

/// Runs every pending migration as the owner.
pub fn run_pending(owner: &mut PgConnection) -> Result<usize> {
    owner
        .run_pending_migrations(MIGRATIONS)
        .map(|ran| ran.len())
        .map_err(Error::Internal)
}

/// Lets `role` use the tables but not own or alter them.
pub fn grant_runtime(owner: &mut PgConnection, role: &str) -> Result<()> {
    let role = quoted(role);
    let metadata = METADATA.join(", ");
    owner.batch_execute(&format!(
        "GRANT USAGE ON SCHEMA public TO {role};
         GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA public TO {role};
         REVOKE ALL PRIVILEGES ON TABLE {metadata} FROM {role};
         GRANT SELECT ON TABLE {metadata} TO {role};"
    ))?;
    Ok(())
}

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

/// A role name cannot be a bound parameter.
fn quoted(identifier: &str) -> String {
    format!("\"{}\"", identifier.replace('"', "\"\""))
}
