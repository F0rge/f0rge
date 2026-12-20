//! The browser tab that owns a colleague's account, across all their Clerk sessions.

use crate::{
    application::ports::IdentityProvider,
    domain::{
        error::Result,
        identity::{StaffTabCredential, staff_tab_conflict},
    },
    infrastructure::db::{Tx, directory},
};

/// Gives the account to this tab. Refuses while another tab has it, unless `take_over`.
///
/// The row is locked even while no tab owns it, so two first claims cannot both win.
pub fn claim(
    tx: &mut Tx<'_>,
    clerk: &dyn IdentityProvider,
    credential: &StaffTabCredential,
    take_over: bool,
) -> Result<()> {
    let Some((session_id, digest)) = directory::lock_staff_tab(tx, credential.user_id)? else {
        return Err(staff_tab_conflict());
    };
    if credential.matches(session_id.as_deref(), digest.as_deref()) {
        return Ok(());
    }
    let same_session = session_id.as_deref() == Some(credential.session_id.as_str());
    // A signed-out session stays recorded while the account is free, so its token, valid
    // for a little longer, cannot take the account back.
    let refused = if digest.is_none() {
        same_session
    } else {
        !take_over
    };
    if refused {
        return Err(staff_tab_conflict());
    }
    // A cached token can outlive its revoked session. Ask Clerk before the account moves.
    let moves = take_over || (session_id.is_some() && !same_session);
    if moves && !clerk.session_active(&credential.session_id)? {
        return Err(staff_tab_conflict());
    }
    directory::save_staff_tab(
        tx,
        credential.user_id,
        &credential.session_id,
        Some(&credential.digest),
    )?;
    Ok(())
}

/// Ends the Clerk session and frees the account.
///
/// The row stays locked through Clerk's answer: if the account moved first, the old tab
/// must not revoke the session the new tab shares.
pub fn sign_out(
    tx: &mut Tx<'_>,
    clerk: &dyn IdentityProvider,
    credential: &StaffTabCredential,
) -> Result<()> {
    let owner = directory::lock_staff_tab(tx, credential.user_id)?;
    let owns = owner.is_some_and(|(session_id, digest)| {
        credential.matches(session_id.as_deref(), digest.as_deref())
    });
    if !owns {
        return Err(staff_tab_conflict());
    }
    clerk.revoke_session(&credential.session_id)?;
    directory::save_staff_tab(tx, credential.user_id, &credential.session_id, None)?;
    Ok(())
}
