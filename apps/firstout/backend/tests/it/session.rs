//! The request extractors no route of this lane uses yet, on small routes of their own.

use actix_web::{App, HttpMessage, test, web};
use diesel::{QueryableByName, RunQueryDsl, sql_query, sql_types::Text};
use firstout_backend::{
    api::{
        reply::{Reply, ok},
        session::{Account, Portal, Staff},
    },
    application::{
        locations, portal_identity,
        staff_access::{self, Credential},
    },
    domain::{
        error::{Error, Kind, Result},
        identity::{ClerkSession, SessionNeeds},
        locations::LocationType,
        permissions::Require,
    },
    infrastructure::db::Tx,
};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{TestApp, clerk::Token};

#[derive(QueryableByName)]
struct Isolation {
    #[diesel(sql_type = Text)]
    transaction_isolation: String,
}

fn isolation(tx: &mut Tx<'_>) -> Result<String> {
    let row: Isolation = sql_query("SHOW transaction_isolation").get_result(&mut **tx)?;
    Ok(row.transaction_isolation)
}

async fn snapshot(staff: Staff) -> Reply {
    ok(staff
        .snapshot()
        .run(Require::STAFF, (), |tx, ()| isolation(tx))
        .await?)
}

async fn plain(staff: Staff) -> Reply {
    ok(staff
        .run(Require::STAFF, (), |tx, ()| isolation(tx))
        .await?)
}

/// Commits a location, then fails: the first transaction must survive.
async fn steps(staff: Staff) -> Reply {
    staff
        .run_steps(Require::LOCATION_MUTATE, (), |steps, ()| {
            steps.tx(|tx| locations::create(tx, "Saved first", LocationType::Warehouse))?;
            steps.tx(|tx| {
                locations::create(tx, "Lost with the refusal", LocationType::Warehouse)?;
                Err::<(), Error>(Error::conflict("refused"))
            })
        })
        .await?;
    ok(())
}

async fn portal(portal: Portal) -> Reply {
    let customer = portal
        .run((), |tx, ()| Ok(tx.portal()?.portal_user_id))
        .await?;
    ok(customer)
}

async fn businesses(account: Account) -> Reply {
    let names = account
        .run((), |state, session, ()| {
            let found = portal_identity::organisations(state, session)?;
            Ok(found
                .into_iter()
                .map(|named| named.organisation_name)
                .collect::<Vec<_>>())
        })
        .await?;
    ok(names)
}

async fn onboarding(account: Account) -> Reply {
    ok(account
        .on_main_host()
        .run((), |_, session, ()| Ok(session.user_id.clone()))
        .await?)
}

/// Calls one of the routes above and returns the status and body.
async fn call(
    app: &TestApp,
    path: &str,
    headers: &[(&str, &str)],
    actor: Option<&str>,
) -> (u16, Value) {
    let service = test::init_service(
        App::new()
            .app_data(web::Data::new(app.state_with_pool(1)))
            .route("/snapshot", web::get().to(snapshot))
            .route("/plain", web::get().to(plain))
            .route("/steps", web::get().to(steps))
            .route("/portal", web::get().to(portal))
            .route("/businesses", web::get().to(businesses))
            .route("/onboarding", web::get().to(onboarding)),
    )
    .await;
    let mut request = test::TestRequest::with_uri(path).insert_header(("host", "test"));
    for (name, value) in headers {
        request = request.insert_header((*name, *value));
    }
    let request = request.to_request();
    if let Some(email) = actor {
        request.extensions_mut().insert(app.mcp_actor(email));
    }
    let response = test::call_service(&service, request).await;
    let status = response.status().as_u16();
    (
        status,
        serde_json::from_slice(&test::read_body(response).await).unwrap_or_default(),
    )
}

#[actix_web::test]
async fn a_snapshot_reads_one_consistent_view() {
    let app = TestApp::new().await;
    let buyer = Some("buyer@example.com");
    assert_eq!(
        call(&app, "/plain", &[], buyer).await,
        (200, json!("read committed"))
    );
    assert_eq!(
        call(&app, "/snapshot", &[], buyer).await,
        (200, json!("repeatable read"))
    );
}

#[actix_web::test]
async fn steps_commit_one_by_one() {
    let app = TestApp::new().await;
    assert_eq!(
        call(&app, "/steps", &[], Some("buyer@example.com")).await.0,
        403
    );
    assert_eq!(
        call(&app, "/steps", &[], Some("warehouse@example.com"))
            .await
            .0,
        409
    );
    let names = app.rows(
        "SELECT name FROM locations WHERE name LIKE 'Saved%' OR name LIKE 'Lost%'",
        &[],
    );
    assert_eq!(names, [json!({"name": "Saved first"})]);
}

struct Customer<'a> {
    app: &'a TestApp,
    id: Uuid,
    session: ClerkSession,
    token: String,
}

const EMAIL: &str = "buyer@trade.example.com";

impl<'a> Customer<'a> {
    fn new(app: &'a TestApp) -> Self {
        let id = Uuid::new_v4();
        app.sql(
            "INSERT INTO customers (id, name, customer_type, created_at, updated_at) VALUES ($1::uuid, 'Trade House', 'trade', now(), now())",
            &[&id.to_string()],
        );
        let token = Token::new("user_trade").sign();
        let session = app
            .state()
            .ports()
            .sessions
            .verify(&token, SessionNeeds::ActiveSession)
            .unwrap();
        Self {
            app,
            id,
            session,
            token,
        }
    }

