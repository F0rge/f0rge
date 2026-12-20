//! The Clerk adapter against a local stand-in for `api.clerk.com`.

use std::sync::{Arc, Mutex};

use actix_web::{App, HttpRequest, HttpResponse, HttpServer, http::StatusCode, web};
use firstout_backend::{
    application::ports::{IdentityProvider, NewOrganisation, SessionVerifier},
    config::{Config, TenantIsolation},
    domain::{
        clerk_profile::verified_primary_email,
        error::{Kind, Result},
        identity::SessionNeeds,
    },
    infrastructure::clerk::{ClerkApi, ClerkSessions, KeySource},
};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::clerk::{self, Token};

/// What the adapter sent.
#[derive(Debug, Clone)]
struct Sent {
    method: String,
    path: String,
    query: String,
    authorization: String,
    body: Value,
}

type Answer = fn(&Sent) -> (u16, Value);

async fn with_clerk<T: Send + 'static>(
    answer: Answer,
    work: impl FnOnce(&ClerkApi) -> Result<T> + Send + 'static,
) -> (Result<T>, Vec<Sent>) {
    with_server(answer, move |base| {
        let config = Config {
            clerk_secret_key: "synthetic-server-key".into(),
            ..Config::default()
        };
        work(&ClerkApi::with_base(&config, &format!("{base}/v1")))
    })
    .await
}

/// Runs `work` against a server that answers with `answer`, and returns what was sent.
async fn with_server<T: Send + 'static>(
    answer: Answer,
    work: impl FnOnce(&str) -> T + Send + 'static,
) -> (T, Vec<Sent>) {
    let sent = Arc::new(Mutex::new(Vec::new()));
    let log = web::Data::from(sent.clone());
    let respond = move |req: HttpRequest, body: web::Bytes, log: web::Data<Mutex<Vec<Sent>>>| async move {
        let header = req
            .headers()
            .get("authorization")
            .map(|value| value.to_str().unwrap().to_owned());
        let request = Sent {
            method: req.method().to_string(),
            path: req.path().to_owned(),
            query: req.query_string().to_owned(),
            authorization: header.unwrap_or_default(),
            body: serde_json::from_slice(&body).unwrap_or_default(),
        };
        let (status, body) = answer(&request);
        log.lock().unwrap().push(request);
        let mut response = HttpResponse::build(StatusCode::from_u16(status).unwrap());
        if let Some(target) = body["redirect_to"].as_str() {
            response.insert_header(("location", target));
        }
        response.json(body)
    };
    let server = HttpServer::new(move || {
        App::new()
            .app_data(log.clone())
            .default_service(web::to(respond))
    })
    .workers(1)
    .bind(("127.0.0.1", 0))
    .unwrap();
    let base = format!("http://{}", server.addrs()[0]);
    let running = server.run();
    let handle = running.handle();
    actix_web::rt::spawn(running);
    let result = web::block(move || work(&base)).await.unwrap();
    handle.stop(false).await;
    let sent = sent.lock().unwrap().clone();
    (result, sent)
}

#[actix_web::test]
async fn test_membership_uses_documented_collection_and_exact_subject() {
    let answer: Answer = |_| {
        (
            200,
            json!({"data": [
                {"id": "om_other", "public_user_data": {"user_id": "user_other"}},
                {"id": "om_expected", "public_user_data": {"user_id": "user_exact"}},
            ]}),
        )
    };
    let (found, sent) = with_clerk(answer, |clerk| {
        Ok((
            clerk.membership("org_safe", "user_exact")?,
            clerk.membership("org_safe", "user_missing")?,
        ))
    })
    .await;
    let (exact, missing) = found.unwrap();
    assert_eq!(exact.unwrap()["id"], "om_expected");
    assert_eq!(missing, None);
    assert_eq!(sent.len(), 2);
    for request in sent {
        assert_eq!(request.path, "/v1/organizations/org_safe/memberships");
        assert_eq!(request.authorization, "Bearer synthetic-server-key");
    }
}

