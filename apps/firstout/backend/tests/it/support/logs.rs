//! Log assertions use a private buffer per test, even when requests run in parallel.

use std::{
    io,
    sync::{Arc, Mutex, Once},
};

#[derive(Clone, Default)]
pub struct Logs(Arc<Mutex<Vec<u8>>>);

impl Logs {
    pub fn subscriber(&self) -> impl tracing::Subscriber + 'static {
        // With only one local subscriber, tracing can cache the first thread's
        // lack of interest in a callsite for every thread. Keep a silent registry
        // alive so every local subscriber gets a say, regardless of test order.
        static INIT: Once = Once::new();
        INIT.call_once(|| {
            tracing::subscriber::set_global_default(tracing_subscriber::registry())
                .expect("the integration test harness owns the global subscriber");
        });
        let writer = self.clone();
        tracing_subscriber::fmt()
            .without_time()
            .with_ansi(false)
            .with_writer(move || writer.clone())
            .finish()
    }

    pub fn text(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
    }
}

impl io::Write for Logs {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn response_logs_survive_another_thread_reaching_the_handler_first() {
    use actix_web::ResponseError;
    use diesel::result::{DatabaseErrorKind, Error as Db};
    use firstout_backend::domain::error::Error;

    fn respond(kind: DatabaseErrorKind) {
        let cause = Db::DatabaseError(kind, Box::new("synthetic-private".to_owned()));
        let response = Error::Internal(Box::new(cause)).error_response();
        assert_eq!(response.status(), 500);
    }

    let logs = Logs::default();
    let _guard = tracing::subscriber::set_default(logs.subscriber());
    std::thread::spawn(|| respond(DatabaseErrorKind::UniqueViolation))
        .join()
        .unwrap();
    respond(DatabaseErrorKind::SerializationFailure);
    let recorded = logs.text();
    assert!(
        recorded.contains("database_serialization_failure"),
        "{recorded}"
    );
    assert!(!recorded.contains("database_unique_violation"));
    assert!(!recorded.contains("synthetic-private"));
}
