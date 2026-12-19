//! Staff administration, a colleague's own profile, and the first owner.

use uuid::Uuid;

use super::{locations, permissions, staff_access::actor_id};
use crate::{
    domain::{
        error::{Error, Found, Result},
        locations::TILL_DEFAULT,
        permissions::{SLUG_BOOKS, SLUG_BUYER, SLUG_OWNER, SLUG_TILL, SLUG_WAREHOUSE},
        users::{
            HOME_TEAM_SLUG, Membership, NewStaff, SYSTEM_ROLE, StaffRecord, Team, User,
            staff_record,
        },
    },
    infrastructure::{
        db::{Tx, directory, locations as location_rows, portal, roles},
        passwords::hash_password,
    },
};

/// What an administrator may change. `None` leaves a field alone.
#[derive(Debug, Clone, Default)]
pub struct StaffChange {
    /// The inner `None` is an explicit `null`.
    pub display_name: Option<Option<String>>,
    pub role: Option<String>,
    pub is_disabled: Option<bool>,
    pub default_location_id: Option<Option<Uuid>>,
}

/// What a colleague may change about themselves.
#[derive(Debug, Clone, Default)]
pub struct ProfileChange {
    pub display_name: Option<String>,
    pub default_location_id: Option<Option<Uuid>>,
}

pub fn invitation_required() -> Error {
    Error::validation("Invite staff from Organisation settings to join with Clerk")
}

/// The business as the directory holds it.
fn current_team(tx: &mut Tx<'_>) -> Result<Team> {
    let team_id = tx.team_id()?;
    directory::team_by_id(tx, team_id)?
        .ok_or_else(|| Error::unauthorized("Tenant context required for directory access"))
}

pub fn list(tx: &mut Tx<'_>) -> Result<Vec<StaffRecord>> {
    let team = current_team(tx)?;
    let people = directory::list_colleagues(tx, team.id)?;
    Ok(records(tx, &team, people))
}

pub fn list_by_ids(tx: &mut Tx<'_>, ids: &[Uuid]) -> Result<Vec<StaffRecord>> {
    let team = current_team(tx)?;
    let people = directory::list_colleagues_by_ids(tx, team.id, ids)?;
    Ok(records(tx, &team, people))
}

pub fn get(tx: &mut Tx<'_>, user_id: Uuid) -> Result<StaffRecord> {
    let team = current_team(tx)?;
    let person =
        directory::colleague_by_id(tx, team.id, user_id)?.filter(|(user, ..)| !user.is_system());
    let (user, member, home) = person.found("User not found")?;
    Ok(staff_record(&user, &member, &team, &home, actor_id(tx)))
}

fn records(tx: &Tx<'_>, team: &Team, people: Vec<(User, Membership, Team)>) -> Vec<StaffRecord> {
    let actor = actor_id(tx);
    people
        .iter()
        .map(|(user, member, home)| staff_record(user, member, team, home, actor))
        .collect()
}

pub fn update(tx: &mut Tx<'_>, user_id: Uuid, change: &StaffChange) -> Result<StaffRecord> {
    let (team_id, actor) = (tx.team_id()?, tx.user_id()?);
    // Serialise role and access changes, then check the caller's authority again.
    directory::lock_team(tx, team_id)?;
    let actor_role = permissions::require_staff_manager_role(tx, actor)?;
    let person =
        directory::colleague_by_id(tx, team_id, user_id)?.filter(|(user, ..)| !user.is_system());
    let (before, member_before, _) = person.found("User not found")?;
    let (mut user, mut member) = (before.clone(), member_before.clone());

    let current_role = member.role_of(&user).to_owned();
    check_access_edit(tx, actor, &actor_role, user_id, &current_role, change)?;
    if let Some(role) = &change.role
        && roles::by_slug(tx, team_id, role)?.is_none()
    {
        return Err(Error::validation("Unknown role"));
    }
    match &change.role {
        Some(role) if *role != current_role => {
            permissions::require_delegable_role(tx, &actor_role, role)?
        }
        _ if change.is_disabled == Some(false) && member.is_disabled => {
            permissions::require_delegable_role(tx, &actor_role, &current_role)?;
        }
        _ => {}
    }
    if !member.is_legacy_home && change.display_name.is_some() && actor != user_id {
        return Err(Error::validation(
            "This display name is managed by the staff member",
        ));
    }
    if let Some(Some(name)) = &change.display_name {
        user.display_name = Some(name.clone());
    }
    let is_home = member.is_legacy_home;
    if let Some(role) = &change.role {
        if permissions::is_owner_role(tx, &current_role)? && !permissions::is_owner_role(tx, role)?
        {
            refuse_last_owner(tx, team_id)?;
        }
        *(if is_home {
            &mut user.role
        } else {
            &mut member.role
        }) = role.clone();
    }
    if let Some(disabled) = change.is_disabled {
        let role = member.role_of(&user).to_owned();
        if disabled && permissions::is_owner_role(tx, &role)? {
            refuse_last_owner(tx, team_id)?;
        }
        // The membership, not the person: the global flag stays for security blocks.
        member.is_disabled = disabled;
    }
    if let Some(location_id) = change.default_location_id {
        let location_id = locations::check_default(tx, location_id)?;
        *(if is_home {
            &mut user.default_location_id
        } else {
            &mut member.default_location_id
        }) = location_id;
    }
    save_changed(tx, (&before, &user), (&member_before, &member))?;
    get(tx, user_id)
}

