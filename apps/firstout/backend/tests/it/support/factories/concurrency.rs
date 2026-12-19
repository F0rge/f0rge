//! Making two requests overlap for certain.

use crate::support::TestApp;
use diesel::PgConnection;
use diesel::RunQueryDsl;
use diesel::connection::SimpleConnection;
use diesel::sql_query;
use diesel::sql_types::BigInt;
use diesel::sql_types::Text;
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

    /// Holds rows with a weaker lock, as in `... FOR KEY SHARE`: name it in the query.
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

    /// Changes a row while holding the lock; the others see it after `release`.
    pub fn change(&mut self, statement: &str, parameter: &str) {
        let changed = sql_query(statement)
            .bind::<Text, _>(parameter)
            .execute(&mut self.holder)
            .unwrap();
        assert_eq!(changed, 1, "{statement}");
    }
}
