//! What Python's own tests leave open about the settings, the document template, the logo,
//! signing up and inviting staff: refusals, 422 bodies, number formats and stored scales. Each
//! answer is compared with the Python app's, as in `ledger_golden.rs`.

use actix_web::http::Method;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{
    ledger_golden::Transcript,
    support::{
        Client, TestApp,
        clerk::{Token, unix_now},
        factories::clerk::{WEBHOOK_SECRET, send_webhook, verified_person, webhook_headers},
    },
};

const SETTINGS: &str = "/api/v1/settings";
const TEMPLATE: &str = "/api/v1/settings/document-template";
const LOGO: &str = "/api/v1/settings/logo";
const SIGNUP: &str = "/api/v1/tenant-signup";
const INVITATIONS: &str = "/api/v1/organisations/current/invitations";

#[actix_web::test]
async fn python_string_strip_removes_information_separators_from_bin_rows() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let location = app.location_id(&owner, "Kramerville").await;
    let path = format!("/api/v1/locations/{location}/bins");
    let response = owner
        .post(
            &path,
            json!({"row_code": "\u{1c}\u{1d}z\u{1e}\u{1f}", "bay": 1, "level": 1}),
        )
        .await
        .expect(201);
    assert_eq!(response["code"], "Z-01-1");
    assert_eq!(response["row_code"], "Z");
}

#[actix_web::test]
async fn clerk_webhook_checks_the_next_signature_after_an_unreadable_digest() {
    let app =
        TestApp::with_config(|config| config.clerk_webhook_secret = WEBHOOK_SECRET.into()).await;
    let client = app.anonymous();
    let payload = json!({"type": "user.created"}).to_string();
    let mut headers = webhook_headers("msg_rotated", unix_now(), &payload);
    headers[2].1 = format!("v1,**** {}", headers[2].1);
    assert_eq!(
        send_webhook(&client, &headers, &payload).await.expect(200),
        json!({"status": "quarantined"})
    );
    assert_eq!(
        send_webhook(&client, &headers, &payload).await.expect(200),
        json!({"status": "duplicate"})
    );
    headers[2].1 = "v1,****".into();
    assert_eq!(
        send_webhook(&client, &headers, &payload).await.status(),
        400
    );
}

