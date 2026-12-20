//! VAT201 periods and the VAT rate.

use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{Client, TestApp};

/// Python's `_create_period`: an open two-month return, with its live draft.
pub async fn create_vat_period(client: &Client, from: &str, to: &str) -> Value {
    let body = json!({"period_from": from, "period_to": to});
    client
        .post("/api/v1/vat201/periods", body)
        .await
        .expect(201)
}

/// A return of another business; locked when it has a snapshot. Returns its ID.
pub fn foreign_vat_period(
    app: &TestApp,
    team_id: Uuid,
    from: &str,
    to: &str,
    snapshot: Option<Value>,
) -> String {
    let id = Uuid::new_v4().to_string();
    let status = if snapshot.is_some() {
        "locked"
    } else {
        "draft"
    };
    app.sql(
        "INSERT INTO vat201_periods (id, team_id, period_from, period_to, status, snapshot_json, created_at, updated_at)
         VALUES ($1::uuid, $2::uuid, $3::date, $4::date, $5, nullif($6, '')::jsonb, now(), now())",
        &[
            &id,
            &team_id.to_string(),
            from,
            to,
            status,
            &snapshot.map(|json| json.to_string()).unwrap_or_default(),
        ],
    );
    id
}

/// Changes the home business's VAT rate in the database, as the Python tests do through
/// `TeamSettingsCRUD.get_or_create_for_team`. A signed-in owner can use PATCH /settings.
pub fn set_vat_rate(app: &TestApp, rate: &str) {
    app.sql(
        "INSERT INTO team_settings (id, team_id, vat_rate, home_currency, created_at, updated_at)
         VALUES (gen_random_uuid(), $1::uuid, $2::numeric, 'ZAR', now(), now())
         ON CONFLICT (team_id) DO UPDATE SET vat_rate = excluded.vat_rate, updated_at = now()",
        &[&app.team_id().to_string(), rate],
    );
}
