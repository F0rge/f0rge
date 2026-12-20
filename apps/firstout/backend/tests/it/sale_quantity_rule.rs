//! The sale quantity rule: a SKU's "sold in multiples of" and "minimum quantity".
//!
//! Checked per line by Sale line pricing; sales.price_override may break it; a saved line
//! whose quantity is unchanged is not checked again (ADR 0002's kept-value rule). Its message
//! is tested in `src/domain/sale_line_pricing.rs`.

use chrono::Utc;
use firstout_backend::{
    application::sale_line_pricing::authority_of,
    domain::{
        error::{Error, Refusal},
        sale_line_pricing::{PricingAuthority, SaleLineRequest, SalePricePreview},
        skus::Sku,
        time::shop_date,
    },
};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{
    sale_line_pricing::{NOBODY, price, reload, retail_customer, saved, sku},
    support::{
        Client, OWNER_EMAIL, Response, TestApp,
        factories::{
            customers::customer,
            laybys::layby_payload,
            portal::portal_client,
            roles::create_role,
            skus::{priced_sku, set_sell_rule},
            stock::stocked_at_bedfordview,
            till::{HELD, PRICE_PREVIEW, SALES, basket, fill_basket, line, stocked},
        },
    },
};

const QUOTES: &str = "/api/v1/quotes";
const MULTIPLES: &str = "Oslo dining chair is sold in multiples of 2.";
const MULTIPLES_AND_MINIMUM: &str = "Oslo dining chair is sold in multiples of 2, minimum 4.";

fn ruled_sku(app: &TestApp, our_ref: &str, multiple: i64, minimum: i64) -> Sku {
    let id = sku(app, our_ref, "100.00", None).id;
    set_sell_rule(app, &id.to_string(), multiple, minimum);
    app.sql(
        "UPDATE skus SET name = 'Oslo dining chair' WHERE id = $1::uuid",
        &[&id.to_string()],
    );
    reload(app, id)
}

/// The payload of Python's `SaleQuantityRuleError`.
#[track_caller]
fn rule_refusal(result: Result<SalePricePreview, Error>) -> Value {
    match result {
        Err(Error::Refused(refusal)) => {
            let Refusal { detail, .. } = *refusal;
            assert_eq!(detail["code"], "sale_quantity_rule", "{detail}");
            detail
        }
        other => panic!("expected the quantity rule: {other:?}"),
    }
}

#[actix_web::test]
async fn test_preview_reports_and_enforcing_refuses_with_the_offending_lines() {
    let app = TestApp::new().await;
    let sku = ruled_sku(&app, "QR-BROKEN", 2, 4);
    let fine = ruled_sku(&app, "QR-FINE", 2, 2);
    let customer = retail_customer(&app);
    let lines = [SaleLineRequest::of(&sku, 3), SaleLineRequest::of(&fine, 2)];

    let preview = price(&app, &customer, &lines, NOBODY, false).unwrap();
    let [broken, ok] = preview.lines.as_slice() else {
        panic!("two lines expected")
    };
    assert_eq!(broken.blocked_by, Some("quantity_rule"));
    assert_eq!(broken.quantity_rule.as_deref(), Some(MULTIPLES_AND_MINIMUM));
    // The amounts are still the line's: the rule does not change a price.
    assert_eq!(broken.ex_vat, Decimal::from(300));
    assert_eq!((ok.blocked_by, &ok.quantity_rule), (None, &None));

    let refused = rule_refusal(price(&app, &customer, &lines, NOBODY, true));
    assert_eq!(
        refused,
        json!({
            "code": "sale_quantity_rule",
            "message": MULTIPLES_AND_MINIMUM,
            "lines": [{
                "sku_id": sku.id,
                "our_ref": "QR-BROKEN",
                "name": "Oslo dining chair",
                "qty": 3,
                "sell_multiple": 2,
                "min_sell_qty": 4,
                "message": MULTIPLES_AND_MINIMUM,
            }],
        })
    );
}