    /// As the owner of the business.
    fn as_owner<T>(&self, work: impl FnOnce(&mut Tx<'_>) -> Result<T>) -> Result<T> {
        let owner = Credential::Mcp(self.app.mcp_actor("owner@example.com"));
        self.app.state().tx(None, |tx| {
            staff_access::enter(tx, &owner)?;
            work(tx)
        })
    }

    fn accept(&self, token: &str, email: &str) -> Result<portal_identity::NamedAccess> {
        self.app.state().tx(None, |tx| {
            portal_identity::accept(tx, &self.session, token, email)
        })
    }

    async fn enter(&self, access_id: Uuid) -> (u16, Value) {
        let (bearer, access) = (format!("Bearer {}", self.token), access_id.to_string());
        let headers = [
            ("authorization", bearer.as_str()),
            ("x-firstout-portal-access", access.as_str()),
        ];
        call(self.app, "/portal", &headers, None).await
    }
}

#[track_caller]
fn refused<T: std::fmt::Debug>(result: Result<T>, kind: Kind) {
    assert_eq!(result.unwrap_err().kind(), Some(kind));
}

#[actix_web::test]
async fn a_trade_customer_enters_only_with_a_current_approval() {
    let app = TestApp::new().await;
    let customer = Customer::new(&app);
    let invite = || {
        customer
            .as_owner(|tx| portal_identity::invite(tx, customer.id, " Buyer@Trade.example.com "))
            .unwrap()
    };

    let (revoked, revoked_token) = invite();
    customer
        .as_owner(|tx| portal_identity::revoke_invitation(tx, customer.id, revoked.id))
        .unwrap();
    refused(customer.accept(&revoked_token, EMAIL), Kind::Validation);

    let (invitation, token) = invite();
    assert_eq!(invitation.email, EMAIL);
    let stored = app.rows("SELECT token_hash FROM portal_invitations", &[]);
    assert!(stored.iter().all(|row| row["token_hash"] != token.as_str()));
    refused(
        customer.accept(&token, "someone@else.example.com"),
        Kind::Forbidden,
    );
    let access = customer.accept(&token, EMAIL).unwrap().access;
    refused(customer.accept(&token, EMAIL), Kind::Validation);
    let (_, second) = invite();
    refused(customer.accept(&second, EMAIL), Kind::Conflict);

    assert_eq!(
        customer.enter(access.id).await,
        (200, json!(access.portal_user_id))
    );
    assert_eq!(customer.enter(Uuid::new_v4()).await.0, 401);
    let bearer = format!("Bearer {}", customer.token);
    let no_choice = call(&app, "/portal", &[("authorization", &bearer)], None).await;
    assert_eq!(
        no_choice,
        (401, json!({"detail": "Select approved customer access"}))
    );
    let malformed = call(
        &app,
        "/portal",
        &[
            ("authorization", &bearer),
            ("x-firstout-portal-access", "x"),
        ],
        None,
    )
    .await;
    assert_eq!(
        (malformed.0, &malformed.1["detail"][0]["loc"]),
        (422, &json!(["header", "X-Firstout-Portal-Access"]))
    );
    assert_eq!(
        call(&app, "/businesses", &[("authorization", &bearer)], None).await,
        (200, json!(["Firstout"]))
    );
    // A customer is nobody to the staff API.
    assert_eq!(
        call(&app, "/plain", &[("authorization", &bearer)], None)
            .await
            .0,
        401
    );

    customer
        .as_owner(|tx| portal_identity::revoke_access(tx, customer.id, access.id))
        .unwrap();
    assert_eq!(customer.enter(access.id).await.0, 401);
    assert_eq!(
        call(&app, "/businesses", &[("authorization", &bearer)], None).await,
        (200, json!([]))
    );
    let restored = customer.accept(&second, EMAIL).unwrap().access;
    assert_eq!(restored.id, access.id);
    assert_eq!(customer.enter(access.id).await.0, 200);

    app.sql(
        "UPDATE customers SET customer_type = 'retail' WHERE id = $1::uuid",
        &[&customer.id.to_string()],
    );
    assert_eq!(customer.enter(access.id).await.0, 401);
}

#[actix_web::test]
async fn portal_staff_calls_need_the_customer_permission_and_a_trade_customer() {
    let app = TestApp::new().await;
    let customer = Customer::new(&app);
    let buyer = Credential::Mcp(app.mcp_actor("buyer@example.com"));
    let denied = app.state().tx(None, |tx| {
        staff_access::enter(tx, &buyer)?;
        portal_identity::invitations(tx, customer.id)
    });
    refused(denied, Kind::Forbidden);
    refused(
        customer.as_owner(|tx| portal_identity::invitations(tx, Uuid::new_v4())),
        Kind::NotFound,
    );
    app.sql("UPDATE customers SET is_archived = true", &[]);
    refused(
        customer.as_owner(|tx| portal_identity::invite(tx, customer.id, EMAIL)),
        Kind::Validation,
    );
}

#[actix_web::test]
async fn onboarding_belongs_to_the_main_host() {
    let app = TestApp::new().await;
    let bearer = format!("Bearer {}", Token::new("user_new").sign());
    let on = |host: &'static str| {
        let bearer = bearer.clone();
        let app = &app;
        async move {
            call(
                app,
                "/onboarding",
                &[("host", host), ("authorization", &bearer)],
                None,
            )
            .await
        }
    };
    assert_eq!(on("app.firstout.co.za").await, (200, json!("user_new")));
    let refused = on("firstout.app.firstout.co.za").await;
    assert_eq!(refused.0, 401);
    assert!(
        refused.1["detail"]
            .as_str()
            .unwrap()
            .contains("main application")
    );
    assert_eq!(on("evil.example").await.0, 400);
}