fn new_business(slug: &str, operation_id: &str) -> NewOrganisation {
    NewOrganisation {
        name: "New business".into(),
        slug: slug.into(),
        created_by: "user_owner".into(),
        operation_id: operation_id.into(),
        max_members: 5,
    }
}

#[actix_web::test]
async fn test_organisation_recovery_rejects_unrelated_provider_org() {
    let answer: Answer = |_| {
        (
            200,
            json!({"id": "org_unrelated", "private_metadata": {"firstout_provisioning_id": "someone-else"}}),
        )
    };
    let (refused, _) = with_clerk(answer, |clerk| {
        clerk.ensure_organisation(&new_business("business", "operation-exact"))
    })
    .await;
    assert_eq!(refused.unwrap_err().kind(), Some(Kind::Conflict));
}

#[actix_web::test]
async fn test_create_organisation_seeds_only_five_members_and_recovery_marker() {
    let answer: Answer = |sent| match sent.method.as_str() {
        "GET" => (404, Value::Null),
        _ => (200, json!({"id": "org_new"})),
    };
    let (created, sent) = with_clerk(answer, |clerk| {
        clerk.ensure_organisation(&new_business("new-business", "attempt-id"))
    })
    .await;
    assert_eq!(created.unwrap(), "org_new");
    let methods: Vec<&str> = sent.iter().map(|request| request.method.as_str()).collect();
    assert_eq!(methods, ["GET", "POST"]);
    assert_eq!(sent[1].path, "/v1/organizations");
    assert_eq!(
        sent[1].body,
        json!({
            "name": "New business",
            "slug": "new-business",
            "created_by": "user_owner",
            "max_allowed_memberships": 5,
            "private_metadata": {"firstout_provisioning_id": "attempt-id", "firstout_owner_subject": "user_owner"},
        })
    );
}

#[actix_web::test]
async fn test_import_transport_recovers_only_exact_external_uuid_not_email() {
    let answer: Answer = |_| {
        (
            200,
            json!([
                {"id": "user_unrelated", "external_id": "other-local-uuid", "email_address": ["private@example.com"]},
                {"id": "user_existing", "external_id": "immutable-local-uuid", "username": "original_staff_username"},
            ]),
        )
    };
    let (id, sent) = with_clerk(answer, |clerk| {
        clerk.create_user(&json!({
            "external_id": "immutable-local-uuid",
            "email_address": ["private@example.com"],
            "username": "proposed_stable_username",
        }))
    })
    .await;
    assert_eq!(id.unwrap(), "user_existing");
    assert_eq!(sent.len(), 1);
    assert_eq!(
        (sent[0].method.as_str(), sent[0].path.as_str()),
        ("GET", "/v1/users")
    );
    assert!(
        sent[0]
            .query
            .split('&')
            .any(|pair| pair == "external_id=immutable-local-uuid"),
        "{}",
        sent[0].query
    );
}

#[actix_web::test]
async fn test_provider_errors_never_echo_sensitive_payload_or_upstream_body() {
    let answer: Answer = |_| {
        (
            500,
            json!({"error": "secret-user@example.com synthetic-password-digest"}),
        )
    };
    let (failed, _) = with_clerk(answer, |clerk| {
        clerk.create_user(
            &json!({"external_id": "uuid", "password_digest": "synthetic-password-digest"}),
        )
    })
    .await;
    let error = failed.unwrap_err();
    assert_eq!(error.kind(), Some(Kind::ExternalService));
    let shown = format!("{error} {error:?}");
    assert!(
        !shown.contains("synthetic-password") && !shown.contains("secret-user"),
        "{shown}"
    );
}

