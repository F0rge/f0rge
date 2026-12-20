//! What use cases need from outside the process, as traits. Adapters live in
//! `infrastructure`; tests use the fakes in `tests/it/support/fakes.rs`.
//!
//! Use cases run on a blocking thread (`web::block`). The MCP provider check is async.

use std::{future::Future, pin::Pin, sync::Arc, time::Duration};

use chrono::{DateTime, Utc};
use serde_json::Value;
use uuid::Uuid;

use crate::domain::{
    document_template::DocumentTemplate,
    error::Result,
    identity::{ClerkSession, SessionNeeds},
    printed_document::DocumentData,
    seller::SellerDetails,
};

pub trait Clock: Send + Sync {
    fn now(&self) -> DateTime<Utc>;
}

/// Verifies a Clerk session token's signature and claims.
pub trait SessionVerifier: Send + Sync {
    fn verify(&self, token: &str, needs: SessionNeeds) -> Result<ClerkSession>;
}

/// Clerk's server API, Python's `ClerkAPI`. Records are Clerk's own JSON.
pub trait IdentityProvider: Send + Sync {
    fn session_active(&self, session_id: &str) -> Result<bool>;
    fn revoke_session(&self, session_id: &str) -> Result<()>;
    fn user(&self, subject: &str) -> Result<Value>;
    fn staff_access_active(&self, subject: &str, organisation: &str) -> Result<bool>;
    /// MCP awaits this outside database transactions. Dropping the future cancels the check.
    fn mcp_staff_access_active<'a>(
        &'a self,
        subject: &'a str,
        organisation: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<bool>> + Send + 'a>>;
    fn organisation(&self, org_id: &str) -> Result<Option<Value>>;
    fn ensure_organisation(&self, request: &NewOrganisation) -> Result<String>;
    fn memberships_for_user(&self, subject: &str) -> Result<Vec<Value>>;
    fn membership(&self, org_id: &str, subject: &str) -> Result<Option<Value>>;
    fn members(&self, org_id: &str) -> Result<Vec<Value>>;
    /// Pending invitations only.
    fn invitations(&self, org_id: &str) -> Result<Vec<Value>>;
    fn invite(&self, org_id: &str, email: &str, invitation_id: Uuid) -> Result<Value>;
    fn revoke_invitation(&self, org_id: &str, invitation_id: &str) -> Result<()>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewOrganisation {
    pub name: String,
    pub slug: String,
    pub created_by: String,
    /// Recognises an organisation an earlier attempt already created.
    pub operation_id: String,
    pub max_members: i64,
}

/// Moving existing staff to Clerk, an operator's command. Requests never hold this port.
pub trait StaffImport: Send + Sync {
    /// Creates the person, or finds the one an earlier attempt created. `payload` names them
    /// by `external_id`. Returns the Clerk user ID.
    fn create_user(&self, payload: &Value) -> Result<String>;
    fn user(&self, subject: &str) -> Result<Value>;
    fn ensure_organisation(&self, request: &NewOrganisation) -> Result<String>;
    fn ban_user(&self, subject: &str) -> Result<()>;
    /// Does nothing when the person is a member already.
    fn create_membership(&self, org_id: &str, subject: &str, role: &str) -> Result<()>;
}

/// Files of one business. `tenant` decides the prefix and which references may be read:
/// Python's `app/services/object_storage.py`.
pub trait Storage: Send + Sync {
    /// Saves under a new name and returns the reference to keep in the database.
    /// Refuses to overwrite an existing file.
    fn save(&self, tenant: Uuid, relative_path: &str, data: &[u8]) -> Result<String>;
    /// `None` when the file is gone.
    fn read(&self, tenant: Uuid, reference: &str) -> Result<Option<Vec<u8>>>;
    /// Reads at most the specified number of bytes, including when the size is unknown.
    fn read_bounded(&self, tenant: Uuid, reference: &str, limit: usize) -> Result<BoundedFile>;
    fn overwrite(&self, tenant: Uuid, reference: &str, data: &[u8]) -> Result<()>;
    fn delete(&self, tenant: Uuid, reference: &str) -> Result<()>;
    /// The reference `save` would return, for derived files such as thumbnails.
    fn reference(&self, tenant: Uuid, relative_path: &str) -> Result<String>;
    /// A temporary download address, or `None` when files are on the local disk.
    fn presigned_url(&self, tenant: Uuid, reference: &str, seconds: u32) -> Result<Option<String>>;
}

pub trait ImageProcessor: Send + Sync {
    /// Reserves a decode slot immediately.
    fn try_start(&self) -> Option<Box<dyn ImageJob>>;
    /// Queued cold copies call this only after taking a bounded request slot and releasing
    /// the database. A waiting copy does not own its source bytes.
    fn start(&self) -> futures_util::future::BoxFuture<'_, Option<Box<dyn ImageJob>>>;
}

pub trait ImageJob: Send {
    fn resize(
        &self,
        image: &[u8],
        longest_edge: u32,
    ) -> std::result::Result<Vec<u8>, ImageFailure> {
        self.resize_with_reserve(image, longest_edge, 0)
    }

    /// Charge live buffers outside the image slice against the decode budget.
    fn resize_with_reserve(
        &self,
        image: &[u8],
        longest_edge: u32,
        reserved: usize,
    ) -> std::result::Result<Vec<u8>, ImageFailure>;
}

#[derive(Debug, thiserror::Error)]
#[error("image format={format} category={category}")]
pub struct ImageFailure {
    /// Fixed codec and reason names. Never carry decoder messages across this port.
    pub format: &'static str,
    pub category: &'static str,
}

pub trait DocumentPrinter: Send + Sync {
    fn print(
        &self,
        data: &DocumentData,
        template: &DocumentTemplate,
        seller: &SellerDetails,
    ) -> Result<Vec<u8>>;
}

/// A stored file read with an enforced byte ceiling.
pub enum BoundedFile {
    Missing,
    TooLarge,
    Bytes(Vec<u8>),
}

/// The model that reads supplier documents (OpenRouter chat completions).
pub trait DocumentModel: Send + Sync {
    /// 503 `document_llm_unconfigured` without a key, 400 when the service is unreachable.
    fn complete(&self, request: &Value, timeout: Duration) -> Result<ModelAnswer>;
}

#[derive(Debug, Clone, PartialEq)]
pub enum ModelAnswer {
    Body(Value),
    /// The HTTP status of a refusal. The caller words the message.
    Refused(u16),
}

/// Every port, shared by all requests.
#[derive(Clone)]
pub struct Ports {
    pub clock: Arc<dyn Clock>,
    pub sessions: Arc<dyn SessionVerifier>,
    pub identity: Arc<dyn IdentityProvider>,
    pub storage: Arc<dyn Storage>,
    pub images: Arc<dyn ImageProcessor>,
    pub printer: Arc<dyn DocumentPrinter>,
    pub documents: Arc<dyn DocumentModel>,
}
