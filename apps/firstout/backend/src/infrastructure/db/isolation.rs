//! The startup gate: tenant isolation must hold for the role the server really uses.
//!
//! Python's `app/runtime_database.py`.

use diesel::{
    prelude::*,
    sql_types::{Bool, Integer, Nullable, Text},
};

use crate::{
    config::Config,
    domain::error::{Error, Result},
};

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct UnsafeDatabase(&'static str);

fn refuse(reason: &'static str) -> Error {
    Error::internal(UnsafeDatabase(reason))
}

/// Tables with a `team_id` that carry a policy. `users` and `memberships` are searched
/// before a business is known, so the queries scope them instead.
const TENANT_TABLES: &str = "
    n.nspname = 'public' AND c.relkind = 'r'
    AND EXISTS (SELECT 1 FROM pg_attribute a WHERE a.attrelid = c.oid AND a.attname = 'team_id')
    AND c.relname NOT IN ('users', 'memberships')";

#[derive(QueryableByName)]
struct Answer {
    #[diesel(sql_type = Nullable<Bool>)]
    answer: Option<bool>,
}

/// Asks a yes-or-no question about the catalogue. `sql` is always a constant of this file.
fn ask(conn: &mut PgConnection, sql: &str) -> Result<bool> {
    let row: Answer = diesel::sql_query(sql).get_result(conn)?;
    Ok(row.answer.unwrap_or(false))
}

/// A compatibility deployment must never pass for enforced tenancy, nor the reverse.
pub fn verify_stage(conn: &mut PgConnection, config: &Config) -> Result<()> {
    if config.is_enforced() {
        if config.frontend_proxy_secret.is_empty() {
            return Err(refuse("Enforced tenancy requires FRONTEND_PROXY_SECRET"));
        }
        return verify_runtime_role(conn, true);
    }
    if config.clerk_enabled || config.tenant_signup_enabled || config.clerk_import_enabled {
        return Err(refuse("Clerk and tenant signup require enforced tenancy"));
    }
    if ask(
        conn,
        "SELECT count(*) > 1 OR bool_or(slug <> 'firstout') AS answer FROM teams",
    )? {
        return Err(refuse(
            "single_home requires only the original Firstout team",
        ));
    }
    let active = "SELECT EXISTS (
        SELECT 1 FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
        WHERE n.nspname = 'public' AND c.relkind = 'r' AND (c.relrowsecurity OR c.relforcerowsecurity)
          AND EXISTS (SELECT 1 FROM pg_attribute a WHERE a.attrelid = c.oid AND a.attname = 'team_id')
        ) AS answer";
    if ask(conn, active)? {
        return Err(refuse(
            "RLS is already active; use enforced mode or an approved rollback",
        ));
    }
    tracing::warn!("Firstout single_home compatibility: database tenant isolation is NOT enforced");
    Ok(())
}

pub fn verify_runtime_role(conn: &mut PgConnection, require_rls: bool) -> Result<()> {
    let trusted = "SELECT
        (SELECT rolsuper OR rolbypassrls FROM pg_roles WHERE rolname = current_user)
        OR EXISTS (SELECT 1 FROM pg_roles
                   WHERE (rolsuper OR rolbypassrls) AND pg_has_role(current_user, oid, 'MEMBER'))
        OR EXISTS (SELECT 1 FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
                   WHERE n.nspname = 'public' AND c.relkind = 'r'
                     AND pg_has_role(current_user, c.relowner, 'MEMBER')) AS answer";
    if ask(conn, trusted)? {
        return Err(refuse(
            "Firstout runtime requires a non-owner NOSUPERUSER NOBYPASSRLS database role",
        ));
    }
    verify_portal_directory_grants(conn)?;
    verify_tenant_policies(conn)?;
    if require_rls {
        let unprotected = format!(
            "SELECT EXISTS (
                SELECT 1 FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
                WHERE {TENANT_TABLES} AND NOT (c.relrowsecurity AND c.relforcerowsecurity)
            ) AS answer"
        );
        if ask(conn, &unprotected)? {
            return Err(refuse(
                "Firstout business tables require FORCE ROW LEVEL SECURITY",
            ));
        }
    }
    Ok(())
}