#[actix_web::test]
async fn test_verified_email_must_be_primary_and_available() {
    let mut profile = json!({
        "primary_email_address_id": "email_primary",
        "email_addresses": [
            {"id": "email_secondary", "email_address": "verified@example.com", "verification": {"status": "verified"}},
            {"id": "email_primary", "email_address": "primary@example.com", "verification": {"status": "unverified"}},
        ],
    });
    assert!(verified_primary_email(&profile).is_err());
    profile["email_addresses"][1]["verification"]["status"] = json!("verified");
    assert_eq!(
        verified_primary_email(&profile).unwrap(),
        "primary@example.com"
    );
    profile["banned"] = json!(true);
    assert!(verified_primary_email(&profile).is_err());
}

#[actix_web::test]
async fn test_invite_uses_server_authority_without_coarse_admin_impersonation() {
    let answer: Answer = |sent| match sent.method.as_str() {
        "GET" => (200, json!({"data": []})),
        _ => (200, json!({"id": "orginv_sent"})),
    };
    let invitation = Uuid::new_v4();
    let (invited, sent) = with_clerk(answer, move |clerk| {
        clerk.invite("org_home", "staff@example.com", invitation)
    })
    .await;
    assert_eq!(invited.unwrap()["id"], "orginv_sent");
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[1].path, "/v1/organizations/org_home/invitations");
    assert_eq!(sent[1].body.get("inviter_user_id"), None);
    assert_eq!(sent[1].body["role"], "org:member");
    assert_eq!(
        sent[1].body["public_metadata"],
        json!({"firstout_invitation_id": invitation})
    );
}

/// httpx follows no redirect, so neither the request nor its key goes anywhere else.
#[actix_web::test]
async fn clerk_redirects_are_refused() {
    let answer: Answer = |sent| match sent.path.as_str() {
        "/elsewhere" => (200, json!({})),
        _ => (307, json!({"redirect_to": "/elsewhere"})),
    };
    let (refused, sent) = with_clerk(answer, |clerk| clerk.revoke_session("sess_1")).await;
    assert_eq!(refused.unwrap_err().kind(), Some(Kind::ExternalService));
    assert_eq!(sent.len(), 1, "{sent:?}");
}

fn enforced_config() -> Config {
    Config {
        tenant_isolation_mode: TenantIsolation::Enforced,
        clerk_enabled: true,
        clerk_issuer: clerk::ISSUER.into(),
        clerk_authorized_parties: vec!["http://test".into()],
        ..Config::default()
    }
}

/// The key set is public, and urllib, which PyJWT uses, follows redirects.
#[actix_web::test]
async fn the_key_set_may_be_behind_a_redirect() {
    let answer: Answer = |sent| match sent.path.as_str() {
        "/moved.json" => (200, clerk::jwks()),
        _ => (302, json!({"redirect_to": "/moved.json"})),
    };
    let (session, _) = with_server(answer, |base| {
        let source = KeySource::Jwks(format!("{base}/jwks.json"));
        let sessions = ClerkSessions::new(&enforced_config(), source);
        sessions.verify(
            &Token::new("user_remote").sign(),
            SessionNeeds::ActiveSession,
        )
    })
    .await;
    assert_eq!(session.unwrap().user_id, "user_remote");
}

/// Not in Python: PyJWT did this there.
#[actix_web::test]
async fn session_keys_are_downloaded_once_and_again_for_an_unknown_key() {
    let answer: Answer = |_| (200, clerk::jwks());
    let (outcome, sent) = with_server(answer, |base| {
        let sessions = ClerkSessions::new(
            &enforced_config(),
            KeySource::Jwks(format!("{base}/jwks.json")),
        );
        let token = Token::new("user_remote");
        let verify = |token: &str| sessions.verify(token, SessionNeeds::ActiveSession);
        let known = [verify(&token.sign()), verify(&token.sign())];
        (
            known.map(|session| session.unwrap().user_id),
            verify(&token.sign_as("another-key")).is_err(),
        )
    })
    .await;
    assert_eq!(
        outcome,
        (["user_remote".to_owned(), "user_remote".to_owned()], true)
    );
    assert_eq!(sent.len(), 2);
}
