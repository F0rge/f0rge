//! Who is signed in, and the retired local password endpoints: Clerk signs people in.

use uuid::Uuid;

use crate::{
    domain::error::{Error, Result},
    infrastructure::db::{Tx, directory},
};

pub fn local_login_retired() -> Error {
    Error::validation("Sign in with Clerk; local password login has been retired")
}

pub fn local_reset_retired() -> Error {
    Error::validation("Use Clerk to recover your account; local password reset has been retired")
}

/// The signed-in colleague as their own screen shows them.
#[derive(Debug, Clone)]
pub struct Me {
    pub user_id: Uuid,
    pub email: String,
    pub display_name: Option<String>,
    pub role: String,
    pub permissions: Vec<String>,
    pub team_id: Uuid,
    pub team_name: String,
    pub default_location_id: Option<Uuid>,
}

pub fn me(tx: &mut Tx<'_>) -> Result<Me> {
    let staff = tx.staff()?.clone();
    let (user, ..) = directory::colleague_by_id(tx, staff.team_id, staff.user_id)?
        .filter(|(user, ..)| !user.is_disabled)
        .ok_or_else(|| Error::unauthorized("Invalid session"))?;
    Ok(Me {
        user_id: user.id,
        email: user.email,
        display_name: user.display_name,
        role: staff.role,
        permissions: staff.permissions.into_iter().collect(),
        team_id: staff.team_id,
        team_name: staff.team_name,
        default_location_id: staff.default_location_id,
    })
}
