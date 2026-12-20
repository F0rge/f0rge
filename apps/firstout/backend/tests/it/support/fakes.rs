//! Stand-ins for everything outside the process. Reach them through `app.fakes()`.

use std::{
    collections::{HashMap, VecDeque},
    fs,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, mpsc},
    time::Duration,
};

use chrono::{DateTime, TimeDelta, Utc};
use firstout_backend::{
    application::ports::{
        BoundedFile, Clock, DocumentModel, IdentityProvider, ModelAnswer, NewOrganisation, Storage,
    },
    domain::error::{Error, Result},
    infrastructure::storage::LocalStorage,
};
use serde_json::{Value, json};
use uuid::Uuid;

pub struct Fakes {
    pub clock: Arc<FakeClock>,
    pub clerk: Arc<FakeClerk>,
    pub storage: Arc<FakeStorage>,
    pub documents: Arc<FakeDocuments>,
}

impl Fakes {
    pub(super) fn new() -> Self {
        Self {
            clock: Arc::default(),
            clerk: Arc::default(),
            storage: Arc::new(FakeStorage::new()),
            documents: Arc::default(),
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The real time until a test sets another. Token lifetimes do not follow it.
#[derive(Default)]
pub struct FakeClock(Mutex<ClockState>);

#[derive(Default)]
enum ClockState {
    #[default]
    Real,
    Frozen(DateTime<Utc>),
    Shifted(TimeDelta),
}

impl FakeClock {
    /// Every reading is this instant.
    pub fn freeze(&self, at: &str) {
        *lock(&self.0) = ClockState::Frozen(at.parse().unwrap());
    }

    /// Moves time forward: a frozen clock by exactly this much, else from now on.
    pub fn advance(&self, by: TimeDelta) {
        let mut state = lock(&self.0);
        *state = match *state {
            ClockState::Real => ClockState::Shifted(by),
            ClockState::Shifted(earlier) => ClockState::Shifted(earlier + by),
            ClockState::Frozen(at) => ClockState::Frozen(at + by),
        };
    }
}

impl Clock for FakeClock {
    fn now(&self) -> DateTime<Utc> {
        match *lock(&self.0) {
            ClockState::Real => Utc::now(),
            ClockState::Frozen(at) => at,
            ClockState::Shifted(by) => Utc::now() + by,
        }
    }
}

/// Clerk's records. Fill `records()` with what the test needs; `calls()` lists every call
/// as `"method argument ..."`.
#[derive(Default)]
pub struct FakeClerk {
    records: Mutex<ClerkRecords>,
    calls: Mutex<Vec<String>>,
    failures: Mutex<HashMap<&'static str, VecDeque<Error>>>,
}

pub struct ClerkRecords {
    /// What `session_active` answers.
    pub session_active: bool,
    pub users: HashMap<String, Value>,
    pub organisations: HashMap<String, Value>,
    pub members: HashMap<String, Vec<Value>>,
    pub invitations: HashMap<String, Vec<Value>>,
    pub memberships_for_user: HashMap<String, Vec<Value>>,
    /// Only this subject's access to this organisation has been withdrawn.
    pub removed_membership: Option<(String, String)>,
    /// The ID `invite` and `ensure_organisation` hand out.
    pub next_id: String,
}

impl Default for ClerkRecords {
    fn default() -> Self {
        Self {
            session_active: true,
            users: HashMap::new(),
            organisations: HashMap::new(),
            members: HashMap::new(),
            invitations: HashMap::new(),
            memberships_for_user: HashMap::new(),
            removed_membership: None,
            next_id: "clerk_fixture".into(),
        }
    }
}

impl FakeClerk {
    pub fn records(&self) -> MutexGuard<'_, ClerkRecords> {
        lock(&self.records)
    }

    pub fn calls(&self) -> Vec<String> {
        lock(&self.calls).clone()
    }

    /// The calls of one method.
    pub fn calls_to(&self, method: &str) -> Vec<String> {
        self.calls()
            .into_iter()
            .filter(|call| call.split(' ').next() == Some(method))
            .collect()
    }

    pub fn forget_calls(&self) {
        lock(&self.calls).clear();
    }

    /// The next call of `method` fails with this error, the one after that works again.
    pub fn fail_next(&self, method: &'static str, error: Error) {
        lock(&self.failures)
            .entry(method)
            .or_default()
            .push_back(error);
    }

    fn called(&self, method: &'static str, arguments: &[&str]) -> Result<()> {
        lock(&self.calls).push([&[method], arguments].concat().join(" "));
        let failure = lock(&self.failures)
            .get_mut(method)
            .and_then(VecDeque::pop_front);
        failure.map_or(Ok(()), Err)
    }
}

impl IdentityProvider for FakeClerk {
    fn session_active(&self, session_id: &str) -> Result<bool> {
        self.called("session_active", &[session_id])?;
        Ok(self.records().session_active)
    }

    fn revoke_session(&self, session_id: &str) -> Result<()> {
        self.called("revoke_session", &[session_id])
    }

    fn user(&self, subject: &str) -> Result<Value> {
        self.called("user", &[subject])?;
        let user = self.records().users.get(subject).cloned();
        user.ok_or_else(|| Error::external("Clerk request failed; retry safely"))
    }

    fn staff_access_active(&self, subject: &str, organisation: &str) -> Result<bool> {
        self.called("staff_access_active", &[subject, organisation])?;
        Ok(!self
            .records()
            .removed_membership
            .as_ref()
            .is_some_and(|(user, org)| user == subject && org == organisation))
    }

    fn mcp_staff_access_active<'a>(
        &'a self,
        subject: &'a str,
        organisation: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<bool>> + Send + 'a>> {
        Box::pin(async move { self.staff_access_active(subject, organisation) })
    }

    fn organisation(&self, org_id: &str) -> Result<Option<Value>> {
        self.called("organisation", &[org_id])?;
        Ok(self.records().organisations.get(org_id).cloned())
    }

    fn ensure_organisation(&self, request: &NewOrganisation) -> Result<String> {
        self.called(
            "ensure_organisation",
            &[&request.slug, &request.operation_id],
        )?;
        Ok(self.records().next_id.clone())
    }

    fn memberships_for_user(&self, subject: &str) -> Result<Vec<Value>> {
        self.called("memberships_for_user", &[subject])?;
        Ok(self
            .records()
            .memberships_for_user
            .get(subject)
            .cloned()
            .unwrap_or_default())
    }

    fn membership(&self, org_id: &str, subject: &str) -> Result<Option<Value>> {
        self.called("membership", &[org_id, subject])?;
        let members = self
            .records()
            .members
            .get(org_id)
            .cloned()
            .unwrap_or_default();
        Ok(members
            .into_iter()
            .find(|member| member["public_user_data"]["user_id"] == subject))
    }

    fn members(&self, org_id: &str) -> Result<Vec<Value>> {
        self.called("members", &[org_id])?;
        Ok(self
            .records()
            .members
            .get(org_id)
            .cloned()
            .unwrap_or_default())
    }

    fn invitations(&self, org_id: &str) -> Result<Vec<Value>> {
        self.called("invitations", &[org_id])?;
        Ok(self
            .records()
            .invitations
            .get(org_id)
            .cloned()
            .unwrap_or_default())
    }

    fn invite(&self, org_id: &str, email: &str, invitation_id: Uuid) -> Result<Value> {
        self.called("invite", &[org_id, email, &invitation_id.to_string()])?;
        Ok(json!({"id": self.records().next_id}))
    }

    fn revoke_invitation(&self, org_id: &str, invitation_id: &str) -> Result<()> {
        self.called("revoke_invitation", &[org_id, invitation_id])
    }
}

/// The real local storage in a folder of its own, with a log of calls.
struct PausedRead {
    key: String,
    entered: tokio::sync::oneshot::Sender<()>,
    resume: mpsc::Receiver<()>,
}

pub struct FakeStorage {
    folder: PathBuf,
    local: LocalStorage,
    calls: Mutex<Vec<String>>,
    presigned: Mutex<Option<String>>,
    pause: Mutex<Option<PausedRead>>,
}

impl FakeStorage {
    fn new() -> Self {
        let folder = std::env::temp_dir().join(format!("firstout-test-{}", Uuid::new_v4()));
        Self {
            local: LocalStorage::new(&folder),
            folder,
            calls: Mutex::default(),
            presigned: Mutex::default(),
            pause: Mutex::default(),
        }
    }