#[actix_web::test]
async fn test_price_override_may_break_the_rule_and_still_sees_it() {
    let app = TestApp::new().await;
    let sku = ruled_sku(&app, "QR-OVER", 2, 2);
    let customer = retail_customer(&app);
    let line = [SaleLineRequest::of(&sku, 1)];
    let overrides = PricingAuthority {
        can_override: true,
        ..NOBODY
    };
    for authority in [overrides, PricingAuthority::system()] {
        let priced = price(&app, &customer, &line, authority, true).unwrap();
        assert_eq!(priced.lines[0].blocked_by, None);
        // The till shows this as a notice: a batch is being broken.
        assert_eq!(priced.lines[0].quantity_rule.as_deref(), Some(MULTIPLES));
    }
    // A portal order has no authority.
    let nobody = app.tx(|tx| authority_of(tx, None));
    rule_refusal(price(&app, &customer, &line, nobody, true));
}

#[actix_web::test]
async fn test_a_permission_refusal_comes_before_the_quantity_rule() {
    let app = TestApp::new().await;
    let sku = ruled_sku(&app, "QR-FIRST", 2, 2);
    let customer = retail_customer(&app);
    let line = [SaleLineRequest {
        discount_percent: Decimal::from(5),
        ..SaleLineRequest::of(&sku, 1)
    }];
    let preview = price(&app, &customer, &line, NOBODY, false).unwrap();
    assert_eq!(preview.lines[0].blocked_by, Some("till.discount"));
    assert!(preview.lines[0].quantity_rule.is_some());
}

#[actix_web::test]
async fn test_free_text_and_kit_lines() {
    let app = TestApp::new().await;
    let customer = retail_customer(&app);
    let free = [SaleLineRequest::free_text(3, Decimal::from(10))];
    let priced = price(&app, &customer, &free, NOBODY, true).unwrap();
    assert_eq!(priced.lines[0].quantity_rule, None);

    // A kit line is checked against the kit's own rule; its components' rules do not apply.
    let kit = ruled_sku(&app, "QR-KIT", 1, 1);
    let component = ruled_sku(&app, "QR-PART", 4, 4);
    app.sql(
        "INSERT INTO sku_bom_lines (id, parent_sku_id, component_sku_id, qty, created_at, updated_at)
         VALUES (gen_random_uuid(), $1::uuid, $2::uuid, 1, now(), now())",
        &[&kit.id.to_string(), &component.id.to_string()],
    );
    let priced = price(
        &app,
        &customer,
        &[SaleLineRequest::of(&kit, 1)],
        NOBODY,
        true,
    );
    assert_eq!(priced.unwrap().lines[0].quantity_rule, None);
    set_sell_rule(&app, &kit.id.to_string(), 2, 2);
    let kit = reload(&app, kit.id);
    let line = [SaleLineRequest::of(&kit, 1)];
    rule_refusal(price(&app, &customer, &line, NOBODY, true));
}

#[actix_web::test]
async fn test_a_saved_quantity_is_kept_and_a_changed_one_is_checked() {
    let app = TestApp::new().await;
    let sku = ruled_sku(&app, "QR-SAVED", 2, 2);
    let customer = retail_customer(&app);
    let with_line = |quantity| SaleLineRequest {
        saved: Some(saved("100.00", "0", 3)),
        ..SaleLineRequest::of(&sku, quantity)
    };
    let with_quantity = |quantity| SaleLineRequest {
        saved_quantity: Some(3),
        ..SaleLineRequest::of(&sku, quantity)
    };
    for line in [with_line(3), with_quantity(3)] {
        let priced = price(&app, &customer, &[line], NOBODY, true).unwrap();
        let line = &priced.lines[0];
        assert_eq!((line.blocked_by, &line.quantity_rule), (None, &None));
    }
    // Fewer units is a change too.
    for line in [with_line(5), with_quantity(1)] {
        rule_refusal(price(&app, &customer, &[line], NOBODY, true));
    }
}

