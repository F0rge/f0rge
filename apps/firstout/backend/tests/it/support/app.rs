//! The app under test with its own database, fakes and settings.

use std::{sync::Arc, thread, time::Duration};

use actix_web::web;
use diesel::{
    Connection, PgConnection, RunQueryDsl,
    connection::SimpleConnection,
    sql_query,
    sql_types::{Jsonb, Text},
};
use firstout_backend::{
    app::InProcess,
    application::{ports::Ports, startup},
    config::{Config, TenantIsolation},
    domain::{error::Result, identity::McpActor},
    infrastructure::{
        clerk::ClerkSessions,
        db::{Db, StatementLog, Tx},
        images::JpegImageProcessor,
        pdf::document::PdfDocumentPrinter,
    },
    state::AppState,
};
use futures_util::future::{Future, join};
use serde_json::Value;
use uuid::Uuid;

use super::{
    clerk::{self, Token},
    client::{Client, Response},
    database::TestDatabase,
    fakes::Fakes,
};

pub const OWNER_EMAIL: &str = "owner@example.com";

/// Never a real digest: nobody signs in with a password.
const NO_PASSWORD: &str = "fixture";

pub struct TestApp {
    state: AppState,
    in_process: InProcess,
    fakes: Fakes,
    statements: StatementLog,
    database: TestDatabase,
    team_id: Uuid,
}

/// Python's `conftest.py`: the secret it sets for every test, and the `clerk_test_verification`
/// fixture, enforced tenancy and the synthetic issuer.
fn test_config() -> Config {
    Config {
        jwt_secret: "test-jwt-secret-for-tests-only-32b".into(),
        tenant_isolation_mode: TenantIsolation::Enforced,
        frontend_proxy_secret: "synthetic-proxy-secret".into(),
        clerk_enabled: true,
        clerk_issuer: clerk::ISSUER.into(),
        clerk_authorized_parties: vec!["http://test".into(), "https://app.firstout.co.za".into()],
        ..Config::default()
    }
}

fn state_for(config: Config, fakes: &Fakes, url: &str, log: StatementLog) -> AppState {
    let ports = Ports {
        clock: fakes.clock.clone(),
        sessions: Arc::new(ClerkSessions::new(&config, clerk::key_source())),
        identity: fakes.clerk.clone(),
        storage: fakes.storage.clone(),
        images: Arc::new(JpegImageProcessor::default()),
        printer: Arc::new(PdfDocumentPrinter),
        documents: fakes.documents.clone(),
    };
    AppState::new(config, ports, Db::new(url, 5, Some(log)))
}

/// An app on any database, for tests that boot it more than once or without the harness's
/// own settings.
pub fn state_on(config: Config, url: &str) -> AppState {
    state_for(config, &Fakes::new(), url, StatementLog::default())
}

/// Python's session fixture: the real startup, with the boot fixtures on.
fn seed(database: &TestDatabase) {
    let config = Config {
        seed_boot_fixtures: true,
        ..test_config()
    };
    let state = state_for(
        config,
        &Fakes::new(),
        &database.app_url(),
        StatementLog::default(),
    );
    startup::run(&state).unwrap_or_else(|cause| panic!("startup failed: {cause}"));
}

impl TestApp {
    pub async fn new() -> Self {
        Self::with_config(|_| {}).await
    }

    /// `monkeypatch.setattr(settings, ...)`: change settings before the app is built.
    pub async fn with_config(change: impl FnOnce(&mut Config)) -> Self {
        Self::on(TestDatabase::new(seed), change).await
    }

    /// Only what the migrations leave: the home business and its reference rows, nobody in
    /// it, isolation active. For tests of startup itself.
    pub async fn unseeded(change: impl FnOnce(&mut Config)) -> Self {
        Self::on(TestDatabase::migrated_only(), change).await
    }

    async fn on(database: TestDatabase, change: impl FnOnce(&mut Config)) -> Self {
        let mut config = test_config();
        change(&mut config);
        let (fakes, statements) = (Fakes::new(), StatementLog::default());
        let state = state_for(config, &fakes, &database.app_url(), statements.clone());
        let team_id = value(
            &mut database.admin(),
            "SELECT to_jsonb(id) AS value FROM teams",
            &[],
        );
        Self {
            in_process: InProcess::new(state.clone()).await,
            team_id: team_id.as_str().unwrap().parse().unwrap(),
            state,
            fakes,
            statements,
            database,
        }
    }

    /// The same database and fakes under other settings, for a setting that changes
    /// half-way through a test.
    pub async fn reconfigured(&self, change: impl FnOnce(&mut Config)) -> Client {
        let mut config = self.state.config().clone();
        change(&mut config);
        let state = state_for(
            config,
            &self.fakes,
            &self.database.app_url(),
            self.statements.clone(),
        );
        Client::new(InProcess::new(state).await)
    }

    pub fn fakes(&self) -> &Fakes {
        &self.fakes
    }

    /// The home business every fixture belongs to.
    pub fn team_id(&self) -> Uuid {
        self.team_id
    }

    /// For tests of a use case no route reaches. Prefer HTTP.
    pub fn state(&self) -> &AppState {
        &self.state
    }

