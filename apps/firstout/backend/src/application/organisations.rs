//! The people of a business: how many, and inviting more of them through Clerk.

use serde_json::Value;
use uuid::Uuid;

use super::permissions;
use crate::{
    domain::{
        clerk_profile::{display_name, verified_primary_email},
        error::{Error, Found, Result},
        permissions::USERS_MANAGE,
        tenant_signup::{
            Invitation, InvitationStatus, MAX_MEMBERS, NO_PASSWORD, NewInvitation, Organisation,
            StaffCount, accepted_invitation, invitation_marker,
        },
        users::{Membership, Team, User},
    },
    infrastructure::db::{
        Tx, directory, roles,
        tenant_signup::{self as rows, NewClerkUser},
    },
    state::AppState,
};

/// The most members a plan at Clerk may have here.
const LIMIT_WE_SUPPORT: i64 = 20;

fn current_team(tx: &mut Tx<'_>) -> Result<Team> {
    let team_id = tx.team_id()?;
    directory::team_by_id(tx, team_id)?
        .ok_or_else(|| Error::unauthorized("Organisation membership is required"))
}

/// The caller's business, its number of members and their limit.
pub fn current(tx: &mut Tx<'_>) -> Result<(Organisation, i64, i64)> {
    let role = tx.staff()?.role.clone();
    let team = current_team(tx)?;
    let members = rows::count_members(tx, team.id)?;
    let limit = member_limit(tx, &team)?;
    Ok((Organisation { team, role }, members, limit))
}

pub fn staff_capacity(tx: &mut Tx<'_>) -> Result<StaffCount> {
    require_manage(tx)?;
    let team = current_team(tx)?;
    let members = match &team.clerk_org_id {
        Some(id) if !id.is_empty() => tx.ports().identity.members(id)?,
        _ => Vec::new(),
    };
    count_staff(tx, &team, members.len())
}

fn count_staff(tx: &mut Tx<'_>, team: &Team, at_clerk: usize) -> Result<StaffCount> {
    let active = rows::count_active_staff(tx, team.id)?;
    let at_clerk = i64::try_from(at_clerk).unwrap_or(i64::MAX);
    Ok(StaffCount {
        active,
        members: active.max(at_clerk),
        pending: rows::count_pending(tx, team.id)?,
        limit: member_limit(tx, team)?,
    })
}

/// Clerk's limit of the organisation. The standard one without a connection to Clerk.
fn member_limit(tx: &Tx<'_>, team: &Team) -> Result<i64> {
    let organisation = team.clerk_org_id.as_deref().filter(|id| !id.is_empty());
    let Some(organisation) = organisation.filter(|_| !tx.config().clerk_secret_key.is_empty())
    else {
        return Ok(MAX_MEMBERS);
    };
    let record = tx.ports().identity.organisation(organisation)?;
    record
        .and_then(|record| record["max_allowed_memberships"].as_i64())
        .filter(|limit| (1..=LIMIT_WE_SUPPORT).contains(limit))
        .ok_or_else(|| Error::validation("The organisation membership limit needs review"))
}

fn require_manage(tx: &Tx<'_>) -> Result<()> {
    if tx.may(USERS_MANAGE) {
        Ok(())
    } else {
        Err(Error::forbidden("Staff management permission is required"))
    }
}

pub fn invitations(tx: &mut Tx<'_>) -> Result<Vec<Invitation>> {
    require_manage(tx)?;
    let team_id = tx.team_id()?;
    Ok(rows::list_invitations(tx, team_id)?)
}

/// Invites a colleague, or repeats an invitation whose answer was lost.
///
/// The approval is committed before Clerk is asked, so it outlives a lost answer. Each half
/// takes the business lock and checks the approval under it.
pub fn invite(tx: &mut Tx<'_>, email: &str, role: &str) -> Result<Invitation> {
    let email = email.to_lowercase();
    let inviter = inviter(tx)?;
    let invitation_id = approve(tx, &inviter, &email, role)?;
    tx.checkpoint()?;
    let invitation = deliver(tx, &inviter, &email, invitation_id)?;
    if invitation.status == InvitationStatus::Revoked {
        tx.checkpoint()?;
        return Err(Error::conflict("This invitation needs fresh approval"));
    }
    Ok(invitation)
}

/// The caller, with their authority checked under the business lock.
struct Inviter {
    user_id: Uuid,
    role: String,
    team: Team,
    organisation: String,
}

