//! Saved, account-specific bank coding rules.

use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use super::{
    error::{Error, Result},
    text::strip,
    time::Timestamp,
};

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct BankRuleResponse {
    pub id: Uuid,
    pub bank_account_id: Uuid,
    pub pattern: String,
    pub target_account_id: Uuid,
    pub is_active: bool,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[derive(Debug, Default)]
pub struct BankRuleChange {
    pub pattern: Option<String>,
    pub target_account_id: Option<Uuid>,
    pub is_active: Option<bool>,
}

pub fn normalize_pattern(pattern: &str) -> Result<&str> {
    let normalized = strip(pattern);
    if normalized.is_empty() {
        return Err(Error::validation("Pattern is required"));
    }
    Ok(normalized)
}

pub fn first_match<'a>(
    description: &str,
    rules: &'a [BankRuleResponse],
) -> Option<&'a BankRuleResponse> {
    let description = description.to_lowercase();
    rules
        .iter()
        .find(|rule| description.contains(&rule.pattern.to_lowercase()))
}
