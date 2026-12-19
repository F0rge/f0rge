//! Trade customers' access: staff invite and revoke, a customer accepts and signs in.

use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::{ports::IdentityProvider, staff_access::refuse_disabled_person};
use crate::{
    domain::{
        clerk_profile::verified_primary_email,
        customers::{CustomerStanding, TRADE, assert_customer_active},
        error::{Error, Found, Result},
        identity::{ClerkSession, PortalPrincipal, hex, require_matching_host},
        permissions::SALES_CUSTOMERS,
        portal::{
            INVITATION_LIFETIME, NewPortalAccess, NewPortalInvitation, PortalAccess,
            PortalInvitation,
        },
        text::strip,
        time::Timestamp,
        users::Team,
    },
    infrastructure::db::{Tx, directory, portal},
    state::AppState,
};

/// An approved access with the name of its business.
#[derive(Debug, Clone)]
pub struct NamedAccess {
    pub access: PortalAccess,
    pub organisation_name: String,
}

// Staff side.

fn staff_customer(tx: &mut Tx<'_>, customer_id: Uuid) -> Result<(CustomerStanding, Team)> {
    let staff = tx
        .staff()
        .map_err(|_| Error::unauthorized("Staff organisation required"))?;
    let team_id = staff.team_id;
    if !tx.may(SALES_CUSTOMERS) {
        return Err(Error::forbidden("Customer access permission required"));
    }
    let customer =
        portal::customer_standing(tx, team_id, customer_id)?.found("Customer not found")?;
    if customer.customer_type != TRADE {
        return Err(Error::validation(
            "Portal access is only for trade customers",
        ));
    }
    let team = directory::team_by_id(tx, team_id)?
        .filter(Team::is_active)
        .ok_or_else(|| Error::unauthorized("Staff organisation is unavailable"))?;
    Ok((customer, team))
}

/// Returns the invitation and its token, which is shown this once.
pub fn invite(
    tx: &mut Tx<'_>,
    customer_id: Uuid,
    email: &str,
) -> Result<(PortalInvitation, String)> {
    let (customer, team) = staff_customer(tx, customer_id)?;
    assert_customer_active(customer.is_archived)?;
    // Two random UUIDs: 244 bits, as unguessable as Python's 256-bit token.
    let token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    let now = tx.now();
    let invitation = NewPortalInvitation {
        organisation_id: team.id,
        customer_id: customer.id,
        email: strip(email).to_lowercase(),
        token_hash: token_hash(&token),
        expires_at: Timestamp::new(*now + INVITATION_LIFETIME),
        invited_by: tx.user_id()?,
    };
    Ok((portal::insert_invitation(tx, &invitation, now)?, token))
}

pub fn invitations(tx: &mut Tx<'_>, customer_id: Uuid) -> Result<Vec<PortalInvitation>> {
    let (_, team) = staff_customer(tx, customer_id)?;
    Ok(portal::list_invitations(tx, team.id, customer_id)?)
}

pub fn revoke_invitation(tx: &mut Tx<'_>, customer_id: Uuid, invitation_id: Uuid) -> Result<()> {
    let (_, team) = staff_customer(tx, customer_id)?;
    let invitation = portal::lock_invitation(tx, team.id, customer_id, invitation_id)?
        .found("Invitation not found")?;
    if invitation.used_at.is_some() {
        return Err(Error::conflict(
            "Revoke the accepted customer access instead",
        ));
    }
    if invitation.revoked_at.is_none() {
        let now = tx.now();
        portal::revoke_invitation(tx, invitation.id, now)?;
    }
    Ok(())
}

pub fn staff_access(tx: &mut Tx<'_>, customer_id: Uuid) -> Result<Vec<NamedAccess>> {
    let (_, team) = staff_customer(tx, customer_id)?;
    let rows = portal::list_access_for_customer(tx, team.id, customer_id)?;
    let named = |access| NamedAccess {
        access,
        organisation_name: team.name.clone(),
    };
    Ok(rows.into_iter().map(named).collect())
}

pub fn revoke_access(tx: &mut Tx<'_>, customer_id: Uuid, access_id: Uuid) -> Result<()> {
    let (_, team) = staff_customer(tx, customer_id)?;
    let access = portal::lock_access(tx, team.id, customer_id, access_id)?
        .found("Customer access not found")?;
    let now = tx.now();
    if access.revoked_at.is_none() {
        portal::revoke_access(tx, access.id, now)?;
    }
    if portal::portal_user_disabled(tx, team.id, customer_id, access.portal_user_id)? == Some(false)
    {
        portal::set_portal_user_disabled(tx, access.portal_user_id, true, now)?;
    }
    Ok(())
}

// Customer side.