fn inviter(tx: &mut Tx<'_>) -> Result<Inviter> {
    let (team_id, user_id) = (tx.team_id()?, tx.user_id()?);
    directory::lock_team(tx, team_id)?;
    let role = permissions::require_staff_manager_role(tx, user_id)?;
    let team = current_team(tx)?;
    let user = directory::user_by_id(tx, user_id)?.found("User not found")?;
    let is_linked = user.clerk_user_id.is_some_and(|id| !id.is_empty());
    let organisation = team.clerk_org_id.clone().filter(|id| !id.is_empty());
    match organisation.filter(|_| is_linked) {
        Some(organisation) => Ok(Inviter {
            user_id,
            role,
            team,
            organisation,
        }),
        None => Err(Error::validation(
            "Link this organisation and your account to Clerk before inviting staff",
        )),
    }
}

/// Returns the pending invitation, made or found.
fn approve(tx: &mut Tx<'_>, inviter: &Inviter, email: &str, role: &str) -> Result<Uuid> {
    let team = &inviter.team;
    if roles::by_slug(tx, team.id, role)?.is_none() {
        return Err(Error::validation("Select an existing Firstout role"));
    }
    let approved_keys = permissions::require_invitation_role(tx, &inviter.role, role)?;
    if rows::email_is_member(tx, team.id, email)? {
        return Err(Error::conflict(
            "This person already belongs to the organisation",
        ));
    }
    if let Some(pending) = rows::lock_pending_invitation(tx, team.id, email)? {
        if !is_approved(tx, &pending)? {
            let now = tx.now();
            rows::revoke_invitation(tx, pending.id, now)?;
        } else if pending.role == role {
            return Ok(pending.id);
        } else {
            return Err(Error::conflict(
                "An invitation for this email already has a different role",
            ));
        }
    }
    let members = tx.ports().identity.members(&inviter.organisation)?;
    let withdrawn = rows::withdrawn_ids(tx, team.id, email)?;
    let reissued_from_id = accepted_invitation(&members, &withdrawn)?;
    if reissued_from_id.is_none() {
        let count = count_staff(tx, team, members.len())?;
        if count.is_full() {
            return Err(Error::validation(format!(
                "This organisation supports {} staff, including its owner",
                count.limit
            )));
        }
    }
    let invitation = NewInvitation {
        email: email.to_owned(),
        role: role.to_owned(),
        invited_by_user_id: inviter.user_id,
        approved_keys,
        reissued_from_id,
    };
    let now = tx.now();
    Ok(rows::insert_invitation(tx, team.id, &invitation, now)?)
}

fn is_approved(tx: &mut Tx<'_>, invitation: &Invitation) -> Result<bool> {
    let keys = invitation.approved_keys.as_ref();
    let inviter = invitation.invited_by_user_id;
    permissions::invitation_approval_is_current(tx, inviter, &invitation.role, keys)
}

/// Has Clerk send the invitation, unless it is already on its way or the person is already a
/// member there. Returns it revoked when it lost its approval meanwhile.
fn deliver(tx: &mut Tx<'_>, inviter: &Inviter, email: &str, id: Uuid) -> Result<Invitation> {
    let team_id = inviter.team.id;
    directory::lock_team(tx, team_id)?;
    let found = rows::lock_invitation(tx, team_id, id)?
        .filter(|invitation| invitation.status != InvitationStatus::Revoked);
    let Some(mut invitation) = found else {
        return Err(Error::conflict("This invitation is no longer pending"));
    };
    if invitation.status == InvitationStatus::Accepted {
        return Ok(invitation);
    }
    if !is_approved(tx, &invitation)? {
        let now = tx.now();
        rows::revoke_invitation(tx, id, now)?;
        invitation.status = InvitationStatus::Revoked;
        return Ok(invitation);
    }
    if invitation.is_delivered() {
        return Ok(invitation);
    }
    let clerk = tx.ports().identity.clone();
    let organisation = &inviter.organisation;
    let withdrawn = rows::withdrawn_ids(tx, team_id, email)?;
    if !withdrawn.is_empty() {
        let members = clerk.members(organisation)?;
        invitation.reissued_from_id = accepted_invitation(&members, &withdrawn)?;
    }
    if invitation.reissued_from_id.is_none() {
        if !withdrawn.is_empty() {
            for remote in clerk.invitations(organisation)? {
                let is_withdrawn = invitation_marker(&remote)
                    .is_some_and(|marker| withdrawn.iter().any(|id| id.to_string() == marker));
                if is_withdrawn {
                    clerk.revoke_invitation(organisation, remote_id(&remote)?)?;
                }
            }
        }
        let remote = clerk.invite(organisation, email, id)?;
        invitation.clerk_invitation_id = Some(remote_id(&remote)?.to_owned());
    }
    let now = tx.now();
    rows::set_delivery(tx, &invitation, now)?;
    Ok(invitation)
}

