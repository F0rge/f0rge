//! Trade customers sign in with Clerk and reach only the customer a business approved.

use diesel::{
    RunQueryDsl,
    result::{DatabaseErrorKind, Error as DieselError},
    sql_query,
};
use futures_util::future::join;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{
    Client, OWNER_EMAIL, TestApp,
    clerk::Token,
    factories::clerk::{person_with, verified_person},
};

const SUBJECT: &str = "user_customer";
const EMAIL: &str = "customer@example.com";
const ACCEPT: &str = "/api/v1/portal/invitations/accept";
const ME: &str = "/api/v1/portal/me";
const ORGANISATIONS: &str = "/api/v1/portal/organisations";
const RETIRED_COOKIE: &str = "firstout_customer_session";

/// Python's `portal_provider`: Clerk knows the customer by a verified address.
async fn portal_app() -> TestApp {
    let app = TestApp::with_config(|config| {
        // The key retired tokens were signed with.
        config.jwt_secret = "test-jwt-secret-for-tests-only-32b".into();
    })
    .await;
    verified_person(&app, SUBJECT, EMAIL);
    app
}

async fn trade_customer(staff: &Client, name: &str) -> String {
    let body = json!({"name": name, "customer_type": "trade"});
    let customer = staff.post("/api/v1/customers", body).await.expect(201);
    customer["id"].as_str().unwrap().to_owned()
}

/// Invites the customer and returns the invitation and the token in its link.
async fn invite(staff: &Client, customer_id: &str) -> (Value, String) {
    let path = format!("/api/v1/customers/{customer_id}/portal-invitations");
    let invitation = staff.post(&path, json!({"email": EMAIL})).await.expect(201);
    let url = reqwest::Url::parse(invitation["invitation_url"].as_str().unwrap()).unwrap();
    assert!(url.query().is_none());
    let token = url.fragment().unwrap().strip_prefix("token=").unwrap();
    (invitation.clone(), token.to_owned())
}

/// Python's `invitation(client)`: the customer, the invitation and its token.
async fn invitation(staff: &Client) -> (String, Value, String) {
    let customer = trade_customer(staff, "Approved trade customer").await;
    let (invitation, token) = invite(staff, &customer).await;
    (customer, invitation, token)
}

/// The customer's own session, Python's `personal_headers()`.
fn personal(app: &TestApp) -> Client {
    app.anonymous().with_bearer(&Token::new(SUBJECT).sign())
}

fn choosing(client: Client, access_id: &str) -> Client {
    client.with_header("X-Firstout-Portal-Access", access_id)
}

async fn accept(client: &Client, token: &str) -> Value {
    client
        .post(ACCEPT, json!({"token": token}))
        .await
        .expect(201)
}

fn count(app: &TestApp, table: &str) -> Value {
    app.value(
        &format!("SELECT to_jsonb(count(*)) AS value FROM {table}"),
        &[],
    )
}

fn id(record: &Value) -> &str {
    record["id"].as_str().unwrap()
}

#[actix_web::test]
async fn test_customer_enrollment_is_scoped_one_use_and_creates_no_staff() {
    let app = portal_app().await;
    let owner = app.owner().await;
    let before = (count(&app, "users"), count(&app, "memberships"));

    let (customer_id, invite, token) = invitation(&owner).await;
    let customer = personal(&app);
    let access = accept(&customer, &token).await;
    assert_eq!(access["customer_id"], customer_id.as_str());
    let portal = choosing(customer.clone(), id(&access));
    assert_eq!(
        portal.get(ME).await.expect(200)["customer_id"],
        customer_id.as_str()
    );
    assert_eq!(portal.get("/api/v1/portal/catalogue").await.status(), 200);
    assert_eq!(
        portal.get("/api/v1/portal/orders").await.expect(200),
        json!([])
    );
    assert_eq!(portal.get("/api/v1/auth/me").await.status(), 401);
    assert_eq!(portal.get("/api/v1/users").await.status(), 401);
    assert_eq!(
        customer.get(ORGANISATIONS).await.expect(200)[0]["id"],
        access["id"]
    );
    let again = customer.post(ACCEPT, json!({"token": token})).await;
    assert_eq!(again.status(), 400);
    // Email is enrollment evidence only; later authorization is immutable subject.
    verified_person(&app, SUBJECT, "changed-after-enrollment@example.com");
    assert_eq!(portal.get(ME).await.status(), 200);
    let path = format!("/api/v1/customers/{customer_id}/portal-invitations");
    let listed = owner.get(&path).await.expect(200);
    assert_eq!(listed[0]["status"], "accepted");
    assert!(
        !listed[0]
            .as_object()
            .unwrap()
            .contains_key("invitation_url")
    );

    assert_eq!(
        (count(&app, "users"), count(&app, "memberships")),
        before,
        "enrolling a customer creates no staff"
    );
    let accounts = app.rows(
        "SELECT password_hash FROM customer_portal_users WHERE customer_id = $1::uuid",
        &[&customer_id],
    );
    assert_eq!(accounts, [json!({"password_hash": "!clerk-only"})]);
    let approved = app
        .rows(
            "SELECT token_hash, accepted_by_clerk_user_id FROM portal_invitations WHERE id = $1::uuid",
            &[id(&invite)],
        )
        .remove(0);
    assert_ne!(approved["token_hash"], token.as_str());
    assert_eq!(approved["accepted_by_clerk_user_id"], SUBJECT);
}

