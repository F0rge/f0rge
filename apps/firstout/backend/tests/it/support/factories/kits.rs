use serde_json::Value;

use super::skus::{put_bom, set_retail_price, sku};
use crate::support::Client;

/// A dining set and the SKUs it is made of.
pub struct Kit {
    pub parent: Value,
    pub table: Value,
    pub chairs: Value,
}

/// A set of one table and four chairs at 5 000.00, with no stock. Python's `_kit`.
pub async fn dining_set(client: &Client, prefix: &str) -> Kit {
    let table = sku(&format!("{prefix}-TABLE")).create(client).await;
    let chairs = sku(&format!("{prefix}-CHAIR")).create(client).await;
    let parent = sku(&format!("{prefix}-SET")).create(client).await;
    let parent = set_retail_price(client, parent["id"].as_str().unwrap(), "5000.00").await;
    let id = |item: &Value| item["id"].as_str().unwrap().to_owned();
    let components = [(id(&table), 1), (id(&chairs), 4)];
    let components = components.each_ref().map(|(id, qty)| (id.as_str(), *qty));
    put_bom(client, &id(&parent), &components).await;
    Kit {
        parent,
        table,
        chairs,
    }
}