#[actix_web::test]
async fn test_sales_order_and_trade_portal_refuse_an_off_rule_quantity() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let sku = priced_sku(&owner, "QR-PORTAL", "100.00").await;
    let sku_id = sku["id"].as_str().unwrap();
    set_sell_rule(&app, sku_id, 2, 2);
    let customer_id = customer("Rule trade customer")
        .with("customer_type", "trade")
        .create_id(&owner)
        .await;
    let portal = portal_client(
        &app,
        &owner,
        &customer_id,
        "user_trade_rule",
        "rule@trade.example",
    )
    .await;
    let order = async |quantity: i64| {
        let body = json!({"lines": [{"sku_id": sku_id, "qty": quantity}]});
        portal.post("/api/v1/portal/orders", body).await
    };

    // The trade portal's only sales-order path: a draft with no staff member. Python calls
    // `SalesOrdersService.create_draft` for the first of these and the portal for the rest.
    let refused = order(3).await.expect(409);
    assert_eq!(refused["detail"]["code"], "sale_quantity_rule");
    let refused = order(1).await.expect(409);
    assert_eq!(refused["detail"]["lines"][0]["qty"], 1);
    let placed = order(2).await.expect(201);
    assert_eq!(placed["status"], "draft");
}

// Every staff sale document, as a seller without sales.price_override.

async fn seller(app: &TestApp, owner: &Client) -> Client {
    let role = create_role(
        owner,
        "Quantity rule seller",
        &["till.sell", "sales.quotes", "sales.laybys", "books.mutate"],
    )
    .await;
    app.staff(
        "qty-rule-seller@example.com",
        role["slug"].as_str().unwrap(),
    )
    .await
}

#[track_caller]
fn assert_refused(response: &Response, sku_id: &str, quantity: i64) {
    let detail = &response.expect(409)["detail"];
    assert_eq!(detail["code"], "sale_quantity_rule");
    let message = detail["message"].as_str().unwrap();
    assert!(message.ends_with("is sold in multiples of 2."), "{message}");
    let lines = detail["lines"].as_array().unwrap();
    assert_eq!(lines.len(), 1, "{detail}");
    let line = lines[0].as_object().unwrap();
    assert_eq!(line["sku_id"], sku_id);
    assert_eq!(line["qty"], quantity);
    assert_eq!(line["sell_multiple"], 2);
    assert_eq!(line["min_sell_qty"], 2);
    let mut fields: Vec<&str> = line.keys().map(String::as_str).collect();
    fields.sort_unstable();
    assert_eq!(
        fields,
        [
            "message",
            "min_sell_qty",
            "name",
            "our_ref",
            "qty",
            "sell_multiple",
            "sku_id"
        ]
    );
}

#[track_caller]
fn assert_previewed(response: &Response) {
    let line = &response.expect(200)["lines"][0];
    assert_eq!(line["blocked_by"], "quantity_rule");
    let rule = line["quantity_rule"].as_str().unwrap();
    assert!(rule.ends_with("is sold in multiples of 2."), "{rule}");
}