    /// One committed transaction as the app role in the home business.
    pub fn tx<T>(&self, work: impl FnOnce(&mut Tx<'_>) -> Result<T>) -> T {
        self.state
            .tx(Some(self.team_id), work)
            .unwrap_or_else(|cause| panic!("{cause}"))
    }

    /// The same app with another pool size, for tests of connection use.
    pub fn state_with_pool(&self, connections: u32) -> AppState {
        let db = Db::new(&self.database.app_url(), connections, None);
        AppState::new(self.state.config().clone(), self.state.ports().clone(), db)
    }

    /// The address the app itself connects to, as its restricted role.
    pub fn app_url(&self) -> String {
        self.database.app_url()
    }

    /// The same database as the superuser, who owns every table.
    pub fn admin_url(&self) -> String {
        self.database.admin_url()
    }

    /// Adds another business and returns its ID. Its Clerk organisation is `org_<slug>`.
    pub fn add_team(&self, slug: &str) -> Uuid {
        let id = Uuid::new_v4();
        self.sql(
            "INSERT INTO teams (id, name, slug, clerk_org_id, status, created_at, updated_at)
             VALUES ($1::uuid, $2, $2, 'org_' || $2, 'active', now(), now())",
            &[&id.to_string(), slug],
        );
        id
    }

    // Callers.

    /// Python's `async_client`: no session.
    pub fn anonymous(&self) -> Client {
        Client::new(self.in_process.clone())
    }

    /// Python's `owner_client`.
    pub async fn owner(&self) -> Client {
        self.sign_in(OWNER_EMAIL).await
    }

    /// Python's `authenticate_as`, for a colleague of the home business who exists.
    pub async fn sign_in(&self, email: &str) -> Client {
        let client = self.client_for(email);
        client.get("/api/v1/auth/me").await.expect(200);
        client
    }

    /// The same without checking that the session works.
    pub fn client_for(&self, email: &str) -> Client {
        self.anonymous().with_bearer(&self.token_for(email).sign())
    }

    /// Creates a colleague with this role and signs them in, Python's `sign_in_staff`.
    pub async fn staff(&self, email: &str, role: &str) -> Client {
        self.create_staff(email, role);
        self.sign_in(email).await
    }

    /// Adds a colleague to the home business, Python's `create_test_staff`.
    pub fn create_staff(&self, email: &str, role: &str) -> Uuid {
        let known = self.value(
            "SELECT to_jsonb(id) AS value FROM users WHERE email = $1",
            &[email],
        );
        let id = known
            .as_str()
            .map_or_else(Uuid::new_v4, |id| id.parse().unwrap());
        if known.is_null() {
            let values = [
                &id.to_string(),
                &self.team_id.to_string(),
                email,
                NO_PASSWORD,
                role,
            ];
            self.sql(
                "INSERT INTO users (id, team_id, email, password_hash, role, is_disabled, token_version, created_at, updated_at)
                 VALUES ($1::uuid, $2::uuid, $3, $4, $5, false, 0, now(), now())",
                &values,
            );
            self.sql(
                "INSERT INTO memberships (id, user_id, team_id, role, permission_source, is_disabled, is_legacy_home, created_at, updated_at)
                 VALUES (gen_random_uuid(), $1::uuid, $2::uuid, $3, 'legacy', false, true, now(), now())",
                &[&id.to_string(), &self.team_id.to_string(), role],
            );
        }
        self.link_to_clerk(id);
        id
    }

    /// Gives a person and their home business Clerk IDs if they have none.
    pub fn link_to_clerk(&self, user_id: Uuid) {
        self.sql(
            "UPDATE users SET clerk_user_id = coalesce(clerk_user_id, 'user_test_' || replace(id::text, '-', ''))
             WHERE id = $1::uuid",
            &[&user_id.to_string()],
        );
        self.sql(
            "UPDATE teams SET clerk_org_id = coalesce(clerk_org_id, 'org_test_' || replace(id::text, '-', ''))
             WHERE id = (SELECT team_id FROM users WHERE id = $1::uuid)",
            &[&user_id.to_string()],
        );
    }

    /// A valid session token for a colleague, to change claims on before signing.
    pub fn token_for(&self, email: &str) -> Token {
        let person = self.person(email);
        self.link_to_clerk(person);
        let row = self.value(
            "SELECT jsonb_build_object('subject', u.clerk_user_id, 'org', t.clerk_org_id, 'slug', t.slug) AS value
             FROM users u JOIN teams t ON t.id = u.team_id WHERE u.email = $1",
            &[email],
        );
        let text = |name: &str| row[name].as_str().unwrap();
        Token::new(text("subject")).organisation(text("org"), text("slug"))
    }

    /// For `client.acting_as(...)`.
    pub fn mcp_actor(&self, email: &str) -> McpActor {
        let person = self.person(email);
        self.link_to_clerk(person);
        McpActor::new(person, &self.clerk_org_id(), self.team_id).unwrap()
    }

    pub fn clerk_org_id(&self) -> String {
        let id = self.value(
            "SELECT to_jsonb(clerk_org_id) AS value FROM teams WHERE id = $1::uuid",
            &[&self.team_id.to_string()],
        );
        id.as_str().unwrap().to_owned()
    }

    /// The ID of a person who exists.
    pub fn person(&self, email: &str) -> Uuid {
        let id = self.value(
            "SELECT to_jsonb(id) AS value FROM users WHERE email = $1",
            &[email],
        );
        id.as_str()
            .unwrap_or_else(|| panic!("no such person: {email}"))
            .parse()
            .unwrap()
    }

    // The database, as a superuser: every business's rows, no policies.

    /// Runs one statement. `$1` and so on are text: cast them, as in `$1::uuid`. Columns
    /// that default to the active business get the home business.
    pub fn sql(&self, statement: &str, parameters: &[&str]) -> usize {
        let mut query = sql_query(statement).into_boxed();
        for parameter in parameters {
            query = query.bind::<Text, _>(*parameter);
        }
        query
            .execute(&mut self.admin())
            .unwrap_or_else(|cause| panic!("{cause}\n{statement}"))
    }

    /// The first row's `value` column, which must be `jsonb`; `null` without a row.
    pub fn value(&self, query: &str, parameters: &[&str]) -> Value {
        value(&mut self.admin(), query, parameters)
    }

    /// Every row of any query as a JSON object.
    pub fn rows(&self, query: &str, parameters: &[&str]) -> Vec<Value> {
        values(
            &mut self.admin(),
            &format!("SELECT to_jsonb(q) AS value FROM ({query}) q"),
            parameters,
        )
    }

    pub fn admin(&self) -> PgConnection {
        let mut admin = self.database.admin();
        sql_query("SELECT set_config('app.tenant_id', $1, false)")
            .bind::<Text, _>(self.team_id.to_string())
            .execute(&mut admin)
            .unwrap();
        admin
    }

    /// Lets `change` overtake `request`, which must answer 200: the change is made but not
    /// committed, the request reads the old row and then waits to write it, and only then is
    /// the change committed. Both writes must survive.
    pub async fn overtake(&self, change: &str, request: impl Future<Output = Response>) {
        let (mut other, mut watcher) = (self.admin(), self.admin());
        other.batch_execute(&format!("BEGIN; {change}")).unwrap();
        let holder = value(
            &mut other,
            "SELECT to_jsonb(pg_backend_pid()) AS value",
            &[],
        )
        .to_string();
        let commit = web::block(move || {
            let waits = "SELECT to_jsonb(count(*) > 0) AS value FROM pg_stat_activity
                         WHERE datname = current_database() AND wait_event_type = 'Lock'
                         AND $1::integer = ANY(pg_blocking_pids(pid))";
            let blocked = (0..1000).any(|_| {
                thread::sleep(Duration::from_millis(10));
                value(&mut watcher, waits, &[&holder]) == true
            });
            assert!(blocked, "the request never waited for the changed row");
            other.batch_execute("COMMIT").unwrap();
        });
        let (answer, committed) = join(request, commit).await;
        committed.unwrap();
        answer.expect(200);
    }

    /// A connection as the app role, with no business set.
    pub fn app_connection(&self) -> PgConnection {
        PgConnection::establish(&self.database.app_url()).unwrap()
    }

    /// The SQL the app ran since the last call, for query-count guards.
    pub fn take_statements(&self) -> Vec<String> {
        std::mem::take(&mut *self.statements.lock().unwrap())
    }

    // Shared lookups.

    /// Python's `_location_id_by_name`.
    pub async fn location_id(&self, client: &Client, name: &str) -> String {
        let locations = client.get("/api/v1/locations").await.expect(200);
        let found = locations
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["name"] == name);
        found.unwrap_or_else(|| panic!("no location {name}"))["id"]
            .as_str()
            .unwrap()
            .to_owned()
    }
}

