//! Opening a business, and inviting staff to it.

use std::collections::BTreeSet;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::{
    canonical_json::serialized_payload,
    error::{Error, Result},
    identity::hex,
    users::Team,
};
use crate::text_enum;

/// People in one business while there is no paid plan.
pub const MAX_MEMBERS: i64 = 5;
/// Businesses one person may open.
pub const MAX_BUSINESSES: i64 = 3;
/// In place of a password digest. It matches no password.
pub const NO_PASSWORD: &str = "!clerk-only";

/// The materials a new business starts with, and their families.
pub const DEFAULT_MATERIALS: [(&str, &str); 18] = [
    ("Bouclé", "fabric"),
    ("Velvet", "fabric"),
    ("Linen", "fabric"),
    ("Wool", "fabric"),
    ("Leather", "leather"),
    ("Oak", "wood"),
    ("Ash", "wood"),
    ("Teak", "wood"),
    ("Beech", "wood"),
    ("Walnut", "wood"),
    ("Pine", "wood"),
    ("Travertine", "stone"),
    ("Marble", "stone"),
    ("Brass", "metal"),
    ("Steel", "metal"),
    ("Aluminium", "metal"),
    ("Glass", "glass"),
    ("Rattan", "woven"),
];

/// The marker Clerk keeps on a membership that came from one of our invitations.
const MARKER: &str = "firstout_invitation_id";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignupIntent {
    pub name: String,
    pub slug: String,
    pub legal_name: Option<String>,
    pub address: String,
    pub vat_number: String,
    pub location_name: String,
}

impl SignupIntent {
    /// Recognises the same request when it is sent again. Attempts from before the port are
    /// recognised too: SHA-256 of Python's `json.dumps(fields, sort_keys=True)`.
    pub fn digest(&self) -> String {
        let fields = [
            ("address", json!(self.address)),
            ("legal_name", json!(self.legal_name)),
            ("location_name", json!(self.location_name)),
            ("name", json!(self.name)),
            ("slug", json!(self.slug)),
            ("vat_number", json!(self.vat_number)),
        ];
        let pairs: Vec<String> = fields
            .iter()
            .map(|(name, value)| format!("\"{name}\": {}", serialized_payload(value)))
            .collect();
        hex(&Sha256::digest(format!("{{{}}}", pairs.join(", "))))
    }
}

/// One person's request for one business address. It stays, so a lost answer can be repeated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignupAttempt {
    pub id: Uuid,
    pub clerk_user_id: String,
    pub payload_digest: String,
    /// Set once Clerk has the organisation.
    pub clerk_org_id: Option<String>,
    /// Set once the business exists here.
    pub result_team_id: Option<Uuid>,
}

/// A business a person may enter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Organisation {
    pub team: Team,
    /// The person's role in it.
    pub role: String,
}

text_enum! {
    pub enum InvitationStatus { Pending = "pending", Accepted = "accepted", Revoked = "revoked" }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invitation {
    pub id: Uuid,
    pub email: String,
    pub role: String,
    pub status: InvitationStatus,
    pub clerk_invitation_id: Option<String>,
    /// What the role granted when the invitation was approved.
    pub approved_keys: Option<BTreeSet<String>>,
    /// The withdrawn invitation through which the person is already a member at Clerk.
    pub reissued_from_id: Option<Uuid>,
    pub invited_by_user_id: Uuid,
}

impl Invitation {
    pub fn is_delivered(&self) -> bool {
        self.clerk_invitation_id
            .as_ref()
            .is_some_and(|id| !id.is_empty())
            || self.reissued_from_id.is_some()
            || self.status == InvitationStatus::Accepted
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewInvitation {
    pub email: String,
    pub role: String,
    pub invited_by_user_id: Uuid,
    pub approved_keys: BTreeSet<String>,
    pub reissued_from_id: Option<Uuid>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StaffCount {
    pub active: i64,
    /// Ours or Clerk's, whichever is more.
    pub members: i64,
    pub pending: i64,
    pub limit: i64,
}

impl StaffCount {
    pub fn is_full(&self) -> bool {
        self.members + self.pending >= self.limit
    }
}

/// Our invitation on one of Clerk's membership or invitation records.
pub fn invitation_marker(record: &Value) -> Option<&str> {
    record["public_metadata"][MARKER].as_str()
}

/// The withdrawn invitation that one of Clerk's members accepted all the same.
pub fn accepted_invitation(members: &[Value], withdrawn: &[Uuid]) -> Result<Option<Uuid>> {
    let accepted: BTreeSet<Uuid> = members
        .iter()
        .filter_map(invitation_marker)
        .filter_map(|marker| withdrawn.iter().find(|id| id.to_string() == marker))
        .copied()
        .collect();
    if accepted.len() > 1 {
        return Err(Error::conflict(
            "Multiple Clerk memberships match this invitation history",
        ));
    }
    Ok(accepted.into_iter().next())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The digest the Python made for the same request.
    #[test]
    fn a_request_has_the_digest_python_gave_it() {
        let intent = SignupIntent {
            name: "Café “Möbel”".into(),
            slug: "cafe-mobel".into(),
            legal_name: None,
            address: "1 Road\nTown \\ \u{1F6CB}".into(),
            vat_number: String::new(),
            location_name: "Main location".into(),
        };
        assert_eq!(
            intent.digest(),
            "510058f48f2e6a29e665d3f7089fa1249e14085ededa6057426e8c1a78925948"
        );
    }

    #[test]
    fn one_withdrawn_invitation_may_have_been_accepted() {
        let ids = [Uuid::from_u128(1), Uuid::from_u128(2)];
        let member = |marker: &str| json!({"public_metadata": {MARKER: marker}});
        let first = member(&ids[0].to_string());
        assert_eq!(
            accepted_invitation(&[json!({"public_metadata": null}), member("x")], &ids).unwrap(),
            None
        );
        let twice = [first.clone(), first.clone()];
        assert_eq!(accepted_invitation(&twice, &ids).unwrap(), Some(ids[0]));
        let both = [first, member(&ids[1].to_string())];
        assert!(accepted_invitation(&both, &ids).is_err());
    }
}