fn remote_id(record: &Value) -> Result<&str> {
    record["id"]
        .as_str()
        .ok_or_else(|| Error::internal("a Clerk record has no ID"))
}

pub fn revoke_invitation(tx: &mut Tx<'_>, id: Uuid) -> Result<()> {
    let (team_id, user_id) = (tx.team_id()?, tx.user_id()?);
    directory::lock_team(tx, team_id)?;
    let role = permissions::require_staff_manager_role(tx, user_id)?;
    let invitation = rows::lock_invitation(tx, team_id, id)?.found("Invitation not found")?;
    permissions::require_invitation_role(tx, &role, &invitation.role)?;
    match invitation.status {
        InvitationStatus::Accepted => {
            return Err(Error::conflict("This invitation has already been accepted"));
        }
        InvitationStatus::Revoked => return Ok(()),
        InvitationStatus::Pending => {}
    }
    let clerk = tx.ports().identity.clone();
    let organisation = current_team(tx)?.clerk_org_id.unwrap_or_default();
    let sent = invitation.clerk_invitation_id.filter(|id| !id.is_empty());
    if let Some(sent) = sent {
        clerk.revoke_invitation(&organisation, &sent)?;
    } else if invitation.reissued_from_id.is_none() {
        // Clerk may have sent it although its answer was lost.
        for remote in clerk.invitations(&organisation)? {
            if invitation_marker(&remote) == Some(id.to_string().as_str()) {
                clerk.revoke_invitation(&organisation, remote_id(&remote)?)?;
            }
        }
    }
    let now = tx.now();
    Ok(rows::revoke_invitation(tx, id, now)?)
}

/// Joins a person to every business that invited them and where Clerk has them as a member.
/// One of the two is never enough. Each business is a transaction of its own.
pub fn accept_invitations(state: &AppState, subject: &str, profile: &Value) -> Result<()> {
    let email = verified_primary_email(profile)?;
    for remote in state.ports().identity.memberships_for_user(subject)? {
        let organisation = remote["organization"]["id"].as_str().unwrap_or_default();
        let marker = invitation_marker(&remote).and_then(|marker| Uuid::parse_str(marker).ok());
        let Some(marker) = marker else {
            continue;
        };
        let team = state.tx(None, |tx| {
            Ok(directory::team_by_clerk_org(tx, organisation)?)
        })?;
        let Some(team) = team.filter(Team::is_active) else {
            continue;
        };
        let person = Newcomer {
            subject,
            email: &email,
            display_name: &display_name(profile),
        };
        state.tx(Some(team.id), |tx| join(tx, team.id, &person, marker))?;
    }
    Ok(())
}

struct Newcomer<'a> {
    subject: &'a str,
    email: &'a str,
    display_name: &'a str,
}

fn join(tx: &mut Tx<'_>, team_id: Uuid, person: &Newcomer<'_>, marker: Uuid) -> Result<()> {
    directory::lock_team(tx, team_id)?;
    let pending = rows::lock_pending_successor(tx, team_id, person.email, marker)?;
    let Some(invitation) = pending else {
        return Ok(());
    };
    let now = tx.now();
    if !is_approved(tx, &invitation)? {
        return Ok(rows::revoke_invitation(tx, invitation.id, now)?);
    }
    let user_id = match directory::user_by_clerk_subject(tx, person.subject)? {
        Some(User {
            is_disabled: true, ..
        }) => return Ok(()),
        Some(user) => user.id,
        // Never adopt an account because its address matches.
        None if rows::email_is_known(tx, person.email)? => return Ok(()),
        None => {
            let user = NewClerkUser {
                team_id,
                email: person.email,
                clerk_user_id: person.subject,
                display_name: person.display_name,
                role: &invitation.role,
                password_hash: NO_PASSWORD,
                default_location_id: None,
            };
            rows::insert_clerk_user(tx, &user, now)?
        }
    };
    if rows::lock_membership(tx, team_id, user_id)?.is_none() {
        let member = Membership {
            id: Uuid::new_v4(),
            user_id,
            team_id,
            role: invitation.role,
            is_disabled: false,
            is_legacy_home: false,
            default_location_id: None,
        };
        directory::insert_membership(tx, &member, "clerk", now)?;
    }
    Ok(rows::accept_invitation(tx, invitation.id, now)?)
}
