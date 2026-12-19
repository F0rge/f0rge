use serde_json::json;

use crate::support::Client;

/// A hand-made price list with these ex-VAT prices by SKU. Returns its ID.
pub async fn price_list(client: &Client, name: &str, prices: &[(&str, &str)]) -> String {
    let list = client
        .post("/api/v1/price-lists", json!({"name": name}))
        .await
        .expect(201);
    let id = list["id"].as_str().unwrap().to_owned();
    for (sku_id, unit_ex_vat) in prices {
        client
            .put(
                &format!("/api/v1/price-lists/{id}/items"),
                json!({"sku_id": sku_id, "unit_ex_vat": unit_ex_vat}),
            )
            .await
            .expect(200);
    }
    id
}
