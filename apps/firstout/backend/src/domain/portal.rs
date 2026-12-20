//! Trade portal access: an explicit staff approval, never a staff membership.

use chrono::TimeDelta;
use uuid::Uuid;

use super::time::Timestamp;

/// Days an invitation link works.
pub const INVITATION_LIFETIME: TimeDelta = TimeDelta::days(7);
/// Stored where a password digest would be: matches no password.
pub const NO_PASSWORD: &str = "!clerk-only";

/// One customer's approval to sign in, kept outside the tenant tables so the customer can
/// list the businesses that approved them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortalAccess {
    pub id: Uuid,
    pub clerk_user_id: String,
    pub organisation_id: Uuid,
    pub portal_user_id: Uuid,
    pub customer_id: Uuid,
    pub customer_name: String,
    pub email: String,
    pub revoked_at: Option<Timestamp>,
}

#[derive(Debug, Clone)]
pub struct NewPortalAccess {
    pub clerk_user_id: String,
    pub organisation_id: Uuid,
    pub customer_id: Uuid,
    pub customer_name: String,
    pub email: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortalInvitation {
    pub id: Uuid,
    pub organisation_id: Uuid,
    pub customer_id: Uuid,
    pub email: String,
    pub expires_at: Timestamp,
    pub used_at: Option<Timestamp>,
    pub revoked_at: Option<Timestamp>,
}

#[derive(Debug, Clone)]
pub struct NewPortalInvitation {
    pub organisation_id: Uuid,
    pub customer_id: Uuid,
    pub email: String,
    /// SHA-256 of the token. The token itself is shown once and never stored.
    pub token_hash: String,
    pub expires_at: Timestamp,
    pub invited_by: Uuid,
}

impl PortalInvitation {
    pub fn status(&self, now: Timestamp) -> &'static str {
        if self.revoked_at.is_some() {
            "revoked"
        } else if self.used_at.is_some() {
            "accepted"
        } else if self.expires_at <= now {
            "expired"
        } else {
            "pending"
        }
    }
}