#[actix_web::test]
async fn test_invite_requires_active_verified_recipient_and_current_approval() {
    for (invalid, status) in [
        ("recipient", 403),
        ("unverified", 400),
        ("pending", 401),
        ("expired", 400),
        ("revoked", 400),
    ] {
        let app = portal_app().await;
        let owner = app.owner().await;
        let (customer_id, invite, token) = invitation(&owner).await;
        match invalid {
            "recipient" => verified_person(&app, SUBJECT, "other@example.com"),
            "unverified" => person_with(&app, SUBJECT, EMAIL, "unverified"),
            "expired" => {
                app.sql(
                    "UPDATE portal_invitations
                     SET expires_at = (now() AT TIME ZONE 'utc') - interval '1 second' WHERE id = $1::uuid",
                    &[id(&invite)],
                );
            }
            "revoked" => {
                let path = format!(
                    "/api/v1/customers/{customer_id}/portal-invitations/{}",
                    id(&invite)
                );
                assert_eq!(owner.delete(&path).await.status(), 204);
            }
            _ => {}
        }
        let session = if invalid == "pending" {
            "pending"
        } else {
            "active"
        };
        let token_of_person = Token::new(SUBJECT).claim("sts", session).sign();
        let response = app
            .anonymous()
            .with_bearer(&token_of_person)
            .post(ACCEPT, json!({"token": token}))
            .await;
        assert_eq!(response.status(), status, "{invalid}: {}", response.text());
        assert_eq!(count(&app, "portal_access"), 0, "{invalid}");
    }
}

#[actix_web::test]
async fn test_portal_selector_revocation_and_old_credentials_cannot_bypass_clerk() {
    let app = portal_app().await;
    let owner = app.owner().await;
    let (customer_id, _, token) = invitation(&owner).await;
    let customer = personal(&app);
    let access = accept(&customer, &token).await;
    let access_id = id(&access);
    let own = choosing(customer.clone(), access_id);
    let someone_else = app
        .anonymous()
        .with_bearer(&Token::new("user_other").sign());
    let pending = app
        .anonymous()
        .with_bearer(&Token::new(SUBJECT).claim("sts", "pending").sign());
    for refused in [
        customer.clone(),
        choosing(someone_else, access_id),
        choosing(customer.clone(), &Uuid::new_v4().to_string()),
        choosing(pending, access_id),
    ] {
        assert_eq!(refused.get(ME).await.status(), 401);
    }

    let old = Token::new(&Uuid::new_v4().to_string())
        .claim("typ", "customer")
        .claim("team_id", app.team_id().to_string())
        .sign_with_secret();
    let owner = owner.with_cookie(RETIRED_COOKIE, &old);
    let retired = choosing(owner.clone().with_bearer(&old), access_id);
    assert_eq!(retired.get(ME).await.status(), 401);
    let login = json!({"email": EMAIL, "password": "old-password"});
    assert_eq!(
        owner.post("/api/v1/portal/login", login).await.status(),
        400
    );
    let account = json!({"email": EMAIL, "password": "new-password"});
    let accounts = format!("/api/v1/customers/{customer_id}/portal-users");
    assert_eq!(owner.post(&accounts, account).await.status(), 400);

    let approval = format!("/api/v1/customers/{customer_id}/portal-access/{access_id}");
    assert_eq!(owner.delete(&approval).await.status(), 204);
    assert_eq!(own.get(ME).await.status(), 401);
    assert_eq!(customer.get(ORGANISATIONS).await.expect(200), json!([]));
}