#[actix_web::test]
async fn test_every_sale_document_refuses_an_off_rule_quantity_without_override() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (sku_id, bedford_id) = stocked_at_bedfordview(&app, &owner, "QR-ALL", 4).await;
    let customer_id = customer("Rule customer").create_id(&owner).await;
    set_sell_rule(&app, &sku_id, 2, 2);
    let seller = seller(&app, &owner).await;
    let cart = json!({"customer_id": customer_id, "lines": [{"sku_id": sku_id, "qty": 3}]});
    let sale = |quantity: i64| {
        json!({
            "customer_id": customer_id,
            "lines": [{"sku_id": sku_id, "qty": quantity}],
            "location_id": bedford_id,
            "tender": "cash",
        })
    };
    let invoice_lines = json!([{"description": "Chair", "sku_id": sku_id, "qty": 3}]);
    let invoice = json!({
        "customer_id": customer_id,
        "issue_date": shop_date(Utc::now()).to_string(),
        "lines": invoice_lines,
    });
    let mut layby = layby_payload(&customer_id, &bedford_id, &sku_id, "500.00");
    layby["lines"] = json!([{"sku_id": sku_id, "qty": 3}]);

    assert_previewed(&seller.post(PRICE_PREVIEW, cart.clone()).await);
    assert_refused(&seller.post(SALES, sale(3)).await, &sku_id, 3);
    assert_previewed(
        &seller
            .post(&format!("{QUOTES}/preview"), cart.clone())
            .await,
    );
    assert_refused(&seller.post(QUOTES, cart.clone()).await, &sku_id, 3);
    assert_previewed(&seller.post("/api/v1/laybys/preview", cart).await);
    assert_refused(&seller.post("/api/v1/laybys", layby).await, &sku_id, 3);
    let preview = json!({"customer_id": customer_id, "lines": invoice_lines});
    assert_previewed(&seller.post("/api/v1/invoices/preview", preview).await);
    assert_refused(&seller.post("/api/v1/invoices", invoice).await, &sku_id, 3);

    // A valid batch goes through.
    let allowed = json!({"customer_id": customer_id, "lines": [{"sku_id": sku_id, "qty": 4}]});
    seller.post(QUOTES, allowed).await.expect(201);

    // sales.price_override (the owner preset) may sell one chair from a pair.
    let shown = owner.post(PRICE_PREVIEW, sale(1)).await.expect(200);
    let line = &shown["lines"][0];
    assert_eq!(line["blocked_by"], Value::Null);
    let rule = line["quantity_rule"].as_str().unwrap();
    assert!(rule.ends_with("is sold in multiples of 2."), "{rule}");
    owner.post(SALES, sale(1)).await.expect(201);
}

#[actix_web::test]
async fn test_documents_saved_before_the_rule_tightened_can_still_be_finished() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (sku_id, bedford_id) = stocked_at_bedfordview(&app, &owner, "QR-OLD", 4).await;
    let customer_id = customer("Saved customer").create_id(&owner).await;
    let seller = seller(&app, &owner).await;
    let three = json!({"sku_id": sku_id, "qty": 3});
    let quote = seller
        .post(
            QUOTES,
            json!({"customer_id": customer_id, "lines": [three]}),
        )
        .await
        .expect(201);
    let mut layby = layby_payload(&customer_id, &bedford_id, &sku_id, "500.00");
    layby["lines"] = json!([three]);
    let created = seller.post("/api/v1/laybys", layby).await.expect(201);

    set_sell_rule(&app, &sku_id, 2, 2);

    // The unchanged quote line saves again; a changed quantity is checked.
    let quote_path = format!("{QUOTES}/{}", quote["id"].as_str().unwrap());
    seller
        .put(
            &quote_path,
            json!({"customer_id": customer_id, "lines": [three], "notes": "Saved again"}),
        )
        .await
        .expect(200);
    let grown = seller
        .patch(
            &quote_path,
            json!({"lines": [{"sku_id": sku_id, "qty": 5}]}),
        )
        .await;
    assert_refused(&grown, &sku_id, 5);
    // Accepting copies the saved lines into a sales order without re-pricing them.
    let accepted = seller
        .post(&format!("{quote_path}/accept"), json!({}))
        .await
        .expect(200);
    assert_eq!(accepted["lines"][0]["qty"], 3);

    // The layby is paid up and completed with its saved quantity.
    let layby_path = format!("/api/v1/laybys/{}", created["id"].as_str().unwrap());
    seller
        .post(
            &format!("{layby_path}/payments"),
            json!({"amount": created["balance"], "tender": "card"}),
        )
        .await
        .expect(201);
    seller
        .post(&format!("{layby_path}/complete"), Value::Null)
        .await
        .expect(200);
}