    /// `"save <path>"`, `"read <reference>"`, `"overwrite ..."`, `"delete ..."`.
    pub fn calls(&self) -> Vec<String> {
        lock(&self.calls).clone()
    }

    pub fn folder(&self) -> &PathBuf {
        &self.folder
    }

    /// Behave like a bucket: download addresses are `<base>/<reference>`.
    pub fn presign_with(&self, base: &str) {
        *lock(&self.presigned) = Some(base.to_owned());
    }

    pub fn pause_read(&self, key: &str) -> (tokio::sync::oneshot::Receiver<()>, mpsc::Sender<()>) {
        let (entered, observed) = tokio::sync::oneshot::channel();
        let (release, resume) = mpsc::channel();
        *lock(&self.pause) = Some(PausedRead {
            key: key.to_owned(),
            entered,
            resume,
        });
        (observed, release)
    }

    fn wait_if_paused(&self, reference: &str) {
        let paused = {
            let mut gate = lock(&self.pause);
            if gate.as_ref().is_some_and(|gate| gate.key == reference) {
                gate.take()
            } else {
                None
            }
        };
        if let Some(gate) = paused {
            let _ = gate.entered.send(());
            let _ = gate.resume.recv_timeout(Duration::from_secs(8));
        }
    }

    fn called(&self, method: &str, argument: &str) {
        lock(&self.calls).push(format!("{method} {argument}"));
    }
}

impl Drop for FakeStorage {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

impl Storage for FakeStorage {
    fn save(&self, tenant: Uuid, relative_path: &str, data: &[u8]) -> Result<String> {
        self.called("save", relative_path);
        self.local.save(tenant, relative_path, data)
    }