#[actix_web::test]
async fn test_staff_membership_disable_is_separate_but_global_identity_blocks_portal() {
    let app = portal_app().await;
    let owner = app.owner().await;
    let buyer = app.person("buyer@example.com").to_string();
    app.sql(
        "UPDATE users SET clerk_user_id = $2 WHERE id = $1::uuid",
        &[&buyer, SUBJECT],
    );
    let disabled = app.sql(
        "UPDATE memberships SET is_disabled = true WHERE user_id = $1::uuid AND is_legacy_home",
        &[&buyer],
    );
    assert_eq!(disabled, 1);

    let (_, _, token) = invitation(&owner).await;
    let customer = personal(&app);
    let access = accept(&customer, &token).await;
    let portal = choosing(customer.clone(), id(&access));
    assert_eq!(portal.get(ME).await.status(), 200);

    app.sql(
        "UPDATE users SET is_disabled = true WHERE id = $1::uuid",
        &[&buyer],
    );
    assert_eq!(portal.get(ME).await.status(), 401);
    assert_eq!(customer.get(ORGANISATIONS).await.status(), 401);
    let other = trade_customer(&owner, "Another approved customer").await;
    let (_, other_token) = invite(&owner, &other).await;
    let blocked = customer.post(ACCEPT, json!({"token": other_token})).await;
    assert_eq!(blocked.status(), 401);
}

#[actix_web::test]
async fn test_portal_directories_reject_foreign_organisation_references() {
    let app = portal_app().await;
    let owner = app.owner().await;
    let customer = trade_customer(&owner, "Scoped customer").await;
    let foreign = app.add_team("foreign-portal-business").to_string();
    let (portal_user, foreign_customer) = (Uuid::new_v4().to_string(), Uuid::new_v4().to_string());
    app.sql(
        "INSERT INTO customer_portal_users (id, customer_id, email, password_hash, is_disabled, created_at, updated_at)
         VALUES ($1::uuid, $2::uuid, 'scoped@example.com', '!clerk-only', false, now(), now())",
        &[&portal_user, &customer],
    );
    app.sql(
        "INSERT INTO customers (id, team_id, name, customer_type, created_at, updated_at)
         VALUES ($1::uuid, $2::uuid, 'Foreign scoped customer', 'trade', now(), now())",
        &[&foreign_customer, &foreign],
    );
    // Both independent directory links must agree with the business row tenant.
    let inviter = app.person(OWNER_EMAIL);
    let access = |subject: &str, customer: &str, name: &str| {
        format!(
            "INSERT INTO portal_access (id, clerk_user_id, organisation_id, portal_user_id, customer_id, customer_name, email)
             VALUES (gen_random_uuid(), '{subject}', '{foreign}', '{portal_user}', '{customer}', '{name}', 'scoped@example.com')"
        )
    };
    for statement in [
        format!(
            "INSERT INTO portal_invitations (id, organisation_id, customer_id, email, token_hash, expires_at, invited_by_user_id)
             VALUES (gen_random_uuid(), '{foreign}', '{customer}', 'scoped@example.com', repeat('a', 64),
                     now() + interval '1 hour', '{inviter}')"
        ),
        access("user_scoped", &customer, "Scoped customer"),
        access(
            "user_foreign_portal_pair",
            &foreign_customer,
            "Foreign scoped customer",
        ),
    ] {
        // Each statement commits on its own, so a deferred key is checked too.
        let refused = sql_query(&statement).execute(&mut app.admin());
        assert!(
            matches!(
                refused,
                Err(DieselError::DatabaseError(
                    DatabaseErrorKind::ForeignKeyViolation,
                    _
                ))
            ),
            "{refused:?}: {statement}"
        );
    }
}