fn save_changed(
    tx: &mut Tx<'_>,
    user: (&User, &User),
    member: (&Membership, &Membership),
) -> Result<()> {
    let now = tx.now();
    if user.0 != user.1 {
        directory::save_user(tx, user.0, user.1, now)?;
    }
    if member.0 != member.1 {
        directory::save_membership(tx, member.0, member.1, now)?;
    }
    Ok(())
}

fn check_access_edit(
    tx: &mut Tx<'_>,
    actor: Uuid,
    actor_role: &str,
    user_id: Uuid,
    role: &str,
    change: &StaffChange,
) -> Result<()> {
    let new_role = change.role.as_deref();
    if actor == user_id
        && (change.is_disabled == Some(true) || new_role.is_some_and(|new| new != role))
    {
        return Err(Error::conflict(
            "You cannot change your own role or disable your own access",
        ));
    }
    if permissions::is_owner_role(tx, actor_role)? {
        return Ok(());
    }
    let grants_ownership = match new_role {
        Some(new) => permissions::is_owner_role(tx, new)?,
        None => false,
    };
    if grants_ownership || permissions::is_owner_role(tx, role)? {
        return Err(Error::forbidden(
            "Only an owner can change another owner's access or grant ownership",
        ));
    }
    Ok(())
}

fn refuse_last_owner(tx: &mut Tx<'_>, team_id: Uuid) -> Result<()> {
    let slugs = roles::owner_slugs(tx, team_id)?;
    if directory::count_holders(tx, team_id, &slugs, true)? <= 1 {
        return Err(Error::conflict("Cannot demote the last owner"));
    }
    Ok(())
}

/// Returns the person's own record: their home business and the role they hold there.
pub fn update_profile(tx: &mut Tx<'_>, change: &ProfileChange) -> Result<StaffRecord> {
    let (team_id, user_id) = (tx.team_id()?, tx.user_id()?);
    let (before, member_before, _) =
        directory::colleague_by_id(tx, team_id, user_id)?.found("User not found")?;
    let (mut user, mut member) = (before.clone(), member_before.clone());
    if let Some(name) = &change.display_name {
        user.display_name = Some(name.clone());
    }
    if let Some(location_id) = change.default_location_id {
        let location_id = locations::check_default(tx, location_id)?;
        if member.is_legacy_home {
            user.default_location_id = location_id;
        } else {
            member.default_location_id = location_id;
        }
    }
    save_changed(tx, (&before, &user), (&member_before, &member))?;
    // Python refreshes too: an administrator may have changed the person meanwhile.
    let (user, _, home) =
        directory::colleague_by_id(tx, team_id, user_id)?.found("User not found")?;
    Ok(StaffRecord {
        id: user.id,
        email: user.email,
        display_name: user.display_name,
        role: user.role,
        is_disabled: user.is_disabled,
        team_id: home.id,
        team_name: home.name,
        default_location_id: user.default_location_id,
        // Python leaves this at its default here.
        can_edit_display_name: false,
    })
}

