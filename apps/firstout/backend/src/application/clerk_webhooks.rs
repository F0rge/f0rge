//! Events from Clerk. An event only says that something changed: what is true now is asked
//! from Clerk, so old events and events out of order do no harm.

use super::organisations;
use crate::{
    domain::{
        clerk_webhooks::{ClerkEvent, Delivery, verified_event},
        error::{Error, Result},
    },
    infrastructure::db::{Tx, directory, tenant_signup as rows},
    state::AppState,
    text_enum,
};

text_enum! {
    /// Quarantined: remembered and not acted on, because reconciling is switched off.
    pub enum Outcome {
        Duplicate = "duplicate",
        Quarantined = "quarantined",
        Processed = "processed",
    }
}

/// An event that fails is not remembered, so Clerk sends it again.
pub fn receive(state: &AppState, delivery: &Delivery, payload: &[u8]) -> Result<Outcome> {
    let config = state.config();
    let now = state.ports().clock.now().timestamp();
    let event = verified_event(&config.clerk_webhook_secret, delivery, payload, now)?;
    state.tx(None, |tx| {
        let now = tx.now();
        if !rows::remember_event(tx, &delivery.id, &event.kind, now)? {
            return Ok(Outcome::Duplicate);
        }
        if !config.clerk_webhook_reconcile_enabled {
            return Ok(Outcome::Quarantined);
        }
        if !config.is_enforced() || !config.clerk_enabled {
            return Err(Error::unavailable(
                "Clerk reconciliation requires enforced tenancy",
            ));
        }
        reconcile(state, tx, &event)?;
        Ok(Outcome::Processed)
    })
}

/// Linking a person to an existing staff account is always an operator's decision.
fn reconcile(state: &AppState, tx: &mut Tx<'_>, event: &ClerkEvent) -> Result<()> {
    let Some((subject, organisation)) = event.membership() else {
        return Ok(());
    };
    let Some(team) = directory::team_by_clerk_org(tx, organisation)? else {
        return Ok(());
    };
    let clerk = &state.ports().identity;
    let is_member = clerk.membership(organisation, subject)?.is_some();
    let membership = match directory::user_by_clerk_subject(tx, subject)? {
        Some(user) => rows::lock_membership(tx, team.id, user.id)?,
        None => None,
    };
    match membership {
        // Coming back at Clerk does not return access an administrator took away.
        Some(membership) => {
            if !membership.is_home && !is_member && !membership.is_disabled {
                let now = tx.now();
                rows::disable_membership(tx, membership.id, now)?;
            }
            Ok(())
        }
        None if is_member => {
            organisations::accept_invitations(state, subject, &clerk.user(subject)?)
        }
        None => Ok(()),
    }
}