#[actix_web::test]
async fn test_portal_choices_and_authorization_hide_unavailable_business_rows() {
    for change in ["disabled", "retail", "wrong_customer"] {
        let app = portal_app().await;
        let owner = app.owner().await;
        let (customer_id, _, token) = invitation(&owner).await;
        let customer = personal(&app);
        let access = accept(&customer, &token).await;
        let changed = match change {
            "disabled" => app.sql(
                "UPDATE customer_portal_users SET is_disabled = true
                 WHERE id = (SELECT portal_user_id FROM portal_access WHERE id = $1::uuid)",
                &[id(&access)],
            ),
            "retail" => app.sql(
                "UPDATE customers SET customer_type = 'retail' WHERE id = $1::uuid",
                &[&customer_id],
            ),
            _ => {
                let wrong = trade_customer(&owner, "Other same-tenant customer").await;
                app.sql(
                    "UPDATE portal_access SET customer_id = $2::uuid WHERE id = $1::uuid",
                    &[id(&access), &wrong],
                )
            }
        };
        assert_eq!(changed, 1, "{change}");
        assert_eq!(
            customer.get(ORGANISATIONS).await.expect(200),
            json!([]),
            "{change}"
        );
        let portal = choosing(customer, id(&access));
        assert_eq!(portal.get(ME).await.status(), 401, "{change}");
    }
}

fn other_portal_owner(app: &TestApp) -> Client {
    let other = app.add_team("other-portal-business").to_string();
    app.sql(
        "INSERT INTO memberships (id, user_id, team_id, role, permission_source, is_disabled, is_legacy_home, created_at, updated_at)
         VALUES (gen_random_uuid(), $1::uuid, $2::uuid, 'owner', 'legacy', false, false, now(), now())",
        &[&app.person(OWNER_EMAIL).to_string(), &other],
    );
    app.anonymous().with_bearer(
        &app.token_for(OWNER_EMAIL)
            .organisation("org_other-portal-business", "other-portal-business")
            .sign(),
    )
}

#[actix_web::test]
async fn test_same_customer_identity_selects_only_approved_organisation_bindings() {
    let app = portal_app().await;
    let owner = app.owner().await;
    let other_staff = other_portal_owner(&app);

    let customer = personal(&app);
    let (own_customer, _, own_token) = invitation(&owner).await;
    let own = accept(&customer, &own_token).await;
    let other_customer = trade_customer(&other_staff, "Other approved customer").await;
    let (_, other_token) = invite(&other_staff, &other_customer).await;
    let accepted = accept(&customer, &other_token).await;

    let choices = customer.get(ORGANISATIONS).await.expect(200);
    assert_eq!(choices.as_array().unwrap().len(), 2);
    for (access, expected_customer) in [(own, own_customer), (accepted, other_customer)] {
        let me = choosing(customer.clone(), id(&access))
            .get(ME)
            .await
            .expect(200);
        assert_eq!(me["customer_id"], expected_customer.as_str());
    }
}

#[actix_web::test]
async fn test_concurrent_invite_claims_create_one_customer_binding() {
    // A business with an approver who is nobody's colleague, so no membership can hide in
    // the counts.
    let app = TestApp::unseeded(|_| {}).await;
    verified_person(&app, SUBJECT, EMAIL);
    let token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    let (actor, customer) = (Uuid::new_v4().to_string(), Uuid::new_v4().to_string());
    let team = app.team_id().to_string();
    app.sql(
        "INSERT INTO users (id, team_id, email, password_hash, role, is_disabled, token_version, created_at, updated_at)
         VALUES ($1::uuid, $2::uuid, 'owned-concurrent-approver@example.com', 'retained-test-hash', 'owner', false, 0, now(), now())",
        &[&actor, &team],
    );
    app.sql(
        "INSERT INTO customers (id, name, customer_type, created_at, updated_at)
         VALUES ($1::uuid, 'Owned concurrent customer', 'trade', now(), now())",
        &[&customer],
    );
    app.sql(
        "INSERT INTO portal_invitations (id, organisation_id, customer_id, email, token_hash, expires_at, invited_by_user_id)
         VALUES (gen_random_uuid(), $1::uuid, $2::uuid, $3, encode(sha256($4::bytea), 'hex'),
                 (now() AT TIME ZONE 'utc') + interval '1 hour', $5::uuid)",
        &[&team, &customer, EMAIL, &token, &actor],
    );

    let person = personal(&app);
    let claim = || person.post(ACCEPT, json!({"token": token}));
    let (first, second) = join(claim(), claim()).await;
    let mut statuses = [first.status(), second.status()];
    statuses.sort_unstable();
    assert_eq!(statuses, [201, 400], "{} {}", first.text(), second.text());
    assert_eq!(count(&app, "portal_access"), 1);
    assert_eq!(count(&app, "customer_portal_users"), 1);
    assert_eq!(count(&app, "memberships"), 0);
}

