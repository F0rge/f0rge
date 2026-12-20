use crate::support::Client;
use serde_json::Value;
use serde_json::json;

/// A customer with only a name. Returns the ID.
pub async fn create_customer(client: &Client, name: &str) -> String {
    let customer = client
        .post("/api/v1/customers", json!({"name": name}))
        .await
        .expect(201);
    customer["id"].as_str().unwrap().to_owned()
}

pub struct NewCustomer(Value);

pub fn customer(name: &str) -> NewCustomer {
    NewCustomer(json!({"name": name}))
}

impl NewCustomer {
    /// Any field of `CustomerCreate`.
    pub fn with(mut self, field: &str, value: impl Into<Value>) -> Self {
        self.0[field] = value.into();
        self
    }

    /// The created customer as the API returns it.
    pub async fn create(self, client: &Client) -> Value {
        client.post("/api/v1/customers", self.0).await.expect(201)
    }

    pub async fn create_id(self, client: &Client) -> String {
        self.create(client).await["id"].as_str().unwrap().to_owned()
    }
}

/// Python's `_named_customer`.
pub async fn retail_customer(client: &Client, name: &str) -> String {
    customer(name)
        .with("customer_type", "retail")
        .create_id(client)
        .await
}
