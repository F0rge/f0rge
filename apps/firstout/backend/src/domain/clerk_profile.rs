//! Reading a Clerk user record.

use serde_json::Value;

use super::{
    email::normalize_email,
    error::{Error, Result},
};

/// The person's primary address, when Clerk has verified it and the account is usable.
pub fn verified_primary_email(user: &Value) -> Result<String> {
    let flagged = |name: &str| user[name].as_bool().unwrap_or(false);
    if flagged("banned") || flagged("locked") || flagged("deleted") {
        return Err(Error::validation("This Clerk account is unavailable"));
    }
    let addresses = user["email_addresses"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let verified = addresses.iter().find(|address| {
        address["id"] == user["primary_email_address_id"]
            && address["verification"]["status"] == "verified"
    });
    let Some(address) = verified else {
        return Err(Error::validation(
            "Verify your primary email before creating or joining a business",
        ));
    };
    address["email_address"]
        .as_str()
        .and_then(|text| normalize_email(text).ok())
        .map(|email| email.to_lowercase())
        .ok_or_else(|| Error::validation("A valid verified email is required"))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn verified_email_must_be_primary_and_available() {
        let mut profile = json!({
            "primary_email_address_id": "email_primary",
            "email_addresses": [
                {"id": "email_secondary", "email_address": "verified@example.com", "verification": {"status": "verified"}},
                {"id": "email_primary", "email_address": "primary@example.com", "verification": {"status": "unverified"}},
            ],
        });
        assert!(verified_primary_email(&profile).is_err());
        profile["email_addresses"][1]["verification"]["status"] = json!("verified");
        assert_eq!(
            verified_primary_email(&profile).unwrap(),
            "primary@example.com"
        );
        profile["banned"] = json!(true);
        assert!(verified_primary_email(&profile).is_err());
    }
}