/// A schedule stores no SKU on its lines, so a rule tightened later never stops a run.
#[actix_web::test]
async fn test_repeating_invoices_run_their_stored_free_text_lines() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let (sku_id, _) = stocked_at_bedfordview(&app, &owner, "QR-REPEAT", 2).await;
    let customer_id = customer("Monthly customer").create_id(&owner).await;
    let hire =
        json!({"description": "Chair hire", "sku_id": sku_id, "qty": 3, "unit_ex_vat": "50"});
    let schedule = owner
        .post(
            "/api/v1/repeating-invoices",
            json!({
                "customer_id": customer_id,
                "day_of_month": 1,
                "next_date": shop_date(Utc::now()).to_string(),
                "lines": [hire],
            }),
        )
        .await
        .expect(201);
    set_sell_rule(&app, &sku_id, 2, 2);
    let run = owner
        .post(
            &format!(
                "/api/v1/repeating-invoices/{}/run",
                schedule["id"].as_str().unwrap()
            ),
            Value::Null,
        )
        .await
        .expect(201);
    assert_eq!(run["invoice"]["lines"][0]["qty"], 3);
}

// The till honours quantities saved on a quote or a held sale (SPEC 5.3).

struct Till {
    app: TestApp,
    owner: Client,
    location: String,
    chair: String,
    other: String,
    customer: String,
}

impl Till {
    async fn new(our_ref: &str) -> Self {
        let app = TestApp::new().await;
        let owner = app.owner().await;
        let location = app.location_id(&owner, "Bedfordview").await;
        let chair = stocked(&owner, &format!("{our_ref}-A"), &location).await;
        let other = stocked(&owner, &format!("{our_ref}-B"), &location).await;
        let customer = customer(&format!("{our_ref} customer"))
            .create_id(&owner)
            .await;
        Self {
            app,
            owner,
            location,
            chair,
            other,
            customer,
        }
    }

    fn tighten(&self, sku_id: &str) {
        set_sell_rule(&self.app, sku_id, 2, 2);
    }

    /// A quote by the owner for the customer. Returns its ID.
    async fn quote(&self, line: Value) -> String {
        let body = json!({"customer_id": self.customer, "lines": [line]});
        let quote = self.owner.post(QUOTES, body).await.expect(201);
        quote["id"].as_str().unwrap().to_owned()
    }

    /// Sells these lines for cash to a customer, with a quote.
    async fn sell_quoted(
        &self,
        seller: &Client,
        quote_id: &str,
        customer_id: &str,
        lines: &[Value],
    ) -> Response {
        let body = json!({
            "customer_id": customer_id,
            "quote_id": quote_id,
            "location_id": self.location,
            "tender": "cash",
            "lines": lines,
        });
        seller.post(SALES, body).await
    }

    /// Fills the open basket and holds it. Returns the held sale and the basket.
    async fn hold(&self, seller: &Client, lines: &[Value]) -> (Value, Value) {
        let open = basket(seller, &self.location).await;
        let filled = fill_basket(seller, &open, lines, &[]).await;
        let held = seller
            .post(
                HELD,
                json!({
                    "id": Uuid::new_v4().to_string(),
                    "location_id": self.location,
                    "lines": lines,
                    "basket_id": filled["id"],
                }),
            )
            .await
            .expect(201);
        (held, filled)
    }

    /// Takes a held sale back into the basket, which it returns.
    async fn resume(&self, seller: &Client, held: &Value, basket: &Value) -> Value {
        let resumed = seller
            .post(
                &format!("{HELD}/{}/resume", held["id"].as_str().unwrap()),
                json!({
                    "operation_id": Uuid::new_v4().to_string(),
                    "location_id": self.location,
                    "version": held["version"],
                    "basket_id": basket["id"],
                }),
            )
            .await
            .expect(200);
        resumed["basket"].clone()
    }

    async fn sell_basket(&self, seller: &Client, lines: &[Value]) -> Response {
        let open = basket(seller, &self.location).await;
        let filled = fill_basket(seller, &open, lines, &[]).await;
        let body = json!({
            "location_id": self.location,
            "lines": lines,
            "tender": "cash",
            "basket_id": filled["id"],
        });
        seller.post(SALES, body).await
    }
}

