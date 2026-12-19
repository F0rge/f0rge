//! S3 catalogue proformas API tests.

use crate::support::{
    TestApp,
    factories::{purchase_orders::file_proforma, purchasing::create_supplier, values::text},
    row,
};

#[actix_web::test]
async fn test_list_and_get_proforma() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let supplier_id = create_supplier(&owner, "List Supplier").await;
    let form = [
        ("supplier_id", supplier_id.as_str()),
        ("invoice_number", "INV-LIST"),
        ("invoice_date", "2026-03-01"),
    ];
    let created = file_proforma(&owner, &form).await.expect(201);
    let proforma_id = text(&created["id"]);

    let listed = owner.get("/api/v1/proformas").await.expect(200);
    row(&listed, "id", proforma_id);

    let path = format!("/api/v1/proformas/{proforma_id}");
    let stored = owner.get(&path).await.expect(200);
    assert_eq!(stored["invoice_number"], "INV-LIST");
}
