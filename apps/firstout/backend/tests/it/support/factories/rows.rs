//! Rows written straight into a table, where Python's tests add a model to the session.

use serde_json::{Map, Value, json};
use uuid::Uuid;

use crate::support::{Client, OWNER_EMAIL, TestApp, clerk};

/// Adds one row and returns its ID. Give the columns that have no default: `id`,
/// `created_at` and `updated_at` are filled in, and the business is the home one unless
/// the row names a `team_id`. `table` and the column names come from the test's own code.
pub fn insert(app: &TestApp, table: &str, row: Value) -> String {
    insert_all(app, table, vec![row]).remove(0)
}

/// Several rows with the same columns in one statement. They share one `created_at`, so
/// use `insert` for each when a list is ordered by it.
pub fn insert_all(app: &TestApp, table: &str, mut rows: Vec<Value>) -> Vec<String> {
    let mut ids = Vec::new();
    for row in &mut rows {
        let row = row.as_object_mut().unwrap();
        let id = row.entry("id").or_insert_with(|| json!(Uuid::new_v4()));
        ids.push(id.as_str().unwrap().to_owned());
        for column in ["created_at", "updated_at"] {
            // PostgreSQL reads the word as the time of the statement.
            row.entry(column).or_insert_with(|| json!("now"));
        }
    }
    let names = |row: &Value| -> Vec<String> { row.as_object().unwrap().keys().cloned().collect() };
    let columns = names(&rows[0]);
    assert!(
        rows.iter().all(|row| names(row) == columns),
        "{table}: rows differ in columns"
    );
    let columns = columns.join("\", \"");
    app.sql(
        &format!(
            "INSERT INTO {table} (\"{columns}\")
             SELECT \"{columns}\" FROM jsonb_populate_recordset(NULL::{table}, $1::jsonb)"
        ),
        &[&Value::Array(rows).to_string()],
    );
    ids
}

/// One column of the only row with this ID, as text: `0.2500` keeps its scale.
pub fn column(app: &TestApp, table: &str, name: &str, id: &str) -> Value {
    app.value(
        &format!("SELECT to_jsonb(\"{name}\"::text) AS value FROM {table} WHERE id = $1::uuid"),
        &[id],
    )
}

/// Posts a record that must be accepted and returns its ID.
pub async fn create(client: &Client, path: &str, body: Value) -> String {
    let path = format!("/api/v1/{path}");
    let record = client.post(&path, body).await.expect(201);
    record["id"].as_str().unwrap().to_owned()
}

/// Some keys of an object, for comparing a light row with the full one.
pub fn pick(row: &Value, keys: &[&str]) -> Value {
    let object = row.as_object().unwrap();
    let kept: Map<String, Value> = keys
        .iter()
        .map(|key| ((*key).to_owned(), object[*key].clone()))
        .collect();
    Value::Object(kept)
}

/// A business with an owner who is signed in to it. Returns its ID and the owner.
pub fn business_with_owner(app: &TestApp, slug: &str) -> (String, Client) {
    let team_id = app.add_team(slug).to_string();
    let email = format!("{slug}-owner@example.com");
    let user_id = insert(
        app,
        "users",
        json!({"team_id": team_id, "email": email, "password_hash": "synthetic", "role": "owner",
               "clerk_user_id": format!("user-{slug}"), "is_disabled": false, "token_version": 0}),
    );
    insert(
        app,
        "memberships",
        json!({"user_id": user_id, "team_id": team_id, "role": "owner", "is_disabled": false,
               "permission_source": "legacy", "is_legacy_home": true}),
    );
    let token = clerk::Token::new(&format!("user-{slug}"))
        .organisation(&format!("org_{slug}"), slug)
        .sign();
    (team_id, app.anonymous().with_bearer(&token))
}

pub fn owner_id(app: &TestApp) -> String {
    app.person(OWNER_EMAIL).to_string()
}