/// The businesses a customer may enter. The customer's current name is tenant data, so
/// each is read in its own transaction. One connection at a time: a pool of one works.
pub fn organisations(state: &AppState, session: &ClerkSession) -> Result<Vec<NamedAccess>> {
    let approved = state.tx(None, |tx| {
        refuse_disabled_person(tx, &session.user_id)?;
        Ok(portal::list_access_for_subject(tx, &session.user_id)?)
    })?;
    let mut choices = Vec::new();
    for (mut access, organisation_name) in approved {
        let name = state.tx(Some(access.organisation_id), |tx| {
            Ok(portal::active_customer_name(tx, &access)?)
        })?;
        if let Some(name) = name {
            access.customer_name = name;
            choices.push(NamedAccess {
                access,
                organisation_name,
            });
        }
    }
    Ok(choices)
}

/// Uses an invitation. `email` is the caller's verified primary address at Clerk.
pub fn accept(
    tx: &mut Tx<'_>,
    session: &ClerkSession,
    token: &str,
    email: &str,
) -> Result<NamedAccess> {
    let subject = &session.user_id;
    refuse_disabled_person(tx, subject)?;
    let now = tx.now();
    let invitation = portal::lock_invitation_by_token(tx, &token_hash(token))?
        .filter(|invitation| invitation.status(now) == "pending")
        .ok_or_else(|| {
            Error::validation("Invitation is invalid, expired, revoked or already used")
        })?;
    if invitation.email != email {
        return Err(Error::forbidden(
            "Sign in with the verified email invited by the business",
        ));
    }
    let team = directory::team_by_id(tx, invitation.organisation_id)?
        .filter(Team::is_active)
        .ok_or_else(|| Error::validation("This organisation is unavailable"))?;
    portal::lock_subject(tx, subject, team.id)?;
    tx.enter_tenant(team.id)?;
    let customer = portal::customer_standing(tx, team.id, invitation.customer_id)?
        .filter(|customer| customer.customer_type == TRADE)
        .ok_or_else(|| Error::validation("This customer approval is unavailable"))?;
    assert_customer_active(customer.is_archived)?;

    let access = match portal::lock_access_for_subject_in_team(tx, subject, team.id)? {
        Some(access) if access.customer_id != customer.id || access.revoked_at.is_none() => {
            return Err(Error::conflict(
                "This identity already has customer access in this organisation",
            ));
        }
        Some(access) => {
            if portal::portal_user_disabled(tx, team.id, customer.id, access.portal_user_id)?
                .is_none()
            {
                return Err(Error::validation("Customer identity is unavailable"));
            }
            portal::set_portal_user_disabled(tx, access.portal_user_id, false, now)?;
            portal::restore_access(tx, access.id, email, now)?
        }
        None => {
            // An existing portal account is never adopted because its email matches.
            if portal::portal_email_taken(tx, team.id, email)? {
                return Err(Error::conflict(
                    "Existing portal identity requires explicit operator migration",
                ));
            }
            let portal_user_id = portal::insert_portal_user(tx, customer.id, email, now)?;
            let access = NewPortalAccess {
                clerk_user_id: subject.clone(),
                organisation_id: team.id,
                customer_id: customer.id,
                customer_name: customer.name,
                email: email.to_owned(),
            };
            portal::insert_access(tx, &access, portal_user_id, now)?
        }
    };
    portal::use_invitation(tx, invitation.id, subject, now)?;
    Ok(NamedAccess {
        access,
        organisation_name: team.name,
    })
}

/// The caller's verified email, asked from Clerk before any transaction is open.
pub fn verified_email(clerk: &dyn IdentityProvider, session: &ClerkSession) -> Result<String> {
    verified_primary_email(&clerk.user(&session.user_id)?)
}

/// Checks an approved access on every request and binds the transaction to its business.
pub fn authorize(
    tx: &mut Tx<'_>,
    session: &ClerkSession,
    access_id: Uuid,
    host_slug: Option<&str>,
) -> Result<PortalPrincipal> {
    refuse_disabled_person(tx, &session.user_id)?;
    let access = portal::access_for_subject(tx, access_id, &session.user_id)?
        .ok_or_else(|| Error::unauthorized("Approved customer access is required"))?;
    let team = directory::team_by_id(tx, access.organisation_id)?
        .filter(Team::is_active)
        .ok_or_else(|| Error::unauthorized("Customer organisation is unavailable"))?;
    require_matching_host(host_slug, &team.slug)?;
    tx.enter_tenant(team.id)?;
    let unavailable = || Error::unauthorized("Customer access is unavailable");
    if portal::portal_user_disabled(tx, team.id, access.customer_id, access.portal_user_id)?
        != Some(false)
    {
        return Err(unavailable());
    }
    let customer = portal::customer_standing(tx, team.id, access.customer_id)?;
    if customer.is_none_or(|customer| customer.customer_type != TRADE) {
        return Err(unavailable());
    }
    let principal = PortalPrincipal {
        portal_user_id: access.portal_user_id,
        access_id: access.id,
        organisation_id: team.id,
    };
    tx.enter_portal(principal)?;
    Ok(principal)
}

fn token_hash(token: &str) -> String {
    hex(&Sha256::digest(token))
}
