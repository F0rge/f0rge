//! The composition root: settings, ports and the pool, built once per process or test.

use std::sync::Arc;

use tokio::sync::{OwnedSemaphorePermit, Semaphore};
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
    photo_upload: Arc<Semaphore>,
    photo_requests: Arc<Semaphore>,
    photo_reads: Arc<Semaphore>,
    cold_photos: Arc<Semaphore>,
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
            images: Arc::new(JpegImageProcessor::default()),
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
            photo_upload: Arc::new(Semaphore::new(1)),
            photo_requests: Arc::new(Semaphore::new(32)),
            photo_reads: Arc::new(Semaphore::new(12)),
            cold_photos: Arc::new(Semaphore::new(4)),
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

    /// One of the bounded photo reads, from before metadata lookup through storage.
    pub(crate) fn try_photo_request(&self) -> Option<OwnedSemaphorePermit> {
        self.photo_requests.clone().try_acquire_owned().ok()
    }

    /// Wait outside the database and blocking pool. Only admitted requests can wait.
    pub(crate) async fn photo_read(&self) -> Option<OwnedSemaphorePermit> {
        self.photo_reads.clone().acquire_owned().await.ok()
    }

    pub(crate) fn try_cold_photo(&self) -> Option<OwnedSemaphorePermit> {
        self.cold_photos.clone().try_acquire_owned().ok()
    }

    pub(crate) fn try_photo_upload(&self) -> Option<OwnedSemaphorePermit> {
        self.photo_upload.clone().try_acquire_owned().ok()
    }

    pub(crate) fn photo_upload_active(&self) -> bool {
        self.photo_upload.available_permits() == 0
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
