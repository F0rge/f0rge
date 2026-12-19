//! Reading a Clerk user record.

use serde_json::Value;

use super::{
    email::normalize_email,
    error::{Error, Result},
    text::strip,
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

/// First and last name, else the username, else nothing.
pub fn display_name(user: &Value) -> String {
    let part = |name: &str| strip(user[name].as_str().unwrap_or_default()).to_owned();
    let name = format!("{} {}", part("first_name"), part("last_name"));
    match strip(&name) {
        "" => user["username"].as_str().unwrap_or_default().to_owned(),
        name => name.to_owned(),
    }
}
