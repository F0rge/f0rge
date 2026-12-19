//! Making two requests overlap for certain.

use std::time::Duration;

use diesel::{
    PgConnection, RunQueryDsl,
    connection::SimpleConnection,
    sql_query,
    sql_types::{BigInt, Text},
};

use crate::support::TestApp;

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
        let mut holder = app.admin();
        holder.batch_execute("BEGIN").unwrap();
        let locked = sql_query(format!("{query} FOR UPDATE"))
            .bind::<Text, _>(parameter)
            .execute(&mut holder)
            .unwrap();
        assert!(locked > 0, "nothing to lock: {query}");
        Self {
            holder,
            observer: app.admin(),
        }
    }

    /// Returns when this many connections of the test's database wait for a lock.
    pub async fn wait_for_waiting(&mut self, connections: i64) {
        for _ in 0..1000 {
            let row: Waiting = sql_query(
                "SELECT count(*) AS waiting FROM pg_stat_activity
                 WHERE datname = current_database() AND cardinality(pg_blocking_pids(pid)) > 0",
            )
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
}

impl RowLock {
    /// Locks the rows of this query with `FOR KEY SHARE`, which makes one thing wait: a
    /// `SELECT ... FOR UPDATE` of the row. An UPDATE of its amounts and an INSERT that
    /// refers to it do not, so a request that waits here took the row lock on purpose.
    pub fn hold_key(app: &TestApp, query: &str, parameter: &str) -> Self {
        let mut holder = app.admin();
        holder.batch_execute("BEGIN").unwrap();
        let locked = sql_query(format!("{query} FOR KEY SHARE"))
            .bind::<Text, _>(parameter)
            .execute(&mut holder)
            .unwrap();
        assert!(locked > 0, "nothing to lock: {query}");
        Self {
            holder,
            observer: app.admin(),
        }
    }
}