/// Tables the migration role created need explicit grants to the runtime role.
pub fn verify_portal_directory_grants(conn: &mut PgConnection) -> Result<()> {
    for table in ["public.portal_access", "public.portal_invitations"] {
        let exists: Answer = diesel::sql_query("SELECT to_regclass($1) IS NOT NULL AS answer")
            .bind::<Text, _>(table)
            .get_result(conn)?;
        if exists.answer != Some(true) {
            return Err(refuse(
                "Migrate customer Clerk identity directories before startup",
            ));
        }
        let allowed: Answer = diesel::sql_query(
            "SELECT bool_and(has_table_privilege(current_user, $1, privilege)) AS answer
             FROM unnest(ARRAY['SELECT', 'INSERT', 'UPDATE', 'DELETE']) AS privilege",
        )
        .bind::<Text, _>(table)
        .get_result(conn)?;
        if allowed.answer != Some(true) {
            return Err(refuse(
                "Runtime requires explicit DML grants on customer identity directories",
            ));
        }
    }
    Ok(())
}

/// What turning isolation on needs, before any table changes: the role the server really
/// uses, on the database the owner is about to change, with every grant it will need.
pub fn verify_before_activation(
    owner: &mut PgConnection,
    runtime: &mut PgConnection,
) -> Result<()> {
    verify_runtime_role(runtime, false)?;
    if endpoint(owner)? != endpoint(runtime)? {
        return Err(refuse(
            "Migration and runtime connections must target the same database",
        ));
    }
    let lacks_grants = format!(
        "SELECT NOT bool_and(has_table_privilege(current_user, c.oid, privilege)) AS answer
         FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
         CROSS JOIN unnest(ARRAY['SELECT', 'INSERT', 'UPDATE', 'DELETE']) AS privilege
         WHERE {TENANT_TABLES}"
    );
    if ask(runtime, &lacks_grants)? {
        return Err(refuse("Runtime role lacks application DML grants"));
    }
    Ok(())
}

#[derive(QueryableByName, PartialEq, Eq)]
struct Endpoint {
    #[diesel(sql_type = Text)]
    database: String,
    #[diesel(sql_type = Nullable<Text>)]
    address: Option<String>,
    #[diesel(sql_type = Nullable<Integer>)]
    port: Option<i32>,
}

fn endpoint(conn: &mut PgConnection) -> QueryResult<Endpoint> {
    diesel::sql_query(
        "SELECT current_database()::text AS database, inet_server_addr()::text AS address,
                inet_server_port() AS port",
    )
    .get_result(conn)
}

/// Whether the original business is the only one.
pub fn is_home_only(conn: &mut PgConnection) -> Result<bool> {
    ask(
        conn,
        "SELECT count(*) = 1 AND bool_and(slug = 'firstout') AS answer FROM teams",
    )
}

#[derive(QueryableByName)]
struct Policy {
    #[diesel(sql_type = Text)]
    table: String,
    /// Permissive, for every command and role, with the expected name.
    #[diesel(sql_type = Nullable<Bool>)]
    canonical: Option<bool>,
    #[diesel(sql_type = Nullable<Text>)]
    reads: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    writes: Option<String>,
}

/// Every tenant table has the one prepared policy, the same for reading and writing.
pub fn verify_tenant_policies(conn: &mut PgConnection) -> Result<()> {
    let policies: Vec<Policy> = diesel::sql_query(format!(
        "SELECT c.relname::text AS \"table\",
                (p.polname = 'organisation_isolation' AND p.polcmd = '*' AND p.polpermissive
                 AND p.polroles = ARRAY[0::oid]) AS canonical,
                pg_get_expr(p.polqual, p.polrelid) AS reads,
                pg_get_expr(p.polwithcheck, p.polrelid) AS writes
         FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
         LEFT JOIN pg_policy p ON p.polrelid = c.oid
         WHERE {TENANT_TABLES} ORDER BY 1"
    ))
    .load(conn)?;
    if policies.is_empty() {
        return Err(refuse("Tenant schema has not been migrated"));
    }
    let repeated = policies
        .windows(2)
        .any(|pair| matches!(pair, [left, right] if left.table == right.table));
    let sound = policies.iter().all(|policy| {
        policy.canonical == Some(true)
            && is_tenant_test(&policy.reads)
            && is_tenant_test(&policy.writes)
    });
    if repeated || !sound {
        return Err(refuse(
            "Tenant tables require the sole canonical organisation_isolation policy",
        ));
    }
    Ok(())
}

fn is_tenant_test(expression: &Option<String>) -> bool {
    let bare: String = expression
        .as_deref()
        .unwrap_or_default()
        .replace("::text", "")
        .chars()
        .filter(|ch| !ch.is_whitespace() && !"()".contains(*ch))
        .collect();
    bare == "team_id=NULLIFcurrent_setting'app.tenant_id',true,''::uuid"
}
