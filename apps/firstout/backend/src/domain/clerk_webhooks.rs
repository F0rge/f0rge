//! Events Clerk sends, signed the way Svix signs them.

use std::time::Duration;

use base64::{
    Engine,
    alphabet::STANDARD,
    engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig},
};
use hmac::{Hmac, Mac};
use serde_json::Value;
use sha2::Sha256;

use super::{
    error::{Error, Result},
    text::strip,
};

/// How far the sender's clock may be off. An older event is a replay.
const TOLERANCE: Duration = Duration::from_secs(5 * 60);

/// Base64 with or without its `=`.
const BASE64: GeneralPurpose = GeneralPurpose::new(
    &STANDARD,
    GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
);

/// The three headers of a delivery.
#[derive(Debug, Clone, Default)]
pub struct Delivery {
    pub id: String,
    pub timestamp: String,
    /// One or more `v1,<base64>`, with blanks between them.
    pub signature: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ClerkEvent {
    pub kind: String,
    pub data: Value,
}

/// The event, when it was signed with `secret` not long before `now` (Unix seconds).
pub fn verified_event(
    secret: &str,
    delivery: &Delivery,
    payload: &[u8],
    now: i64,
) -> Result<ClerkEvent> {
    if secret.is_empty() {
        return Err(Error::unavailable("Webhook verification unavailable"));
    }
    let refused = || Error::validation("Invalid webhook signature");
    if !is_signed(secret, delivery, payload, now) {
        return Err(refused());
    }
    let event: Value = serde_json::from_slice(payload).map_err(|_| refused())?;
    let kind = event["type"].as_str().ok_or_else(refused)?.to_owned();
    Ok(ClerkEvent {
        kind,
        data: event["data"].clone(),
    })
}

fn is_signed(secret: &str, delivery: &Delivery, payload: &[u8], now: i64) -> bool {
    let Delivery {
        id,
        timestamp,
        signature,
    } = delivery;
    if id.is_empty() || signature.is_empty() {
        return false;
    }
    let Some(sent) = strip(timestamp)
        .parse::<f64>()
        .ok()
        .filter(|sent| (sent - now as f64).abs() <= TOLERANCE.as_secs_f64())
    else {
        return false;
    };
    let secret = secret.strip_prefix("whsec_").unwrap_or(secret);
    let Ok(key) = BASE64.decode(secret) else {
        return false;
    };
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(&key) else {
        return false;
    };
    mac.update(format!("{id}.{}.", sent.floor() as i64).as_bytes());
    mac.update(payload);
    for part in signature.split(' ') {
        let mut fields = part.split(',');
        let (Some(version), Some(digest), None) = (fields.next(), fields.next(), fields.next())
        else {
            return false;
        };
        if version != "v1" {
            continue;
        }
        let Ok(digest) = BASE64.decode(digest) else {
            // An unreadable digest cannot match. A delivery can also carry a valid
            // signature from another key during rotation.
            continue;
        };
        // Compares in constant time.
        if mac.clone().verify_slice(&digest).is_ok() {
            return true;
        }
    }
    false
}

impl ClerkEvent {
    /// The person and the organisation, when someone's membership changed.
    pub fn membership(&self) -> Option<(&str, &str)> {
        if !self.kind.starts_with("organizationMembership.") {
            return None;
        }
        let subject = self.data["public_user_data"]["user_id"].as_str()?;
        Some((subject, self.data["organization"]["id"].as_str()?))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const SECRET: &str = "whsec_c3ludGhldGljLXdlYmhvb2sta2V5";
    const SENT: i64 = 1_700_000_000;

    fn signed(payload: &str) -> Delivery {
        let mut mac = Hmac::<Sha256>::new_from_slice(b"synthetic-webhook-key").unwrap();
        mac.update(format!("msg_1.{SENT}.{payload}").as_bytes());
        Delivery {
            id: "msg_1".into(),
            timestamp: SENT.to_string(),
            signature: format!("v1,{}", BASE64.encode(mac.finalize().into_bytes())),
        }
    }

    #[test]
    fn only_a_fresh_event_with_its_signature_is_read() {
        let payload = json!({"type": "user.created", "data": {"id": 1}}).to_string();
        let delivery = signed(&payload);
        let read = |delivery: &Delivery, payload: &str, now| {
            verified_event(SECRET, delivery, payload.as_bytes(), now)
        };
        assert_eq!(
            read(&delivery, &payload, SENT).unwrap().kind,
            "user.created"
        );
        assert!(read(&delivery, &payload, SENT + 300).is_ok());
        assert!(read(&delivery, &payload, SENT + 301).is_err());
        assert!(read(&delivery, &payload, SENT - 301).is_err());
        assert!(read(&delivery, &format!("{payload} "), SENT).is_err());
        let rotated = Delivery {
            signature: format!("v1,AAAA v2,x {}", delivery.signature),
            ..delivery.clone()
        };
        assert!(read(&rotated, &payload, SENT).is_ok());
        for unsigned in ["", "v1,", &delivery.signature.replace("v1", "v2")] {
            let delivery = Delivery {
                signature: unsigned.into(),
                ..delivery.clone()
            };
            assert!(read(&delivery, &payload, SENT).is_err(), "{unsigned:?}");
        }
        assert!(read(&signed("[]"), "[]", SENT).is_err());
        assert!(verified_event("", &delivery, payload.as_bytes(), SENT).is_err());
    }
}
