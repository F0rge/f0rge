//! The one way to reach the database: a transaction with the tenant settings applied.

use std::{
    ops::{Deref, DerefMut},
    sync::{Arc, Mutex},
    time::Duration,
};

use chrono::NaiveDate;
use diesel::{
    Connection, PgConnection, RunQueryDsl,
    connection::{
        AnsiTransactionManager, InstrumentationEvent, SimpleConnection, TransactionManager,
    },
    r2d2::{ConnectionManager, CustomizeConnection, HandleError, Pool, PooledConnection},
    sql_types::Text,
};
use uuid::Uuid;

use crate::{
    application::ports::Ports,
    config::Config,
    diagnostics::database_failure_class,
    domain::{
        error::{Error, Result},
        identity::{PortalPrincipal, StaffIdentity},
        time::{Timestamp, shop_date},
    },
    state::Env,
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Isolation {
    #[default]
    ReadCommitted,
    /// One consistent view for a read that runs several queries (`request_read_snapshot`).
    RepeatableRead,
}

/// The connection pool. `AppState` owns the only one.
#[derive(Clone)]
pub struct Db {
    pool: Pool<ConnectionManager<PgConnection>>,
}

/// SQL texts in execution order, for tests that guard the number of queries.
pub type StatementLog = Arc<Mutex<Vec<String>>>;

#[derive(Debug)]
struct Connected {
    log: Option<StatementLog>,
}

impl CustomizeConnection<PgConnection, diesel::r2d2::Error> for Connected {
    fn on_acquire(&self, conn: &mut PgConnection) -> Result<(), diesel::r2d2::Error> {
        if let Some(log) = self.log.clone() {
            conn.set_instrumentation(move |event: InstrumentationEvent<'_>| {
                if let InstrumentationEvent::StartQuery { query, .. } = event
                    && let Ok(mut statements) = log.lock()
                {
                    statements.push(query.to_string());
                }
            });
        }
        Ok(())
    }
}

/// Logs the failure class. The default r2d2 handler would log the driver message.
#[derive(Debug)]
struct ConnectionFailures;

impl HandleError<diesel::r2d2::Error> for ConnectionFailures {
    fn handle_error(&self, error: diesel::r2d2::Error) {
        let error_class = match error {
            diesel::r2d2::Error::ConnectionError(_) => "database_connection_failure",
            diesel::r2d2::Error::QueryError(cause) => database_failure_class(&cause),
        };
        tracing::error!(error_class, "Database connection failed");
    }
}

impl Db {
    /// Connections open on first use, so building a pool never fails on an absent server.
    pub fn new(url: &str, max_connections: u32, log: Option<StatementLog>) -> Self {
        Self::with_timeout(url, max_connections, log, Duration::from_secs(30))
    }

    fn with_timeout(
        url: &str,
        max_connections: u32,
        log: Option<StatementLog>,
        timeout: Duration,
    ) -> Self {
        let pool = Pool::builder()
            .max_size(max_connections)
            .min_idle(Some(0))
            .connection_timeout(timeout)
            .error_handler(Box::new(ConnectionFailures))
            .connection_customizer(Box::new(Connected { log }))
            .build_unchecked(ConnectionManager::new(url));
        Self { pool }
    }

