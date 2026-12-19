//! The composition root: settings, ports and the pool, built once per process or test.

use std::sync::Arc;

use uuid::Uuid;

use crate::{
    application::ports::Ports,
    config::Config,
    domain::error::Result,
    infrastructure::{
        clerk::{ClerkApi, ClerkSessions, KeySource},
        clock::SystemClock,
        db::{Db, Isolation, Tx},
        documents::OpenRouter,
        images::JpegImageProcessor,
        pdf::document::PdfDocumentPrinter,
        storage,
    },
};

/// Settings and ports, shared by every transaction.
pub struct Env {
    pub config: Config,
    pub ports: Ports,
}

/// Cheap to clone: handlers move a copy onto the blocking thread.
#[derive(Clone)]
pub struct AppState {
    env: Arc<Env>,
    db: Db,
}

/// SQLAlchemy's default pool: 5 connections and 10 overflow.
const MAX_CONNECTIONS: u32 = 15;

impl AppState {
    pub fn production(config: Config) -> Self {
        let ports = Ports {
            clock: Arc::new(SystemClock),
            sessions: Arc::new(ClerkSessions::new(&config, KeySource::of_issuer(&config))),
            identity: Arc::new(ClerkApi::new(&config)),
            storage: storage::from_config(&config),
            images: Arc::new(JpegImageProcessor),
            printer: Arc::new(PdfDocumentPrinter),
            documents: Arc::new(OpenRouter::new(&config)),
        };
        let db = Db::new(&config.libpq_url(), MAX_CONNECTIONS, None);
        Self::new(config, ports, db)
    }

    /// Tests pass their own ports and pool.
    pub fn new(config: Config, ports: Ports, db: Db) -> Self {
        Self {
            env: Arc::new(Env { config, ports }),
            db,
        }
    }

    pub fn config(&self) -> &Config {
        &self.env.config
    }

    pub fn ports(&self) -> &Ports {
        &self.env.ports
    }

    pub fn db(&self) -> &Db {
        &self.db
    }

    /// One transaction. `tenant` binds it to a business from the start; see `Db::tx`.
    pub fn tx<T>(
        &self,
        tenant: Option<Uuid>,
        work: impl FnOnce(&mut Tx<'_>) -> Result<T>,
    ) -> Result<T> {
        self.tx_with(Isolation::ReadCommitted, tenant, work)
    }

    pub fn tx_with<T>(
        &self,
        isolation: Isolation,
        tenant: Option<Uuid>,
        work: impl FnOnce(&mut Tx<'_>) -> Result<T>,
    ) -> Result<T> {
        self.db.tx(&self.env, isolation, tenant, work)
    }
}
