use serde_json::{Value, json};

use crate::support::Client;

pub struct NewLocation {
    name: String,
    kind: &'static str,
}

/// A warehouse with this name. Names are unique among active locations.
pub fn location(name: &str) -> NewLocation {
    NewLocation {
        name: name.to_owned(),
        kind: "warehouse",
    }
}

impl NewLocation {
    pub fn showroom(mut self) -> Self {
        self.kind = "showroom";
        self
    }

    /// The created location as the API returns it.
    pub async fn create(self, client: &Client) -> Value {
        let body = json!({"name": self.name, "type": self.kind});
        client.post("/api/v1/locations", body).await.expect(201)
    }
}
