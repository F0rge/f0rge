//! Making two requests overlap for certain.

use crate::support::TestApp;
use diesel::PgConnection;
use diesel::RunQueryDsl;
use diesel::connection::SimpleConnection;
use diesel::sql_query;
use diesel::sql_types::{BigInt, Integer, Text};
use std::time::Duration;

/// Keeps a row locked so the requests that need it queue up behind it. PostgreSQL wakes
/// them in the order they arrived: start the one that should win first.
pub struct RowLock {
    holder: PgConnection,
    observer: PgConnection,
}

#[derive(diesel::QueryableByName)]
struct Waiting {
    #[diesel(sql_type = BigInt)]
    waiting: i64,
}

impl RowLock {
    /// Locks the rows of this query. `$1` is `parameter`, as text.
    pub fn hold(app: &TestApp, query: &str, parameter: &str) -> Self {
        Self::hold_as_written(app, &format!("{query} FOR UPDATE"), parameter)
    }

    /// Holds rows with any other lock, as in `... FOR NO KEY UPDATE`: name it in the query.
    pub fn hold_as_written(app: &TestApp, query: &str, parameter: &str) -> Self {
        let mut holder = app.admin();
        holder.batch_execute("BEGIN").unwrap();
        let locked = sql_query(query)
            .bind::<Text, _>(parameter)
            .execute(&mut holder)
            .unwrap();
        assert!(locked > 0, "nothing to lock: {query}");
        Self {
            holder,
            observer: app.admin(),
        }
    }

    /// Only count waiters behind this connection, including queued row-lock waiters
    /// that PostgreSQL reports as blocked by the first waiter.
    pub async fn wait_for_waiting(&mut self, connections: i64) {
        let holder = diesel::select(diesel::dsl::sql::<Integer>("pg_backend_pid()"))
            .get_result::<i32>(&mut self.holder)
            .unwrap();
        for _ in 0..1000 {
            let row: Waiting = sql_query(
                "WITH RECURSIVE chain(pid) AS (
                     SELECT $1::integer
                     UNION
                     SELECT a.pid FROM pg_stat_activity a
                     JOIN chain ON chain.pid = ANY(pg_blocking_pids(a.pid))
                     WHERE a.datname = current_database() AND a.wait_event_type = 'Lock'
                 )
                 SELECT count(*) - 1 AS waiting FROM chain",
            )
            .bind::<Integer, _>(holder)
            .get_result(&mut self.observer)
            .unwrap();
            if row.waiting == connections {
                return;
            }
            actix_web::rt::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("{connections} requests should wait for the locked row");
    }

    pub fn release(mut self) {
        self.holder.batch_execute("COMMIT").unwrap();
    }

    /// Locks the rows with `FOR KEY SHARE`, which makes one thing wait: a
    /// `SELECT ... FOR UPDATE` of the row. An UPDATE of its amounts and an INSERT that
    /// refers to it do not, so a request that waits here took the row lock on purpose.
    pub fn hold_key(app: &TestApp, query: &str, parameter: &str) -> Self {
        Self::hold_as_written(app, &format!("{query} FOR KEY SHARE"), parameter)
    }

    /// Changes a row while holding the lock; the others see it after `release`.
    pub fn change(&mut self, statement: &str, parameter: &str) {
        let changed = sql_query(statement)
            .bind::<Text, _>(parameter)
            .execute(&mut self.holder)
            .unwrap();
        assert_eq!(changed, 1, "{statement}");
    }
}