    /// Runs `work` in one transaction: committed on `Ok`, rolled back on `Err`.
    ///
    /// With a `tenant`, row-level security shows that business's rows only. Without one,
    /// only the identity directories are visible until `Tx::enter_tenant`.
    pub fn tx<T>(
        &self,
        env: &Env,
        isolation: Isolation,
        tenant: Option<Uuid>,
        work: impl FnOnce(&mut Tx<'_>) -> Result<T>,
    ) -> Result<T> {
        let mut conn = self.connect()?;
        let mut builder = conn.build_transaction();
        if isolation == Isolation::RepeatableRead {
            builder = builder.repeatable_read();
        }
        builder.run(|conn| {
            start(conn)?;
            let mut tx = Tx {
                conn,
                env,
                context: Context::default(),
            };
            if let Some(tenant) = tenant {
                tx.enter_tenant(tenant)?;
            }
            let value = work(&mut tx)?;
            // After a failed statement PostgreSQL answers COMMIT with a silent rollback, so a
            // caller that swallowed the failure would report as saved what is not. This
            // statement fails then, and checks the deferred keys while it is at it.
            tx.batch_execute("SET CONSTRAINTS ALL IMMEDIATE")?;
            Ok(value)
        })
    }

    /// The pool's own error repeats libpq's text, which may contain secrets.
    fn connect(&self) -> Result<PooledConnection<ConnectionManager<PgConnection>>> {
        self.pool
            .get()
            .map_err(|_| Error::internal("No database connection became available in time"))
    }

    /// For startup checks, which have no request context.
    pub fn connection<T>(&self, work: impl FnOnce(&mut PgConnection) -> Result<T>) -> Result<T> {
        work(&mut *self.connect()?)
    }

    /// For the readiness probe: an unreachable or stuck database is an error after
    /// `patience`, not after the pool's own wait.
    pub fn probe<T>(
        &self,
        patience: Duration,
        work: impl FnOnce(&mut PgConnection) -> Result<T>,
    ) -> Result<T> {
        let mut conn = self
            .pool
            .get_timeout(patience)
            .map_err(|_| Error::internal("No database connection became available in time"))?;
        conn.transaction(|conn| {
            let milliseconds = patience.as_millis().to_string();
            set_config(conn, "statement_timeout", &milliseconds)?;
            work(conn)
        })
    }
}

/// What every transaction needs, whoever acts in it.
fn start(conn: &mut PgConnection) -> Result<()> {
    // Old images never set this. A database trigger refuses their stale writes.
    set_config(conn, "firstout.kit_snapshot_writer", "1")
}

/// Transaction-local, so nothing has to be cleaned before the connection is reused.
fn set_config(conn: &mut PgConnection, name: &str, value: &str) -> Result<()> {
    diesel::sql_query("SELECT set_config($1, $2, true)")
        .bind::<Text, _>(name)
        .bind::<Text, _>(value)
        .execute(conn)?;
    Ok(())
}

#[derive(Debug, Clone, Default)]
struct Context {
    tenant: Option<Uuid>,
    staff: Option<StaffIdentity>,
    portal: Option<PortalPrincipal>,
}

/// A transaction and who is acting in it. Every use case takes `&mut Tx`.
///
/// Where a repository function wants `&mut PgConnection`, pass `tx`: it dereferences.
pub struct Tx<'a> {
    conn: &'a mut PgConnection,
    env: &'a Env,
    context: Context,
}