#[derive(diesel::QueryableByName)]
struct Row {
    #[diesel(sql_type = diesel::sql_types::Nullable<Jsonb>)]
    value: Option<Value>,
}

fn values(conn: &mut PgConnection, query: &str, parameters: &[&str]) -> Vec<Value> {
    let mut boxed = sql_query(query).into_boxed();
    for parameter in parameters {
        boxed = boxed.bind::<Text, _>(*parameter);
    }
    let rows: Vec<Row> = boxed
        .load(conn)
        .unwrap_or_else(|cause| panic!("{cause}\n{query}"));
    rows.into_iter()
        .map(|row| row.value.unwrap_or_default())
        .collect()
}

fn value(conn: &mut PgConnection, query: &str, parameters: &[&str]) -> Value {
    values(conn, query, parameters)
        .into_iter()
        .next()
        .unwrap_or_default()
}

/// The row of a JSON list whose field has this value.
#[track_caller]
pub fn row<'a>(list: &'a Value, field: &str, wanted: &str) -> &'a Value {
    let rows = list
        .as_array()
        .unwrap_or_else(|| panic!("not a list: {list}"));
    rows.iter()
        .find(|row| row[field] == wanted)
        .unwrap_or_else(|| panic!("no {field} = {wanted} in {list}"))
}