// Seeding.

/// The first business and its owner, on a database without people.
pub fn bootstrap_owner(tx: &mut Tx<'_>) -> Result<()> {
    if directory::any_user_exists(tx)? {
        return Ok(());
    }
    let now = tx.now();
    let team = match directory::first_team(tx)? {
        Some(team) => team,
        None => directory::insert_team(tx, "Firstout", HOME_TEAM_SLUG, None, now)?,
    };
    let owner = NewStaff {
        team_id: team.id,
        email: tx.config().seed_owner_email.clone(),
        password_hash: hash_password(&tx.config().seed_owner_password)?,
        display_name: Some("Owner".into()),
        role: SLUG_OWNER.into(),
        is_disabled: false,
        default_location_id: None,
    };
    directory::insert_home_staff(tx, &owner, now)?;
    Ok(())
}

/// One colleague per built-in role, and a default location for till staff without one.
pub fn seed_role_users(tx: &mut Tx<'_>) -> Result<()> {
    let team_id = tx.team_id()?;
    let till_location = location_rows::active_id_by_name_and_type(tx, TILL_DEFAULT)?;
    let config = tx.config();
    let people = [
        (
            "till@example.com",
            SLUG_TILL,
            "Till",
            config.seed_till_password.clone(),
        ),
        (
            "books@example.com",
            SLUG_BOOKS,
            "Books",
            config.seed_books_password.clone(),
        ),
        (
            "warehouse@example.com",
            SLUG_WAREHOUSE,
            "Warehouse",
            config.seed_warehouse_password.clone(),
        ),
        (
            "buyer@example.com",
            SLUG_BUYER,
            "Buyer",
            config.seed_buyer_password.clone(),
        ),
    ];
    for (email, role, name, password) in people {
        let known = directory::user_by_email(tx, email)?;
        if let Some(user) = known
            && directory::colleague_by_id(tx, team_id, user.id)?.is_some()
        {
            continue;
        }
        let now = tx.now();
        let person = NewStaff {
            team_id,
            email: email.into(),
            password_hash: hash_password(&password)?,
            display_name: Some(name.into()),
            role: role.into(),
            is_disabled: false,
            default_location_id: till_location.filter(|_| role == SLUG_TILL),
        };
        directory::insert_home_staff(tx, &person, now)?;
    }
    if let Some(location_id) = till_location {
        let now = tx.now();
        directory::fill_till_default(tx, team_id, SLUG_TILL, location_id, now)?;
    }
    Ok(())
}

/// The disabled user that automated storefront stock movements are attributed to.
pub fn ensure_storefront_actor(tx: &mut Tx<'_>, company_id: Option<Uuid>) -> Result<Uuid> {
    let team_id = tx.team_id()?;
    if company_id.is_some_and(|id| id != team_id) {
        return Err(Error::validation(
            "Storefront company does not match tenant context",
        ));
    }
    let team = directory::team_by_id(tx, team_id)?
        .ok_or_else(|| Error::validation("Storefront operational company is unavailable"))?;
    let email = if team.slug == HOME_TEAM_SLUG {
        "storefront-integration@system.example.com".to_owned()
    } else {
        format!("storefront-{team_id}@system.example.com")
    };
    if let Some(actor) = directory::user_by_email(tx, &email)? {
        if actor.team_id != team_id || !actor.is_system() || !actor.is_disabled {
            return Err(Error::validation(
                "Storefront system actor is not safely configured",
            ));
        }
        return Ok(actor.id);
    }
    let now = tx.now();
    let secret = format!("{}{}", Uuid::new_v4(), Uuid::new_v4());
    let actor = NewStaff {
        team_id,
        email,
        password_hash: hash_password(&secret)?,
        display_name: Some("Storefront integration (system)".into()),
        role: SYSTEM_ROLE.into(),
        is_disabled: true,
        default_location_id: None,
    };
    Ok(directory::insert_home_staff(tx, &actor, now)?)
}

/// The customer till sales without a name belong to.
pub fn seed_walk_in_customer(tx: &mut Tx<'_>) -> Result<()> {
    let now = tx.now();
    portal::insert_named_customer_once(tx, crate::domain::customers::WALK_IN_CUSTOMER_NAME, now)?;
    Ok(())
}