impl Tx<'_> {
    /// Python's `datetime.utcnow()`. Each call reads the clock again.
    pub fn now(&self) -> Timestamp {
        self.env.ports.clock.now().into()
    }

    /// The shop's calendar day, Python's `shop_today()`.
    pub fn today(&self) -> NaiveDate {
        shop_date(self.env.ports.clock.now())
    }

    pub fn config(&self) -> &Config {
        &self.env.config
    }

    pub fn ports(&self) -> &Ports {
        &self.env.ports
    }

    /// The active business. Row-level security already limits queries to it; pass it where
    /// the Python compares `team_id` as well, and always for `users`, `memberships` and
    /// `teams`, which have no policy.
    pub fn team_id(&self) -> Result<Uuid> {
        self.context
            .tenant
            .ok_or_else(|| Error::unauthorized("Tenant context required"))
    }

    /// The signed-in colleague.
    pub fn staff(&self) -> Result<&StaffIdentity> {
        self.context
            .staff
            .as_ref()
            .ok_or_else(|| Error::unauthorized("Invalid session"))
    }

    pub fn user_id(&self) -> Result<Uuid> {
        self.staff().map(|staff| staff.user_id)
    }

    /// Whether the signed-in colleague holds a permission. False without one.
    pub fn may(&self, key: &str) -> bool {
        self.context
            .staff
            .as_ref()
            .is_some_and(|staff| staff.may(key))
    }

    /// The signed-in trade customer.
    pub fn portal(&self) -> Result<PortalPrincipal> {
        self.context
            .portal
            .ok_or_else(|| Error::unauthorized("Customer access is unavailable"))
    }

    /// Bind the transaction to a verified business. It can never change to another.
    pub fn enter_tenant(&mut self, tenant: Uuid) -> Result<()> {
        if self.context.tenant.is_some_and(|current| current != tenant) {
            return Err(Error::unauthorized(
                "Cannot switch tenant within a database session",
            ));
        }
        self.context.tenant = Some(tenant);
        set_config(self.conn, "app.tenant_id", &tenant.to_string())
    }

    pub fn enter_staff(&mut self, staff: StaffIdentity) -> Result<()> {
        self.enter_tenant(staff.team_id)?;
        self.context.staff = Some(staff);
        Ok(())
    }

    pub fn enter_portal(&mut self, portal: PortalPrincipal) -> Result<()> {
        self.enter_tenant(portal.organisation_id)?;
        self.context.portal = Some(portal);
        Ok(())
    }

    /// Python's commit in the middle of a request: what was done so far stays, whatever
    /// happens next, and its locks end. Work goes on in a new transaction for the same caller.
    ///
    /// Only for the places listed under "Transactions" in the port's plan. Inside a savepoint
    /// it does nothing: the outer step decides.
    /// Propagate errors to `Db::tx`. A failed constraint check leaves the current segment
    /// aborted. If setting up the next segment fails after the commit, the prior segment is
    /// already durable.
    pub fn checkpoint(&mut self) -> Result<()> {
        let status = AnsiTransactionManager::transaction_manager_status_mut(self.conn);
        if status.transaction_depth()?.map(u32::from) != Some(1) {
            return Ok(());
        }
        // A failed transaction would answer COMMIT with a silent rollback. This also
        // checks deferred keys before the commit. AND CHAIN keeps the isolation level,
        // and the new transaction starts with its default constraint modes.
        self.conn.batch_execute("SET CONSTRAINTS ALL IMMEDIATE")?;
        if let Err(cause) = self.conn.batch_execute("COMMIT AND CHAIN") {
            let status = AnsiTransactionManager::transaction_manager_status_mut(self.conn);
            if matches!(status.transaction_depth(), Ok(None)) {
                // PostgreSQL already ended the transaction. Retire this connection so
                // Diesel keeps the commit error instead of reporting a failed rollback.
                status.set_in_error();
            }
            return Err(cause.into());
        }
        // Restore only the settings for every request. Temporary privileges, such as
        // invitation approval, expire at the commit.
        start(self.conn)?;
        match self.context.tenant {
            Some(tenant) => set_config(self.conn, "app.tenant_id", &tenant.to_string()),
            None => Ok(()),
        }
    }

    /// A nested step whose failure the caller can handle: on `Err` only its own changes are
    /// undone. Needed whenever work continues after a failed statement.
    pub fn savepoint<T>(&mut self, work: impl FnOnce(&mut Tx<'_>) -> Result<T>) -> Result<T> {
        let (env, context) = (self.env, self.context.clone());
        let (value, context) = self.conn.transaction(|conn| {
            let mut inner = Tx { conn, env, context };
            let value = work(&mut inner)?;
            Ok::<_, Error>((value, inner.context))
        })?;
        // A business entered inside stays entered, as its setting does in PostgreSQL.
        self.context = context;
        Ok(value)
    }

    /// Python's `try: async with unit_of_work(db)`: a savepoint that also checks the
    /// deferred foreign keys before it ends, instead of at the commit.
    ///
    /// Follow it with `.on_integrity(|| Error::conflict("..."))`. The transaction stays
    /// usable after a refusal, so a closure given to `recover_integrity` can query for the
    /// reason.
    pub fn unit_of_work<T>(&mut self, work: impl FnOnce(&mut Tx<'_>) -> Result<T>) -> Result<T> {
        self.savepoint(|tx| {
            let value = work(tx)?;
            tx.batch_execute("SET CONSTRAINTS ALL IMMEDIATE; SET CONSTRAINTS ALL DEFERRED")?;
            Ok(value)
        })
    }

    /// `unit_of_work`, then `explain` with a usable transaction when a database rule was
    /// broken: look up which record is in the way and return the refusal.
    pub fn recover_integrity<T>(
        &mut self,
        work: impl FnOnce(&mut Tx<'_>) -> Result<T>,
        explain: impl FnOnce(&mut Tx<'_>, &IntegrityViolation) -> Result<T>,
    ) -> Result<T> {
        match self.unit_of_work(work) {
            Err(Error::Internal(cause)) => match IntegrityViolation::read(cause.as_ref()) {
                Some(violation) => explain(self, &violation),
                None => Err(Error::Internal(cause)),
            },
            result => result,
        }
    }
}

impl Deref for Tx<'_> {
    type Target = PgConnection;

    fn deref(&self) -> &PgConnection {
        self.conn
    }
}

impl DerefMut for Tx<'_> {
    fn deref_mut(&mut self) -> &mut PgConnection {
        self.conn
    }
}

impl From<diesel::result::Error> for Error {
    fn from(cause: diesel::result::Error) -> Self {
        Self::internal(cause)
    }
}

/// Python's `except IntegrityError`: a broken unique, foreign key, check or not-null rule.
pub trait OnIntegrity<T> {
    fn on_integrity(self, refuse: impl FnOnce() -> Error) -> Result<T>;
}

impl<T> OnIntegrity<T> for Result<T> {
    fn on_integrity(self, refuse: impl FnOnce() -> Error) -> Result<T> {
        self.map_err(|error| {
            if is_integrity(&error) {
                refuse()
            } else {
                error
            }
        })
    }
}

impl<T> OnIntegrity<T> for diesel::QueryResult<T> {
    fn on_integrity(self, refuse: impl FnOnce() -> Error) -> Result<T> {
        self.map_err(Error::from).on_integrity(refuse)
    }
}

fn is_integrity(error: &Error) -> bool {
    matches!(error, Error::Internal(cause) if IntegrityViolation::read(cause.as_ref()).is_some())
}

/// Which rule of the database a statement broke.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntegrityViolation {
    /// For example `ix_customers_name_lower`.
    pub constraint: Option<String>,
    /// The message and PostgreSQL's DETAIL line. May hold customer data: never log it.
    pub text: String,
}

