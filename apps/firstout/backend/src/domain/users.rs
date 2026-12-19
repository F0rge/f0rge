//! The identity directory: people, businesses and who belongs to which.

use uuid::Uuid;

/// A person. The password digest is never loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    pub id: Uuid,
    /// The home business, which owns this record.
    pub team_id: Uuid,
    pub email: String,
    pub display_name: Option<String>,
    pub role: String,
    /// Blocks the person everywhere. A business disables the membership instead.
    pub is_disabled: bool,
    pub default_location_id: Option<Uuid>,
    pub clerk_user_id: Option<String>,
    pub staff_tab_session_id: Option<String>,
    pub staff_tab_digest: Option<String>,
}

/// Role of the users that attribute automated changes. They can never sign in.
pub const SYSTEM_ROLE: &str = "system";

impl User {
    pub fn is_system(&self) -> bool {
        self.role == SYSTEM_ROLE
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Membership {
    pub id: Uuid,
    pub user_id: Uuid,
    pub team_id: Uuid,
    pub role: String,
    pub is_disabled: bool,
    /// In the home business the role and default location live on the user.
    pub is_legacy_home: bool,
    pub default_location_id: Option<Uuid>,
}

impl Membership {
    pub fn role_of<'a>(&'a self, user: &'a User) -> &'a str {
        if self.is_legacy_home {
            &user.role
        } else {
            &self.role
        }
    }

    pub fn default_location_of(&self, user: &User) -> Option<Uuid> {
        if self.is_legacy_home {
            user.default_location_id
        } else {
            self.default_location_id
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Team {
    pub id: Uuid,
    pub name: String,
    pub slug: String,
    pub status: String,
    pub clerk_org_id: Option<String>,
}

/// The slug of the original business. Its shops and demo data are never given to another.
pub const HOME_TEAM_SLUG: &str = "firstout";

impl Team {
    pub fn is_active(&self) -> bool {
        self.status == "active"
    }
}

/// A colleague as one business sees them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StaffRecord {
    pub id: Uuid,
    pub email: String,
    pub display_name: Option<String>,
    pub role: String,
    pub is_disabled: bool,
    pub team_id: Uuid,
    pub team_name: String,
    pub default_location_id: Option<Uuid>,
    pub can_edit_display_name: bool,
}

/// Python's `UserService._directory_response`. `home_team` is the user's own business.
pub fn staff_record(
    user: &User,
    member: &Membership,
    team: &Team,
    home_team: &Team,
    actor: Option<Uuid>,
) -> StaffRecord {
    let shown = if member.is_legacy_home {
        home_team
    } else {
        team
    };
    StaffRecord {
        id: user.id,
        email: user.email.clone(),
        display_name: user.display_name.clone(),
        role: member.role_of(user).to_owned(),
        is_disabled: user.is_disabled || member.is_disabled,
        team_id: shown.id,
        team_name: shown.name.clone(),
        default_location_id: member.default_location_of(user),
        can_edit_display_name: member.is_legacy_home || actor == Some(user.id),
    }
}

/// A new person and their membership of one business.
#[derive(Debug, Clone)]
pub struct NewStaff {
    pub team_id: Uuid,
    pub email: String,
    pub password_hash: String,
    pub display_name: Option<String>,
    pub role: String,
    pub is_disabled: bool,
    pub default_location_id: Option<Uuid>,
}