    fn read(&self, tenant: Uuid, reference: &str) -> Result<Option<Vec<u8>>> {
        self.called("read", reference);
        self.wait_if_paused(reference);
        self.local.read(tenant, reference)
    }

    fn read_bounded(&self, tenant: Uuid, reference: &str, limit: usize) -> Result<BoundedFile> {
        self.called("read", reference);
        self.wait_if_paused(reference);
        self.local.read_bounded(tenant, reference, limit)
    }

    fn overwrite(&self, tenant: Uuid, reference: &str, data: &[u8]) -> Result<()> {
        self.called("overwrite", reference);
        self.local.overwrite(tenant, reference, data)
    }

    fn delete(&self, tenant: Uuid, reference: &str) -> Result<()> {
        self.called("delete", reference);
        self.local.delete(tenant, reference)
    }

    fn reference(&self, tenant: Uuid, relative_path: &str) -> Result<String> {
        self.local.reference(tenant, relative_path)
    }

    fn presigned_url(&self, tenant: Uuid, reference: &str, seconds: u32) -> Result<Option<String>> {
        self.local.presigned_url(tenant, reference, seconds)?;
        Ok(lock(&self.presigned)
            .as_ref()
            .map(|base| format!("{base}/{reference}")))
    }
}

/// Answers document requests in the order the test queued them.
#[derive(Default)]
pub struct FakeDocuments {
    answers: Mutex<VecDeque<Result<ModelAnswer>>>,
    requests: Mutex<Vec<Value>>,
}

impl FakeDocuments {
    /// The text the model answers with, usually JSON.
    pub fn answer(&self, content: &str) {
        self.answer_with(Ok(ModelAnswer::Body(json!({
            "model": "fixture-model",
            "choices": [{"message": {"content": content}}],
            "usage": {"prompt_tokens": 1, "completion_tokens": 1, "total_tokens": 2},
        }))));
    }

    pub fn answer_with(&self, answer: Result<ModelAnswer>) {
        lock(&self.answers).push_back(answer);
    }

    pub fn requests(&self) -> Vec<Value> {
        lock(&self.requests).clone()
    }
}

impl DocumentModel for FakeDocuments {
    fn complete(&self, request: &Value, _timeout: Duration) -> Result<ModelAnswer> {
        lock(&self.requests).push(request.clone());
        let queued = lock(&self.answers).pop_front();
        queued.unwrap_or_else(|| {
            Err(Error::unavailable(
                json!({"code": "document_llm_unconfigured"}),
            ))
        })
    }
}