#[actix_web::test]
async fn settings_answer_as_python_did() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let warehouse = app.location_id(&owner, "Kramerville").await;
    let showroom = app.location_id(&owner, "Bedfordview").await;
    let mut log = Transcript::default();
    log.add("first", &owner.get(SETTINGS).await);
    let sequences = |items: Value| json!({"document_sequences": items});
    for body in [
        json!({}),
        json!({"unknown": 1}),
        json!({"vat_rate": null}),
        json!({"session_ttl_hours": 5}),
        json!({"session_ttl_hours": null, "legal_name": "Lost"}),
        json!({"session_ttl_hours": 0}),
        json!({"vat_rate": 0, "legal_name": "Lost"}),
        json!({"vat_rate": "1.01"}),
        json!({"vat_rate": "0.155", "home_currency": "usd"}),
        json!({"vat_rate": 0.1}),
        json!({"vat_rate": "0.15", "home_currency": "zar"}),
        json!({"home_currency": "rand"}),
        json!({"label_width_mm": 19, "label_height_mm": 301, "financial_year_start_month": 13}),
        json!({"label_width_mm": 50, "label_height_mm": "40", "label_show_name": "no", "label_show_logo": true, "label_show_barcode": null}),
        json!({"pick_priority": [showroom, warehouse], "always_prefer_warehouse": false}),
        json!({"pick_priority": ["x"]}),
        json!({"pick_priority": null, "legal_name": null, "address": null, "vat_number": null}),
        json!({"pick_priority": []}),
        json!({"legal_name": ""}),
        json!({"legal_name": " Padded ", "trading_name": "", "cipc_number": "2020/1", "bank_name": "Bank", "bank_account": "1", "bank_branch_code": "2"}),
        json!({"trading_name": null, "cipc_number": null, "bank_name": null, "bank_account": null, "bank_branch_code": null}),
        json!({"trading_name": "x".repeat(300)}),
        json!({"payment_terms_days": 366}),
        json!({"payment_terms_days": 0, "financial_year_start_month": 1}),
        json!({"default_receive_location_id": showroom}),
        json!({"default_till_location_id": warehouse}),
        json!({"default_till_location_id": Uuid::nil(), "legal_name": "Lost"}),
        json!({"default_receive_location_id": warehouse, "default_till_location_id": showroom}),
        json!({"default_receive_location_id": null}),
        json!({"max_till_discount_percent": "10", "po_approval_threshold_zar": 5.5}),
        json!({"max_till_discount_percent": "100.01", "po_approval_threshold_zar": -1}),
        json!({"max_till_discount_percent": "10.005"}),
        json!({"max_till_discount_percent": null, "po_approval_threshold_zar": "1000000000000000"}),
        json!({"max_till_discount_percent": null, "po_approval_threshold_zar": null}),
        json!({"till_hold_hours": "5"}),
        json!({"till_hold_hours": 5.0}),
        json!({"till_hold_hours": true}),
        json!({"till_hold_hours": 25}),
        json!({"till_hold_hours": 24}),
        sequences(json!([])),
        sequences(json!(null)),
        sequences(
            json!([{"doc_type": "invoice", "prefix": "tax", "padding": 6}, {"doc_type": "quote"}]),
        ),
        sequences(
            json!([{"doc_type": "invoice", "prefix": "A"}, {"doc_type": "invoice", "padding": 2}]),
        ),
        sequences(json!([{"doc_type": "bill", "prefix": "B"}, {"doc_type": "receipt"}])),
        sequences(json!([{"doc_type": "bill", "prefix": "B-1"}])),
        sequences(json!([{"doc_type": "bill", "padding": 13}, {"prefix": "X"}])),
        json!([]),
    ] {
        let step = body.to_string().replace(&warehouse, "warehouse");
        let step = step.replace(&showroom, "showroom");
        let step: String = step.chars().take(80).collect();
        log.add(&step, &owner.patch(SETTINGS, body).await);
    }
    log.add("after", &owner.get(SETTINGS).await);
    app.sql(
        "UPDATE locations SET is_archived = true WHERE id = $1::uuid",
        &[&showroom],
    );
    let archived = json!({"default_till_location_id": showroom});
    log.add("archived", &owner.patch(SETTINGS, archived).await);
    let till = app.sign_in("till@example.com").await;
    log.add("till reads", &till.get(SETTINGS).await);
    log.add("till writes", &till.patch(SETTINGS, json!({"x": 1})).await);
    log.add("no session", &app.anonymous().get(SETTINGS).await);
    log.compare("company_settings");
}

#[actix_web::test]
async fn the_document_template_answers_as_python_did() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let mut log = Transcript::default();
    log.add("standard", &owner.get(TEMPLATE).await);
    let wording =
        |title: &str| json!({"wording": {"quote": {"title": title, "number_label": "No"}}});
    for body in [
        json!({}),
        json!({"logo_height": 39, "footer": "x".repeat(501), "surprise": 1, "paid_stamp": "maybe"}),
        json!({"logo_height": 40.5}),
        json!({"accent_colour": "#12345G"}),
        json!({"accent_colour": 5, "columns": [], "wording": null}),
        json!({"accent_colour": "#ABCDEF", "logo_height": "120", "columns": {"discount": false}}),
        json!({"columns": {"price": true}}),
        json!({"sections": [{"key": "lines"}, {"key": "lines"}]}),
        json!({"sections": [{"visible": false}, {"key": "bank", "x": 1}]}),
        json!({"sections": [{"key": "bank", "visible": 0}]}),
        wording("  "),
        wording(""),
        wording(&"x".repeat(61)),
        wording(" Estimate "),
        json!({"wording": {"receipt": {"title": "R"}, "other": {}}}),
        json!({"wording": {"receipt": {"title": "R", "number_label": "N", "terms": "x".repeat(2001)}}}),
        json!([]),
    ] {
        let step: String = body.to_string().chars().take(80).collect();
        log.add(&step, &owner.put(TEMPLATE, body).await);
    }
    log.add("saved", &owner.get(TEMPLATE).await);
    let preview = format!("{TEMPLATE}/preview");
    for body in [
        json!({}),
        json!({"template": {}, "kind": "invoice", "sample_id": "x", "y": 1}),
        json!({"template": {"footer": 1}}),
    ] {
        log.add(&body.to_string(), &owner.post(&preview, body).await);
    }
    let till = app.sign_in("till@example.com").await;
    log.add("till reads", &till.get(TEMPLATE).await);
    log.add("till writes", &till.put(TEMPLATE, json!({})).await);
    log.add("till previews", &till.post(&preview, json!({})).await);
    log.compare("company_template");
}