#[actix_web::test]
async fn test_till_keeps_a_saved_quotes_quantity_after_the_rule_tightens() {
    let till = Till::new("QR-TQ").await;
    let (chair, other, customer) = (&till.chair, &till.other, &till.customer);
    // Saved by the owner with a discount, while any quantity was fine.
    let quote_id = till.quote(line(chair, 3, "10")).await;
    till.tighten(chair);
    till.tighten(other);
    let seller = seller(&till.app, &till.owner).await;

    let kept = seller
        .post(
            PRICE_PREVIEW,
            json!({"customer_id": customer, "quote_id": quote_id, "lines": [line(chair, 3, "0")]}),
        )
        .await
        .expect(200);
    assert_eq!(kept["lines"][0]["blocked_by"], Value::Null);
    assert_eq!(kept["lines"][0]["quantity_rule"], Value::Null);
    let loose = seller
        .post(
            PRICE_PREVIEW,
            json!({"customer_id": customer, "lines": [line(chair, 3, "0")]}),
        )
        .await;
    assert_previewed(&loose);

    let sell = async |lines: &[Value]| till.sell_quoted(&seller, &quote_id, customer, lines).await;
    // A changed quantity and an added off-rule line are still checked.
    assert_refused(&sell(&[line(chair, 5, "0")]).await, chair, 5);
    assert_refused(
        &sell(&[line(chair, 3, "0"), line(other, 1, "0")]).await,
        other,
        1,
    );
    // Only the quantity is kept: the quote's discount still needs till.discount here.
    sell(&[line(chair, 3, "10")]).await.expect(403);
    sell(&[line(chair, 3, "0")]).await.expect(201);
}

#[actix_web::test]
async fn test_till_keeps_a_held_sales_quantity_after_the_rule_tightens() {
    let till = Till::new("QR-TH").await;
    let (chair, other) = (&till.chair, &till.other);
    let seller = seller(&till.app, &till.owner).await;

    // Held while 3 was a valid quantity: the held line keeps it.
    let (held, filled) = till.hold(&seller, &[line(chair, 3, "0")]).await;
    // The kept quantity is server-side state: never on a held sale or basket response.
    assert_eq!(held["lines"][0].get("kept_qty"), None);
    till.tighten(chair);
    till.tighten(other);
    let resumed = till.resume(&seller, &held, &filled).await;
    // The kept quantity stays on the server: clients never see or send it.
    let mut fields: Vec<&str> = resumed["lines"][0]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    fields.sort_unstable();
    assert_eq!(fields, ["discount_percent", "qty", "sku_id"]);
    let preview = seller
        .post(
            PRICE_PREVIEW,
            json!({"lines": [line(chair, 3, "0")], "basket_id": resumed["id"]}),
        )
        .await
        .expect(200);
    assert_eq!(preview["lines"][0]["blocked_by"], Value::Null);

    // A changed quantity, and an added off-rule line, are checked.
    let changed = till.sell_basket(&seller, &[line(chair, 5, "0")]).await;
    assert_refused(&changed, chair, 5);
    let added = till
        .sell_basket(&seller, &[line(chair, 3, "0"), line(other, 1, "0")])
        .await;
    assert_refused(&added, other, 1);
    // Back at the held quantity, it is kept again, and the sale completes.
    till.sell_basket(&seller, &[line(chair, 3, "0")])
        .await
        .expect(201);

    // A line held when it already broke the rule earns no exemption by being held.
    let (held, filled) = till.hold(&seller, &[line(other, 1, "0")]).await;
    till.resume(&seller, &held, &filled).await;
    let refused = till.sell_basket(&seller, &[line(other, 1, "0")]).await;
    assert_refused(&refused, other, 1);
}