#[actix_web::test]
async fn populated_portal_catalogues_and_histories_respect_customer_and_business_selection() {
    use crate::support::factories::{portal::portal_client, skus::priced_sku};

    let app = portal_app().await;
    let owner = app.owner().await;
    let other_owner = other_portal_owner(&app);
    let same_sku = priced_sku(&owner, "PORTAL-OWN-ITEM", "200.00").await;
    let foreign_sku = priced_sku(&other_owner, "PORTAL-FOREIGN-ITEM", "300.00").await;
    let (own_customer, _, own_token) = invitation(&owner).await;
    let personal = personal(&app);
    let own_access = accept(&personal, &own_token).await;
    let own = choosing(personal.clone(), id(&own_access));

    let unrelated_customer = trade_customer(&owner, "Other buyer in same business").await;
    let unrelated = portal_client(
        &app,
        &owner,
        &unrelated_customer,
        "user_second_buyer",
        "second@example.com",
    )
    .await;
    let other_customer = trade_customer(&other_owner, "Other approved business buyer").await;
    let (_, other_token) = invite(&other_owner, &other_customer).await;
    let other_access = accept(&personal, &other_token).await;
    let other = choosing(personal.clone(), id(&other_access));
    let orders = "/api/v1/portal/orders";
    let catalogue = "/api/v1/portal/catalogue";
    let body = |sku: &Value| json!({"lines": [{"sku_id":sku["id"], "qty":1}]});
    let own_draft = own.post(orders, body(&same_sku)).await.expect(201);
    let unrelated_draft = unrelated.post(orders, body(&same_sku)).await.expect(201);
    let other_draft = other.post(orders, body(&foreign_sku)).await.expect(201);
    assert_eq!(own_draft["customer_id"], own_customer);
    assert_eq!(unrelated_draft["customer_id"], unrelated_customer);
    assert_eq!(other_draft["customer_id"], other_customer);

    for (client, order, sku) in [
        (&own, own_draft, same_sku.clone()),
        (&unrelated, unrelated_draft, same_sku),
        (&other, other_draft, foreign_sku.clone()),
    ] {
        let history = client.get(orders).await.expect(200);
        assert_eq!(history.as_array().unwrap().len(), 1);
        assert_eq!(history[0]["id"], order["id"]);
        let items = client.get(catalogue).await.expect(200);
        assert_eq!(items.as_array().unwrap().len(), 1);
        assert_eq!(items[0]["id"], sku["id"]);
    }
    assert_eq!(own.post(orders, body(&foreign_sku)).await.status(), 404);
    let wrong_host = own
        .clone()
        .with_header("Host", "other-portal-business.app.firstout.co.za");
    assert_eq!(wrong_host.get(orders).await.status(), 403);
    let placed = count(&app, "sales_orders");
    let own_sku = own.get(catalogue).await.expect(200)[0].clone();
    assert_eq!(
        wrong_host.post(orders, body(&own_sku)).await.expect(403),
        wrong_host.get(orders).await.expect(403),
    );
    let revoke = format!(
        "/api/v1/customers/{own_customer}/portal-access/{}",
        id(&own_access)
    );
    assert_eq!(owner.delete(&revoke).await.status(), 204);
    assert_eq!(own.get(orders).await.status(), 401);
    assert_eq!(own.get(catalogue).await.status(), 401);
    assert_eq!(
        own.post(orders, body(&own_sku)).await.expect(401),
        own.get(orders).await.expect(401),
    );
    assert_eq!(count(&app, "sales_orders"), placed);
    assert_eq!(
        other
            .get(orders)
            .await
            .expect(200)
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[actix_web::test]
async fn portal_logout_clears_the_retired_cookie_with_the_configured_security() {
    let app = TestApp::new().await;
    for secure in [false, true] {
        let client = app
            .reconfigured(|config| config.cookie_secure = secure)
            .await;
        let response = client.post("/api/v1/portal/logout", Value::Null).await;
        assert_eq!(response.status(), 204);
        let cookie = response.header("set-cookie").unwrap().to_owned();
        assert!(
            cookie.starts_with(&format!("{RETIRED_COOKIE}=\"\";")),
            "{cookie}"
        );
        let mut attributes: Vec<_> = cookie
            .split("; ")
            .skip(1)
            .filter(|part| !part.starts_with("expires="))
            .collect();
        attributes.sort_unstable();
        let mut expected = vec!["Max-Age=0", "Path=/", "SameSite=lax"];
        expected.extend(secure.then_some("Secure"));
        assert_eq!(attributes, expected, "{cookie}");
    }
}