#[actix_web::test]
async fn the_logo_answers_as_python_did() {
    const JPEG: &[u8] = include_bytes!("fixtures/logo.jpg");
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let mut log = Transcript::default();
    log.add("none", &owner.get(LOGO).await);
    let upload = async |client: &Client, files: &[(&str, &str, &str, &[u8])]| {
        let form = client.request(Method::POST, LOGO).multipart(&[], files);
        form.send().await
    };
    for (step, file) in [
        ("text", ("logo", "a.txt", "text/plain", &b"hello"[..])),
        ("empty", ("logo", "a.png", "image/png", &b""[..])),
        (
            "not a picture",
            ("logo", "a.png", "image/png", &b"hello"[..]),
        ),
        ("another field", ("photo", "a.jpg", "image/jpeg", JPEG)),
    ] {
        log.add(step, &upload(&owner, &[file]).await);
    }
    let till = app.sign_in("till@example.com").await;
    let logo = ("logo", "a.jpg", "IMAGE/JPEG; q=1", JPEG);
    log.add("till", &upload(&till, &[logo]).await);
    log.add("stored", &upload(&owner, &[logo]).await);
    let first = till.get(LOGO).await;
    assert_eq!(first.status(), 200);
    assert_eq!(first.header("content-type"), Some("image/jpeg"));
    assert_eq!(first.header("vary"), Some("Authorization"));
    log.add("replaced", &upload(&owner, &[logo]).await);
    let second = till.get(LOGO).await;
    assert_ne!(first.header("etag"), second.header("etag"));
    assert_eq!(first.bytes(), second.bytes());
    log.compare("company_logo");
}

