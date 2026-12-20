//! Email addresses.

use std::collections::BTreeSet;

/// The common refusals of Python's `email-validator`, without a deliverability check.
///
/// ponytail: no internationalised domains and no quoted local parts. Clerk owns sign-up
/// addresses; these fields hold contact details. Port more of the library if that changes.
pub fn normalize_email(input: &str) -> Result<String, String> {
    const SPECIAL_USE: [&str; 7] = [
        "arpa",
        "invalid",
        "local",
        "localhost",
        "onion",
        "test",
        "internal",
    ];
    let address = match (input.find('<'), input.strip_suffix('>')) {
        (Some(start), Some(open)) => &open[start + 1..],
        _ => input,
    };
    let Some((local, domain)) = address.split_once('@') else {
        return Err("An email address must have an @-sign.".into());
    };
    if local.is_empty() {
        return Err("There must be something before the @-sign.".into());
    }
    let named = |ch: char| {
        if ch == ' ' {
            "SPACE".to_owned()
        } else {
            format!("'{ch}'")
        }
    };
    let bad_local: BTreeSet<char> = local
        .chars()
        .filter(|ch| !ch.is_alphanumeric() && !"!#$%&'*+-/=?^_`{|}~.".contains(*ch))
        .collect();
    if !bad_local.is_empty() {
        let names: Vec<String> = bad_local.into_iter().map(named).collect();
        return Err(format!(
            "The email address contains invalid characters before the @-sign: {}.",
            names.join(", ")
        ));
    }
    if local.starts_with('.') {
        return Err("An email address cannot start with a period.".into());
    }
    if local.ends_with('.') {
        return Err("An email address cannot have a period immediately before the @-sign.".into());
    }
    if domain.is_empty() {
        return Err("There must be something after the @-sign.".into());
    }
    if local.contains("..") || domain.contains("..") {
        return Err("An email address cannot have two periods in a row.".into());
    }
    let bad_domain: BTreeSet<char> = domain
        .chars()
        .filter(|ch| !ch.is_alphanumeric() && *ch != '-' && *ch != '.')
        .collect();
    if !bad_domain.is_empty() {
        let names: Vec<String> = bad_domain.into_iter().map(named).collect();
        return Err(format!(
            "The part after the @-sign contains invalid characters: {}.",
            names.join(", ")
        ));
    }
    let domain = domain.to_lowercase();
    if domain.starts_with('.') {
        return Err("An email address cannot have a period immediately after the @-sign.".into());
    }
    if domain.ends_with('.') {
        return Err("An email address cannot end with a period.".into());
    }
    let Some((_, top)) = domain.rsplit_once('.') else {
        return Err("The part after the @-sign is not valid. It should have a period.".into());
    };
    if SPECIAL_USE.contains(&top) {
        return Err(
            "The part after the @-sign is a special-use or reserved name that cannot be used with email.".into(),
        );
    }
    if local.len() > 64 {
        return Err("The email address is too long before the @-sign.".into());
    }
    Ok(format!("{local}@{domain}"))
}