/// Security re-check R1: naming a quote must not lift the rule for another sale.
#[actix_web::test]
async fn test_a_quote_keeps_its_quantities_only_for_its_own_customer_and_once() {
    let till = Till::new("QR-QS").await;
    let (chair, customer_id) = (&till.chair, &till.customer);
    let stranger = customer("QR-QS other").create_id(&till.owner).await;
    let quote_id = till.quote(line(chair, 3, "0")).await;
    till.tighten(chair);
    let seller = seller(&till.app, &till.owner).await;
    let quoted = || line(chair, 3, "0");

    // The reviewer's probe: another customer, the quoted line twice.
    let probe = till
        .sell_quoted(&seller, &quote_id, &stranger, &[quoted(), quoted()])
        .await
        .expect(409);
    assert_eq!(probe["detail"]["code"], "sale_quantity_rule");
    assert_eq!(probe["detail"]["lines"].as_array().unwrap().len(), 2);
    // Another customer, the quoted line once: still checked (the customer may be changed at
    // the till with a quote loaded, but the quote's quantities then do not apply).
    let other_customer = till
        .sell_quoted(&seller, &quote_id, &stranger, &[quoted()])
        .await;
    assert_refused(&other_customer, chair, 3);
    // Its own customer, the quoted line twice: the quote's quantity is handed out once.
    let twice = till
        .sell_quoted(&seller, &quote_id, customer_id, &[quoted(), quoted()])
        .await;
    assert_refused(&twice, chair, 3);
    let quote = seller.get(&format!("{QUOTES}/{quote_id}")).await.json();
    assert_eq!(quote["status"], "draft");
    // Its own customer, as quoted: sold, and the quote is converted.
    till.sell_quoted(&seller, &quote_id, customer_id, &[quoted()])
        .await
        .expect(201);

    // A converted quote keeps nothing, even on the preview.
    let converted = seller
        .post(
            PRICE_PREVIEW,
            json!({"customer_id": customer_id, "quote_id": quote_id, "lines": [quoted()]}),
        )
        .await;
    assert_previewed(&converted);
}

/// A draft quote of another business, for a customer of its own.
fn foreign_quote(app: &TestApp) -> String {
    let team = app.add_team("qr-other").to_string();
    let (customer, quote) = (Uuid::new_v4().to_string(), Uuid::new_v4().to_string());
    app.sql(
        "INSERT INTO customers (id, team_id, name, created_at, updated_at)
         VALUES ($1::uuid, $2::uuid, 'Other company customer', now(), now())",
        &[&customer, &team],
    );
    app.sql(
        "INSERT INTO quotes (id, team_id, quote_number, customer_id, status, subtotal_ex_vat,
             vat_amount, total_inc_vat, vat_rate, created_by_user_id, created_at, updated_at)
         VALUES ($1::uuid, $2::uuid, 'QT-OTHER-1', $3::uuid, 'draft', 0, 0, 0, 0.15, $4::uuid, now(), now())",
        &[&quote, &team, &customer, &app.person(OWNER_EMAIL).to_string()],
    );
    quote
}

#[actix_web::test]
async fn test_a_cancelled_or_foreign_quote_keeps_nothing() {
    let till = Till::new("QR-QC").await;
    let (chair, customer) = (&till.chair, &till.customer);
    let quote_id = till.quote(line(chair, 3, "0")).await;
    till.owner
        .post(&format!("{QUOTES}/{quote_id}/cancel"), Value::Null)
        .await
        .expect(200);
    till.tighten(chair);
    let seller = seller(&till.app, &till.owner).await;
    let preview = async |quote_id: &str| {
        let body =
            json!({"customer_id": customer, "quote_id": quote_id, "lines": [line(chair, 3, "0")]});
        seller.post(PRICE_PREVIEW, body).await
    };
    assert_previewed(&preview(&quote_id).await);

    // Another company's quote id is not found.
    let foreign = foreign_quote(&till.app);
    till.sell_quoted(&seller, &foreign, customer, &[line(chair, 2, "0")])
        .await
        .expect(404);
    assert_previewed(&preview(&foreign).await);
}
