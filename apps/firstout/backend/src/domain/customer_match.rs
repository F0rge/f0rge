//! Matching customers on name, email and South African phone number.
//!
//! Search is partial. Duplicate checks are exact after the same folding: names and emails
//! whatever their capitals and spacing, and +27, 27 and a leading 0 as the same number.

use uuid::Uuid;

use super::{
    customers::Customer,
    text::{strip, words},
};
use crate::text_enum;

pub const NAME_UNIQUE_INDEX: &str = "ix_customers_name_lower";

text_enum! {
    pub enum MatchedField: Literal { Name = "name", Email = "email", Phone = "phone" }
}

/// Python's `casefold`, for the one letter where it differs from lower case in practice.
fn fold(text: &str) -> String {
    text.to_lowercase().replace('ß', "ss")
}

pub fn fold_name(value: &str) -> String {
    let words: Vec<&str> = words(value).collect();
    fold(&words.join(" "))
}

pub fn fold_email(value: &str) -> String {
    fold(strip(value))
}

fn digits(raw: &str) -> String {
    raw.chars().filter(char::is_ascii_digit).collect()
}

/// The digits without 0027 or a full 27 prefix, then without one leading 0. The column
/// `customers.phone_national` computes the same in SQL.
pub fn national_phone_digits(raw: &str) -> String {
    let digits = digits(raw);
    let national = match digits.strip_prefix("0027") {
        Some(rest) => rest,
        None if digits.len() >= 11 => digits.strip_prefix("27").unwrap_or(&digits),
        None => &digits,
    };
    national.strip_prefix('0').unwrap_or(national).to_owned()
}

/// Partial phone keys to search for. A short country-code prefix also tries what follows it.
pub fn phone_search_needles(raw: &str) -> Vec<String> {
    let digits = digits(raw);
    if digits.len() < 3 {
        return Vec::new();
    }
    let mut needles = Vec::new();
    let mut add = |value: String| {
        if value.len() >= 2 && !needles.contains(&value) {
            needles.push(value);
        }
    };
    add(national_phone_digits(raw));
    if let Some(rest) = digits.strip_prefix("0027") {
        add(national_phone_digits(rest));
    } else if let Some(rest) = digits.strip_prefix("27") {
        add(rest.strip_prefix('0').unwrap_or(rest).to_owned());
    } else if let Some(rest) = digits.strip_prefix('0') {
        add(rest.to_owned());
    }
    needles
}

/// What a new customer might be a duplicate of. Empty keys look for nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DuplicateKeys {
    pub name: String,
    pub email: String,
    pub phone: String,
}

impl DuplicateKeys {
    pub fn new(name: Option<&str>, email: Option<&str>, phone: Option<&str>) -> Self {
        Self {
            name: fold_name(name.unwrap_or_default()),
            email: fold_email(email.unwrap_or_default()),
            phone: national_phone_digits(phone.unwrap_or_default()),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.name.is_empty() && self.email.is_empty() && self.phone.is_empty()
    }

    pub fn matched_fields(&self, customer: &Customer) -> Vec<MatchedField> {
        let email = customer.email.as_deref().unwrap_or_default();
        let phone = customer.phone_national.as_deref().unwrap_or_default();
        let same = |key: &str, value: &str| !key.is_empty() && key == value;
        [
            (
                MatchedField::Name,
                same(&self.name, &fold_name(&customer.name)),
            ),
            (MatchedField::Email, same(&self.email, &fold_email(email))),
            (MatchedField::Phone, same(&self.phone, phone)),
        ]
        .into_iter()
        .filter_map(|(field, matched)| matched.then_some(field))
        .collect()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DuplicateMatch {
    pub id: Uuid,
    pub name: String,
    pub is_archived: bool,
    pub email: Option<String>,
    pub phone: Option<String>,
    pub matched_fields: Vec<MatchedField>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_phone_needles_treat_sa_formats_as_equivalent() {
        let full = "821234567";
        for raw in [
            "082 123 4567",
            "+27 (82) 123-4567",
            "27821234567",
            "0027821234567",
        ] {
            assert_eq!(national_phone_digits(raw), full, "{raw}");
        }
        assert!(phone_search_needles("+2782").contains(&"82".to_owned()));
        assert!(phone_search_needles("27").is_empty());
        assert!(phone_search_needles("82").is_empty());
    }
}
