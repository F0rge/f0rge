//! Turning a verified credential into a colleague of one business, on every request.

use std::collections::BTreeSet;

use uuid::Uuid;

use super::permissions;
use crate::{
    domain::{
        error::{Error, Kind, Refusal, Result},
        identity::{
            ClerkSession, McpActor, StaffIdentity, StaffTabCredential, require_matching_host,
            staff_tab_conflict, staff_tab_required,
        },
        permissions::Require,
        users::{HOME_TEAM_SLUG, User},
    },
    infrastructure::db::{Tx, directory},
};

/// What a request proved before the database is asked.
pub enum Credential {
    Clerk {
        session: ClerkSession,
        /// The tenant the request's host names, if any.
        host_slug: Option<String>,
        /// The raw `X-Firstout-Tab` header.
        tab: Option<String>,
    },
    Mcp(McpActor),
}

/// A colleague whose session is verified but whose browser tab is not yet checked.
pub struct VerifiedStaffSession {
    pub identity: StaffIdentity,
    credential: Option<StaffTabCredential>,
    tab_sent: bool,
    tab_session_id: Option<String>,
    tab_digest: Option<String>,
}

impl VerifiedStaffSession {
    /// The tab this request comes from, or 428 when the header is absent or malformed.
    pub fn require_credential(&self) -> Result<&StaffTabCredential> {
        self.credential.as_ref().ok_or_else(staff_tab_required)
    }

    pub fn require_active_tab(&self) -> Result<()> {
        let credential = self.require_credential()?;
        if credential.matches(self.tab_session_id.as_deref(), self.tab_digest.as_deref()) {
            Ok(())
        } else {
            Err(staff_tab_conflict())
        }
    }
}

/// Binds the transaction to the caller's business and returns who they are there.
pub fn enter(tx: &mut Tx<'_>, credential: &Credential) -> Result<StaffIdentity> {
    let mut identity = match credential {
        Credential::Mcp(actor) => mcp_identity(tx, actor)?,
        Credential::Clerk { .. } => {
            let session = verify_session(tx, credential)?;
            // A client from before tabs existed sends no header. It may continue only until
            // the account first claims a tab, including after signing out.
            if session.tab_session_id.is_some() || session.tab_sent {
                session.require_active_tab()?;
            }
            session.identity
        }
    };
    tx.enter_tenant(identity.team_id)?;
    identity.permissions = permissions::role_keys(tx, &identity.role)?;
    tx.enter_staff(identity.clone())?;
    Ok(identity)
}

/// Called with the team locked. Keep the person's active tab and membership stable
/// until the freshly authorized photo write commits.
pub fn lock_photo_writer(tx: &mut Tx<'_>, staff: &StaffIdentity) -> Result<()> {
    directory::lock_active_staff_for_photo(tx, staff.user_id)?.ok_or_else(invalid_session)?;
    directory::lock_staff_membership(tx, staff.team_id, staff.user_id)?
        .ok_or_else(|| Error::unauthorized("Invalid membership"))?;
    Ok(())
}

/// Refuses a caller who holds none of the required keys.
pub fn require(tx: &Tx<'_>, require: Require) -> Result<()> {
    if require.0.is_empty() || require.0.iter().any(|key| tx.may(key)) {
        return Ok(());
    }
    Err(Error::Refused(Box::new(Refusal {
        kind: Kind::Forbidden,
        detail: "Forbidden".into(),
        headers: Vec::new(),
        required_permissions: require.0,
    })))
}

pub fn verify_session(tx: &mut Tx<'_>, credential: &Credential) -> Result<VerifiedStaffSession> {
    let Credential::Clerk {
        session,
        host_slug,
        tab,
    } = credential
    else {
        return Err(Error::unauthorized("A Clerk sign-in is required"));
    };
    let user = directory::user_by_clerk_subject(tx, &session.user_id)?;
    let (user, identity) = staff_identity(tx, user, &session.org_id)?;
    if session.org_slug != identity.team_slug {
        return Err(Error::forbidden("Organisation slug mismatch"));
    }
    require_matching_host(host_slug.as_deref(), &identity.team_slug)?;
    Ok(VerifiedStaffSession {
        credential: StaffTabCredential::from_header(
            identity.user_id,
            &session.session_id,
            tab.as_deref(),
        ),
        tab_sent: tab.is_some(),
        tab_session_id: user.staff_tab_session_id,
        tab_digest: user.staff_tab_digest,
        identity,
    })
}

fn mcp_identity(tx: &mut Tx<'_>, actor: &McpActor) -> Result<StaffIdentity> {
    let user = directory::user_by_id(tx, actor.user_id())?;
    let (_, identity) = staff_identity(tx, user, actor.clerk_org_id())?;
    if identity.team_id != actor.team_id() {
        // The organisation now resolves to another business than the token's.
        return Err(invalid_session());
    }
    Ok(identity)
}

fn invalid_session() -> Error {
    Error::unauthorized("Invalid session")
}

fn staff_identity(
    tx: &mut Tx<'_>,
    user: Option<User>,
    clerk_org_id: &str,
) -> Result<(User, StaffIdentity)> {
    let user = user
        .filter(|user| !user.is_disabled && !user.is_system())
        .ok_or_else(invalid_session)?;
    let organisation = Some(clerk_org_id).filter(|id| !id.is_empty());
    let Some((member, team)) = directory::membership_for_session(tx, &user, organisation)? else {
        return Err(Error::unauthorized("Invalid membership"));
    };
    if !tx.config().is_enforced() && (team.slug != HOME_TEAM_SLUG || organisation.is_some()) {
        return Err(Error::forbidden("Tenant cutover is not active"));
    }
    if member.is_disabled {
        return Err(Error::unauthorized("Invalid membership"));
    }
    if !team.is_active() {
        return Err(Error::forbidden("Membership unavailable"));
    }
    let identity = StaffIdentity {
        user_id: user.id,
        team_id: team.id,
        role: member.role_of(&user).to_owned(),
        default_location_id: member.default_location_of(&user),
        team_name: team.name,
        team_slug: team.slug,
        permissions: BTreeSet::new(), // Filled by `enter`, once the business is set.
    };
    Ok((user, identity))
}

/// A person blocked everywhere is also blocked from the trade portal.
pub fn refuse_disabled_person(tx: &mut Tx<'_>, clerk_subject: &str) -> Result<()> {
    let user = directory::user_by_clerk_subject(tx, clerk_subject)?;
    if user.is_some_and(|user| user.is_disabled) {
        return Err(Error::unauthorized("Account is unavailable"));
    }
    Ok(())
}

/// The acting colleague, or `None` in startup and test set-up code.
pub fn actor_id(tx: &Tx<'_>) -> Option<Uuid> {
    tx.staff().ok().map(|staff| staff.user_id)
}