#[actix_web::test]
async fn signing_up_and_inviting_answer_as_python_did() {
    let app = TestApp::with_config(|config| {
        config.tenant_signup_enabled = true;
        config.clerk_webhook_secret = WEBHOOK_SECRET.into();
    })
    .await;
    app.sql("UPDATE teams SET clerk_org_id = 'org_home'", &[]);
    let mut log = Transcript::default();
    let nobody = app.anonymous();
    log.add("status", &nobody.get(&format!("{SIGNUP}/status")).await);
    let preview = format!("{SIGNUP}/preview");
    for body in [
        json!({"name": " Shop ", "slug": " shop "}),
        json!({"name": " ", "slug": "Shop"}),
        json!({"name": "x", "slug": "admin", "legal_name": "", "location_name": "  "}),
        json!({"name": "x", "slug": "x".repeat(64), "address": "x".repeat(2001), "vat_number": "x".repeat(65)}),
        json!({"name": "x", "slug": "x-", "extra": 1}),
        json!({}),
    ] {
        let step: String = body.to_string().chars().take(80).collect();
        log.add(&step, &nobody.post(&preview, body).await);
    }
    verified_person(&app, "user_one", "One.Person@Example.com");
    let one = nobody.clone().with_bearer(&Token::new("user_one").sign());
    log.add("who", &one.get(&format!("{SIGNUP}/me")).await);
    log.add("not signed in", &nobody.post(SIGNUP, json!({})).await);
    let mut shops = Vec::new();
    for (slug, organisation) in [
        ("one", "org_1"),
        ("firstout", "org_2"),
        ("two", "org_2"),
        ("three", "org_3"),
        ("four", "org_4"),
    ] {
        app.fakes().clerk.records().next_id = organisation.into();
        let body = json!({"name": format!("Shop {slug}"), "slug": slug, "legal_name": " Legal ", "address": " A "});
        let answer = one.post(SIGNUP, body).await;
        log.add(slug, &answer);
        if slug == "one" {
            log.add("who now", &one.get(&format!("{SIGNUP}/me")).await);
        }
        shops.push(answer);
    }
    let other = json!({"name": "Other", "slug": "one"});
    log.add("the same address", &one.post(SIGNUP, other).await);
    // Their order is the database's choice, in Python too.
    let me = one.get(&format!("{SIGNUP}/me")).await.expect(200);
    let found = me["organisations"].as_array().unwrap().iter();
    let mut slugs: Vec<&str> = found.map(|row| row["slug"].as_str().unwrap()).collect();
    slugs.sort_unstable();
    assert_eq!(slugs, ["one", "three", "two"]);
    let token = Token::new("user_one").organisation("org_1", "one").sign();
    let owner = nobody.clone().with_bearer(&token);
    for path in [
        SETTINGS,
        "/api/v1/accounts",
        "/api/v1/category-maps",
        "/api/v1/locations",
        "/api/v1/roles",
        "/api/v1/users",
        "/api/v1/organisations/current",
        "/api/v1/organisations/current/staff-capacity",
        INVITATIONS,
    ] {
        log.add(path, &owner.get(path).await);
    }
    for body in [
        json!({"email": "no address", "role": ""}),
        json!({"email": "a@example.com", "role": "x".repeat(33), "extra": 1}),
        json!({"email": "a@example.com", "role": "nobody"}),
        json!({"email": "One.Person@Example.com", "role": "till"}),
        json!({"email": "Two@Example.com", "role": "till"}),
        json!({"email": "two@example.com", "role": "till"}),
        json!({"email": "two@example.com", "role": "books"}),
        json!({"email": "boss@example.com", "role": "owner"}),
    ] {
        log.add(&body.to_string(), &owner.post(INVITATIONS, body).await);
    }
    log.add(
        "capacity",
        &owner
            .get("/api/v1/organisations/current/staff-capacity")
            .await,
    );
    let listed = owner.get(INVITATIONS).await;
    log.add("invitations", &listed);
    let id = listed.expect(200)[0]["id"].as_str().unwrap().to_owned();
    for id in [id.as_str(), &id, &Uuid::nil().to_string(), "x"] {
        let path = format!("{INVITATIONS}/{id}");
        log.add("withdraw", &owner.delete(&path).await);
    }
    log.add("invitations after", &owner.get(INVITATIONS).await);
    let till = app.sign_in("till@example.com").await;
    log.add(
        "till: current",
        &till.get("/api/v1/organisations/current").await,
    );
    log.add(
        "till: capacity",
        &till
            .get("/api/v1/organisations/current/staff-capacity")
            .await,
    );
    log.add("till: list", &till.get(INVITATIONS).await);
    let body = json!({"email": "a@example.com", "role": "till"});
    log.add("till: invite", &till.post(INVITATIONS, body).await);

    for payload in [
        json!([]),
        json!({"type": 1}),
        json!({"type": "user.created"}),
        json!({"type": "organizationMembership.x", "data": null}),
    ] {
        let payload = payload.to_string();
        let headers = webhook_headers("msg_1", unix_now(), &payload);
        log.add(&payload, &send_webhook(&nobody, &headers, &payload).await);
    }
    log.add("unsigned", &send_webhook(&nobody, &[], "{}").await);
    log.add(
        "large",
        &send_webhook(&nobody, &[], &" ".repeat(1_000_001)).await,
    );
    let closed = app
        .reconfigured(|config| config.clerk_webhook_secret.clear())
        .await;
    log.add("no secret", &send_webhook(&closed, &[], "{}").await);
    log.compare("company_signup");
}

/// Two people change different settings at once, also in one row. Neither undoes the other.
#[actix_web::test]
async fn a_setting_changed_meanwhile_is_kept() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    owner.get(SETTINGS).await.expect(200);
    let body = json!({"legal_name": "Mine"});
    let change = "UPDATE team_settings SET address = 'Theirs'";
    app.overtake(change, owner.patch(SETTINGS, body)).await;
    let body = json!({"document_sequences": [{"doc_type": "invoice", "prefix": "TAX"}]});
    let change = "UPDATE document_sequences SET next_value = 9 WHERE doc_type = 'invoice'";
    app.overtake(change, owner.patch(SETTINGS, body)).await;
    let change = "UPDATE team_settings SET vat_number = 'Theirs'";
    app.overtake(change, owner.put(TEMPLATE, json!({"footer": "Mine"})))
        .await;
    let after = owner.get(SETTINGS).await.expect(200);
    assert_eq!(after["legal_name"], "Mine");
    assert_eq!(after["address"], "Theirs");
    assert_eq!(after["vat_number"], "Theirs");
    let sequences = after["document_sequences"].as_array().unwrap();
    let invoice = sequences.iter().find(|row| row["doc_type"] == "invoice");
    let expected = json!({"doc_type": "invoice", "prefix": "TAX", "padding": 4, "next_value": 9});
    assert_eq!(invoice, Some(&expected));
    let template = owner.get(TEMPLATE).await.expect(200);
    assert_eq!(template["template"]["footer"], "Mine");
}
