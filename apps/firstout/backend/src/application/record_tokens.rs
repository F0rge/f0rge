//! Signed snapshots of a selection or a check, good for 15 minutes and only for the same
//! purpose, colleague, business and kind of record.

use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation};
use serde_json::{Map, Value};
use uuid::Uuid;

use crate::{
    domain::error::{Error, Result},
    infrastructure::db::Tx,
};

const LIFETIME_SECONDS: i64 = 900;

fn signing_key<'a>(tx: &'a Tx<'_>) -> Result<&'a [u8]> {
    let key = tx.config().signing_key().ok_or_else(|| {
        Error::unavailable(
            "Bulk actions are unavailable. Configure RECORD_WORKSPACE_SIGNING_KEY \
             with at least 32 characters on the API, then review the selection again.",
        )
    })?;
    Ok(key.as_bytes())
}

/// What a token is bound to.
fn binding(tx: &Tx<'_>, kind: &str, resource: &str, actor: Uuid) -> Result<[(String, Value); 4]> {
    Ok([
        ("kind".into(), kind.into()),
        ("resource".into(), resource.into()),
        ("actor".into(), actor.to_string().into()),
        ("tenant".into(), tx.team_id()?.to_string().into()),
    ])
}

pub fn issue(
    tx: &Tx<'_>,
    kind: &str,
    resource: &str,
    actor: Uuid,
    mut payload: Map<String, Value>,
) -> Result<String> {
    payload.extend(binding(tx, kind, resource, actor)?);
    let expires = tx.ports().clock.now().timestamp() + LIFETIME_SECONDS;
    payload.insert("exp".into(), expires.into());
    let key = EncodingKey::from_secret(signing_key(tx)?);
    jsonwebtoken::encode(&Header::new(Algorithm::HS256), &payload, &key).map_err(Error::internal)
}

/// The payload and the claims `issue` added. 409 when the token is expired or damaged, 403
/// when it was made for something or someone else.
pub fn read(
    tx: &Tx<'_>,
    token: &str,
    kind: &str,
    resource: &str,
    actor: Uuid,
) -> Result<Map<String, Value>> {
    let key = DecodingKey::from_secret(signing_key(tx)?);
    let mut validation = Validation::new(Algorithm::HS256);
    // Checked below, against the clock of the app and with the same answer as a bad signature.
    validation.validate_exp = false;
    validation.required_spec_claims.clear();
    let expected = binding(tx, kind, resource, actor)?;
    let now = tx.ports().clock.now().timestamp();
    let claims = jsonwebtoken::decode::<Map<String, Value>>(token, &key, &validation)
        .ok()
        .map(|token| token.claims)
        .filter(|claims| {
            claims
                .get("exp")
                .and_then(Value::as_i64)
                .is_some_and(|exp| exp > now)
        })
        .filter(|claims| {
            let present = |name: &String| claims.get(name).is_some_and(|value| !value.is_null());
            expected.iter().all(|(name, _)| present(name))
        })
        .ok_or_else(|| {
            Error::conflict("Selection expired or is invalid. Refresh the table and review again.")
        })?;
    if expected
        .iter()
        .any(|(name, value)| claims.get(name) != Some(value))
    {
        return Err(Error::forbidden(
            "This selection belongs to a different user or organisation",
        ));
    }
    Ok(claims)
}
