//! Till return credits are allocated from the monetary snapshot on the invoice.

use serde_json::json;

use crate::support::{
    TestApp,
    factories::{
        fulfilment::return_payload,
        ledger::{id_of, post_empty},
        skus::opening_sku,
        values::{dec, decimal, text},
    },
};

#[actix_web::test]
async fn test_till_return_preserves_posted_line_rounding() {
    for (return_qty, net, vat, gross) in [
        (3, "271.49", "40.72", "312.21"),
        (2, "180.99", "27.15", "208.14"),
    ] {
        println!("{return_qty} returned");
        let app = TestApp::new().await;
        let owner = app.owner().await;
        let showroom = app.location_id(&owner, "Bedfordview").await;
        let price = Some("100.55");
        let sku = opening_sku(&owner, "TILL-ROUNDING-RETURN", &showroom, 3, "25.00", price).await;
        let checkout = json!({
            "location_id": showroom,
            "lines": [{"sku_id": sku["id"], "qty": 3, "discount_percent": "10"}],
            "tender": "cash",
        });
        let sale = owner.post("/api/v1/till/sales", checkout).await.expect(201);
        let line = &sale["lines"][0];
        // The list unit and the discount, not a discounted unit (ADR 0001).
        for (field, amount) in [
            ("unit_ex_vat", "100.55"),
            ("discount_percent", "10"),
            ("ex_vat", "271.49"),
            ("vat_amount", "40.72"),
            ("inc_vat", "312.21"),
        ] {
            assert_eq!(decimal(&line[field]), dec(amount), "{field}");
        }

        let invoice_id = text(&sale["invoice_id"]);
        let mut payload = return_payload(invoice_id, &showroom, id_of(line), "write_off");
        let two = json!({"invoice_line_id": line["id"], "qty": 2});
        let four = json!({"invoice_line_id": line["id"], "qty": 4});
        for (lines, reason) in [
            (json!([two, two]), "Duplicate invoice line"),
            (
                json!([four]),
                "Return quantity exceeds invoice line quantity",
            ),
        ] {
            payload["lines"] = lines;
            let invalid = owner.post("/api/v1/returns", payload.clone()).await;
            invalid.expect(400);
            assert!(invalid.detail().contains(reason), "{}", invalid.detail());
        }

        payload["lines"] = json!([{"invoice_line_id": line["id"], "qty": return_qty}]);
        let drafted = owner
            .post("/api/v1/returns", payload.clone())
            .await
            .expect(201);
        let complete = format!("/api/v1/returns/{}/complete", id_of(&drafted));
        let completed = post_empty(&owner, &complete).await.expect(200);
        let note = text(&completed["credit_note_id"]);
        let credit = owner
            .get(&format!("/api/v1/credit-notes/{note}"))
            .await
            .expect(200);
        assert_eq!(decimal(&credit["subtotal_ex_vat"]), dec(net));
        assert_eq!(decimal(&credit["vat_amount"]), dec(vat));
        assert_eq!(decimal(&credit["total_inc_vat"]), dec(gross));

        owner.post("/api/v1/returns", payload).await.expect(409);
    }
}