impl IntegrityViolation {
    fn read(cause: &(dyn std::error::Error + 'static)) -> Option<Self> {
        use diesel::result::{DatabaseErrorKind as Kind, Error as Diesel};
        let Some(Diesel::DatabaseError(kind, information)) = cause.downcast_ref() else {
            return None;
        };
        let broken = matches!(
            kind,
            Kind::UniqueViolation
                | Kind::ForeignKeyViolation
                | Kind::CheckViolation
                | Kind::NotNullViolation
                | Kind::ExclusionViolation
                | Kind::RestrictViolation
        );
        broken.then(|| Self {
            constraint: information.constraint_name().map(str::to_owned),
            text: format!(
                "{} {}",
                information.message(),
                information.details().unwrap_or_default()
            ),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bad_database_address_never_reaches_an_error_or_a_log() {
        #[derive(Clone, Default)]
        struct Captured(Arc<Mutex<Vec<u8>>>);

        impl std::io::Write for Captured {
            fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(data);
                Ok(data.len())
            }

            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        let captured = Captured::default();
        let writer = captured.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(move || writer.clone())
            .finish();
        let addresses = [
            "postgresql://u:s3cr%zzet@127.0.0.1:1/d",
            "postgresql://u:s3cr/et@127.0.0.1:1/d",
            "postgresql://u:s3cr3t@127.0.0.1:1/d",
        ];
        // Call the handler on this thread. The actual pool reports failures
        // on its own threads, outside this test's tracing subscriber.
        tracing::subscriber::with_default(subscriber, || {
            for url in addresses {
                let cause = PgConnection::establish(url).err().unwrap();
                ConnectionFailures.handle_error(diesel::r2d2::Error::ConnectionError(cause));
            }
        });
        for url in addresses {
            let db = Db::with_timeout(url, 1, None, Duration::from_millis(200));
            let error = db.connection(|_| Ok(())).unwrap_err();
            let shown = format!("{error} {error:?}");
            assert!(!shown.contains("s3cr"), "{shown}");
        }
        let refused = PgConnection::establish("postgresql://u:s3cr3t@127.0.0.1:1/d");
        let cause = refused.err().unwrap().to_string();
        assert!(cause.contains("Connection refused"), "{cause}");
        let log = String::from_utf8(captured.0.lock().unwrap().clone()).unwrap();
        assert_eq!(
            log.matches("database_connection_failure").count(),
            3,
            "{log:?}"
        );
        assert!(!log.contains("s3cr"), "{log}");
        assert!(!log.contains("127.0.0.1"), "{log}");
    }
}
