//! Document template: validation, defaults, save, live preview and what prints.

use serde_json::{Value, json};

use crate::support::{Client, Response, TestApp, pdf};

const URL: &str = "/api/v1/settings/document-template";
const PRINTED: &str = "Deliver after 10am please.";
const INTERNAL: &str = "Customer haggled hard.";

/// Python's `DocumentTemplate().model_dump(mode="json")`, written by the Python model.
fn default_template() -> Value {
    serde_json::from_str(include_str!("fixtures/document_template.json")).unwrap()
}

/// The template with these top-level fields replaced.
fn with(template: &Value, changes: Value) -> Value {
    let mut changed = template.clone();
    for (name, value) in changes.as_object().unwrap() {
        changed[name] = value.clone();
    }
    changed
}

/// The text with every run of white space as one space.
fn flat(pdf: &[u8]) -> String {
    let text = pdf::text(pdf);
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[track_caller]
fn assert_prints(text: &str, wanted: &[&str], unwanted: &[&str]) {
    for part in wanted {
        assert!(text.contains(part), "{part:?} missing from {text}");
    }
    for part in unwanted {
        assert!(!text.contains(part), "{part:?} printed in {text}");
    }
}

async fn preview(owner: &Client, body: Value) -> Response {
    owner.post(&format!("{URL}/preview"), body).await
}

/// The PDF of a preview that must succeed.
async fn previewed(owner: &Client, body: Value) -> Vec<u8> {
    let response = preview(owner, body).await;
    assert_eq!(response.status(), 200, "{}", response.text());
    assert_eq!(response.header("content-type"), Some("application/pdf"));
    response.bytes().to_vec()
}

async fn invoice(owner: &Client, extra: Value) -> Value {
    let customer = owner
        .post("/api/v1/customers", json!({"name": "Invoice Customer"}))
        .await
        .expect(201);
    let body = json!({
        "customer_id": customer["id"],
        "issue_date": "2026-09-01",
        "lines": [{"description": "Oak table", "qty": 1, "unit_ex_vat": "1000.00"}],
        "note_printed": PRINTED,
        "note_internal": INTERNAL,
    });
    owner
        .post("/api/v1/invoices", with(&body, extra))
        .await
        .expect(201)
}

#[actix_web::test]
async fn test_template_validation() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let base = default_template();
    for bad in [
        json!({"accent_colour": "blue"}),
        json!({"accent_colour": "#12345"}),
        json!({"logo_height": 200}),
        json!({"font": "comic"}),
        json!({"sections": [{"key": "signature", "visible": true}]}),
        json!({"sections": [{"key": "lines"}, {"key": "lines"}]}),
        json!({"surprise": true}),
    ] {
        let response = owner.put(URL, with(&base, bad.clone())).await;
        assert_eq!(response.status(), 422, "{bad}");
    }
    let mut blank_title = base;
    blank_title["wording"]["quote"] = json!({"title": " ", "number_label": "No"});
    assert_eq!(owner.put(URL, blank_title).await.status(), 422);
}

#[actix_web::test]
async fn test_save_and_reload() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    // Python builds the model first, which already normalises both fields. The route uses the
    // same model, so it gets them as a client may write them.
    let template = with(
        &default_template(),
        json!({
            "accent_colour": "#0F62FE",
            "sections": [{"key": "terms"}, {"key": "lines", "visible": false}],
        }),
    );
    let body = owner.put(URL, template).await.expect(200);
    assert_eq!(body["is_default"], false);
    assert_eq!(body["template"]["accent_colour"], "#0f62fe");
    // Sections it did not list come back, visible, after the ones it did.
    let sections = body["template"]["sections"].as_array().unwrap();
    assert_eq!(sections[0]["key"], "terms");
    assert_eq!(sections[1]["key"], "lines");
    assert_eq!(sections.len(), 7);
    assert_eq!(
        owner.get(URL).await.expect(200)["template"],
        body["template"]
    );
}

#[actix_web::test]
async fn test_preview_without_a_document_uses_sample_data() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let mut template = default_template();
    template["wording"]["quote"]["title"] = json!("Estimate");
    for (kind, title) in [
        ("invoice", "Tax invoice"),
        ("quote", "Estimate"),
        ("credit_note", "Credit note"),
        ("receipt", "Payment receipt"),
    ] {
        let pdf = previewed(&owner, json!({"template": template, "kind": kind})).await;
        pdf::assert_openable(&pdf);
        assert_prints(&flat(&pdf), &[title, "Sample Customer"], &[]);
    }
    // The draft was only previewed, never saved.
    assert_eq!(owner.get(URL).await.expect(200)["is_default"], true);
}

#[actix_web::test]
async fn test_preview_on_a_real_invoice() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let staff = owner
        .post(
            "/api/v1/sales-staff",
            json!({"name": "Thandiwe Mokoena", "short_name": "Thandi"}),
        )
        .await
        .expect(201);
    let invoice = invoice(&owner, json!({"sales_staff_id": staff["id"]})).await;
    let mut template = default_template();
    template["wording"]["invoice"]["terms"] = json!("Strictly 30 days.");
    let on_invoice = |template: &Value, kind: &str| json!({"template": template, "kind": kind, "sample_id": invoice["id"]});

    let text = flat(&previewed(&owner, on_invoice(&template, "invoice")).await);
    let shown = [
        invoice["invoice_number"].as_str().unwrap(),
        "Served by Thandi",
        "Seller",
        "Buyer",
        "Paid",
        "Balance owing",
        PRINTED,
        "Strictly 30 days.",
        "ON STATEMENT",
    ];
    assert_prints(&text, &shown, &[INTERNAL]);

    // Hidden sections and the stamp setting are honoured.
    for section in template["sections"].as_array_mut().unwrap() {
        if ["notes", "terms", "payments"].contains(&section["key"].as_str().unwrap()) {
            section["visible"] = json!(false);
        }
    }
    template["paid_stamp"] = json!(false);
    let hidden = flat(&previewed(&owner, on_invoice(&template, "invoice")).await);
    let gone = [
        PRINTED,
        "Strictly 30 days.",
        "Balance owing",
        "ON STATEMENT",
        INTERNAL,
    ];
    assert_prints(&hidden, &[], &gone);

    // An id of another kind is not found through that kind's service.
    let wrong = preview(&owner, on_invoice(&template, "quote")).await;
    assert_eq!(wrong.status(), 404);
    assert_ne!(wrong.detail(), "Not Found", "the route must exist");
}

#[actix_web::test]
async fn test_preview_on_a_real_payment_receipt() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let invoice = invoice(&owner, json!({})).await;
    let payment = owner
        .post(
            "/api/v1/payments",
            json!({
                "direction": "in",
                "invoice_id": invoice["id"],
                "amount": "25.00",
                "currency": "ZAR",
                "paid_on": "2026-09-02",
                "tender": "eft",
            }),
        )
        .await
        .expect(201);
    let mut template = default_template();
    template["wording"]["receipt"]["title"] = json!("Receipt preview");
    let pdf = previewed(
        &owner,
        json!({"template": template, "kind": "receipt", "sample_id": payment["id"]}),
    )
    .await;
    let shown = [
        "Receipt preview",
        payment["payment_number"].as_str().unwrap(),
        invoice["invoice_number"].as_str().unwrap(),
        "Invoice Customer",
    ];
    assert_prints(&flat(&pdf), &shown, &["Sample Customer"]);
}

#[actix_web::test]
async fn test_a_bad_stored_template_never_breaks_the_pdf() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let mut template = default_template();
    template["footer"] = json!("Registered in South Africa.");
    owner.put(URL, template.clone()).await.expect(200);
    let invoice = invoice(&owner, json!({})).await;
    let path = format!("/api/v1/invoices/{}/pdf", invoice["id"].as_str().unwrap());
    let printed = async |stored: Value| {
        let changed = app.sql(
            "UPDATE team_settings SET document_template = $1::jsonb WHERE team_id = $2::uuid",
            &[&stored.to_string(), &app.team_id().to_string()],
        );
        assert_eq!(changed, 1);
        let pdf = owner.get(&path).await;
        assert_eq!(pdf.status(), 200, "{}", pdf.text());
        flat(pdf.bytes())
    };

    // A key from another release is ignored; the rest of the saved template still prints.
    let text = printed(with(&template, json!({"watermark": "x"}))).await;
    assert_prints(&text, &["Registered in South Africa."], &[]);
    // An invalid value falls back to the defaults.
    let text = printed(with(&template, json!({"logo_height": 5000}))).await;
    assert_prints(
        &text,
        &["Thank you for your business."],
        &["Registered in South Africa."],
    );
    // Saving stays strict.
    let strict = owner
        .put(URL, with(&template, json!({"watermark": "x"})))
        .await;
    assert_eq!(strict.status(), 422);
}

/// Python renders `sample_document(kind)` directly with a seller of its own. The preview
/// without a document prints the same sample, and the settings name the seller.
#[actix_web::test]
async fn test_every_layout_option_renders() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    owner
        .patch(
            "/api/v1/settings",
            json!({
                "legal_name": "Example Pty Ltd",
                "address": "1 Test Street",
                "vat_number": "4000000001",
                "bank_name": "Example Bank",
                "bank_account": "000000",
            }),
        )
        .await
        .expect(200);
    let base = default_template();
    for kind in ["invoice", "quote", "credit_note", "receipt"] {
        for options in [
            json!({}),
            json!({"logo_position": "left", "font": "serif", "table_header": "lines"}),
            json!({"logo_position": "centre", "font": "mono", "density": "compact"}),
            json!({"table_header": "solid", "accent_colour": "#198038", "columns": {"line_vat": false}}),
        ] {
            let body = json!({"template": with(&base, options), "kind": kind});
            pdf::assert_openable(&previewed(&owner, body).await);
        }
    }
    let quote = previewed(&owner, json!({"template": base, "kind": "quote"})).await;
    let shown = [
        "Disc.",
        "5.00%",
        "SOFA-001",
        "Use QUO-0001 as your payment reference.",
    ];
    assert_prints(&flat(&quote), &shown, &[]);
    let hidden = with(
        &base,
        json!({"columns": {"discount": false, "sku_ref": false}}),
    );
    let quote = previewed(&owner, json!({"template": hidden, "kind": "quote"})).await;
    assert_prints(&flat(&quote), &["(5.00% discount)"], &["Disc.", "SOFA-001"]);
}
