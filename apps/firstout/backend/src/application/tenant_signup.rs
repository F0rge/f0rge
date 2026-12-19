//! Opening a business from a verified Clerk account.

use uuid::Uuid;

use super::{
    accounts, numbering, organisations,
    ports::{IdentityProvider, NewOrganisation},
    roles,
};
use crate::{
    config::Config,
    domain::{
        accounts::CATEGORY_MAPS,
        catalogue_lists::DEFAULT_MATERIALS,
        clerk_profile::{display_name, verified_primary_email},
        customers::WALK_IN_CUSTOMER_NAME,
        error::{Error, Result},
        identity::ClerkSession,
        locations::{LocationType, floor_bin},
        permissions::SLUG_OWNER,
        shop_categories::default_section,
        tenant_signup::{
            MAX_BUSINESSES, MAX_MEMBERS, NO_PASSWORD, Organisation, SignupAttempt, SignupIntent,
        },
        users::{Membership, Team, User},
    },
    infrastructure::db::{
        Tx, catalogue_lists, directory, locations, portal, team_settings,
        tenant_signup::{self as rows, NewClerkUser},
    },
    state::AppState,
};

/// Whether the deployment has working organisations at all.
fn has_organisations(config: &Config) -> bool {
    config.is_enforced() && config.clerk_enabled
}

pub fn is_open(config: &Config) -> bool {
    config.tenant_signup_enabled && has_organisations(config)
}

/// Every business shares one address: the session decides which one opens.
pub fn organisation_url(config: &Config) -> String {
    format!("{}/", config.app_url())
}

pub fn require_open(config: &Config) -> Result<()> {
    if !is_open(config) {
        return Err(Error::validation("Organisation signup is not enabled"));
    }
    if !config.billing_disabled {
        return Err(Error::validation("Paid signup is not supported"));
    }
    Ok(())
}

/// Who a Clerk account is, and the businesses it may enter.
pub struct Account {
    pub email: String,
    pub display_name: String,
    pub organisations: Vec<Organisation>,
}

/// Also joins the businesses whose invitation the person accepted at Clerk.
pub fn account(state: &AppState, session: &ClerkSession) -> Result<Account> {
    if !has_organisations(state.config()) {
        return Err(Error::validation("Organisation access is not enabled"));
    }
    let profile = state.ports().identity.user(&session.user_id)?;
    let email = verified_primary_email(&profile)?;
    organisations::accept_invitations(state, &session.user_id, &profile)?;
    let organisations = state.tx(None, |tx| {
        let Some(user) = directory::user_by_clerk_subject(tx, &session.user_id)? else {
            return Ok(Vec::new());
        };
        refuse_disabled(&user)?;
        let entries = directory::active_memberships(tx, user.id)?;
        let organisation = |(member, team): (Membership, Team)| Organisation {
            role: member.role_of(&user).to_owned(),
            team,
        };
        Ok(entries.into_iter().map(organisation).collect())
    })?;
    Ok(Account {
        email,
        display_name: display_name(&profile),
        organisations,
    })
}

fn refuse_disabled(user: &User) -> Result<()> {
    if user.is_disabled {
        return Err(Error::unauthorized("Account is disabled"));
    }
    Ok(())
}

/// Opens the business, or answers for the one an earlier try of the same request opened.
///
/// Three transactions, each safe to repeat: reserve the address, create the organisation at
/// Clerk, fill the business. Clerk is asked while the attempt is locked, so two tries cannot
/// create two organisations, and its answer is kept before anything else can fail.
pub fn create(
    state: &AppState,
    session: &ClerkSession,
    intent: &SignupIntent,
) -> Result<Organisation> {
    require_open(state.config())?;
    let clerk = state.ports().identity.as_ref();
    let subject = &session.user_id;
    let profile = clerk.user(subject)?;
    let email = verified_primary_email(&profile)?;
    let person = Person {
        subject,
        email: &email,
        display_name: display_name(&profile),
    };
    let attempt = state.tx(None, |tx| {
        known_user(tx, &person)?;
        reserve(tx, subject, intent)
    })?;
    if attempt.result_team_id.is_none() {
        state.tx(None, |tx| {
            create_at_clerk(tx, clerk, attempt.id, subject, intent)
        })?;
    }
    let team = state.tx(None, |tx| fill(tx, attempt.id, &person, intent))?;
    Ok(Organisation {
        team,
        role: SLUG_OWNER.into(),
    })
}

struct Person<'a> {
    subject: &'a str,
    email: &'a str,
    display_name: String,
}

/// The person's staff account. An account is never adopted because its address matches.
fn known_user(tx: &mut Tx<'_>, person: &Person<'_>) -> Result<Option<User>> {
    if let Some(user) = directory::user_by_clerk_subject(tx, person.subject)? {
        refuse_disabled(&user)?;
        return Ok(Some(user));
    }
    if rows::email_is_known(tx, person.email)? {
        return Err(Error::conflict(
            "This email has an existing staff account. Sign in with your existing login; \
             an administrator must link it explicitly.",
        ));
    }
    Ok(None)
}

fn reserve(tx: &mut Tx<'_>, subject: &str, intent: &SignupIntent) -> Result<SignupAttempt> {
    let digest = intent.digest();
    rows::lock_key(tx, &format!("tenant-signup:{subject}"))?;
    rows::lock_key(tx, &format!("tenant-signup-slug:{}", intent.slug))?;
    if let Some(attempt) = rows::lock_attempt_for_slug(tx, &intent.slug)? {
        if attempt.clerk_user_id != subject || attempt.payload_digest != digest {
            return Err(Error::conflict(
                "Business URL is reserved by another signup request",
            ));
        }
        return Ok(attempt);
    }
    if directory::team_by_slug(tx, &intent.slug)?.is_some() {
        return Err(Error::conflict("Business URL is already in use"));
    }
    if rows::count_attempts(tx, subject)? >= MAX_BUSINESSES {
        return Err(Error::validation(
            "You may create up to three organisations",
        ));
    }
    let now = tx.now();
    Ok(rows::insert_attempt(
        tx,
        subject,
        &intent.slug,
        &digest,
        now,
    )?)
}

fn create_at_clerk(
    tx: &mut Tx<'_>,
    clerk: &dyn IdentityProvider,
    attempt_id: Uuid,
    subject: &str,
    intent: &SignupIntent,
) -> Result<()> {
    let attempt = rows::lock_attempt(tx, attempt_id)?;
    if attempt.clerk_org_id.is_some_and(|id| !id.is_empty()) {
        return Ok(());
    }
    let id = clerk.ensure_organisation(&NewOrganisation {
        name: intent.name.clone(),
        slug: intent.slug.clone(),
        created_by: subject.to_owned(),
        operation_id: attempt_id.to_string(),
        max_members: MAX_MEMBERS,
    })?;
    let now = tx.now();
    Ok(rows::set_attempt_organisation(tx, attempt_id, &id, now)?)
}

/// Everything a new business starts with.
fn fill(
    tx: &mut Tx<'_>,
    attempt_id: Uuid,
    person: &Person<'_>,
    intent: &SignupIntent,
) -> Result<Team> {
    let attempt = rows::lock_attempt(tx, attempt_id)?;
    if let Some(team_id) = attempt.result_team_id {
        return directory::team_by_id(tx, team_id)?
            .ok_or_else(|| Error::internal("the business of a finished signup is gone"));
    }
    // One new staff account per person, also when they open two businesses at once.
    rows::lock_key(tx, &format!("clerk-user:{}", person.subject))?;
    let user = known_user(tx, person)?;
    let now = tx.now();
    let organisation = attempt.clerk_org_id.as_deref();
    let team = directory::insert_team(tx, &intent.name, &intent.slug, organisation, now)?;
    tx.enter_tenant(team.id)?;
    let location = locations::insert(tx, &intent.location_name, LocationType::Showroom, now)?;
    locations::insert_bin(tx, &floor_bin(location.id), now)?;
    let user_id = match user {
        Some(user) => user.id,
        None => {
            let user = NewClerkUser {
                team_id: team.id,
                email: person.email,
                clerk_user_id: person.subject,
                display_name: &person.display_name,
                role: SLUG_OWNER,
                password_hash: NO_PASSWORD,
                default_location_id: Some(location.id),
            };
            rows::insert_clerk_user(tx, &user, now)?
        }
    };
    let member = Membership {
        id: Uuid::new_v4(),
        user_id,
        team_id: team.id,
        role: SLUG_OWNER.into(),
        is_disabled: false,
        is_legacy_home: false,
        default_location_id: Some(location.id),
    };
    directory::insert_membership(tx, &member, "clerk", now)?;
    roles::seed(tx)?;
    let standard = team_settings::insert_default(tx, team.id, now)?;
    let mut settings = standard.clone();
    settings.legal_name = intent.legal_name.as_ref().unwrap_or(&intent.name).clone();
    settings.address.clone_from(&intent.address);
    settings.vat_number.clone_from(&intent.vat_number);
    settings.default_till_location_id = Some(location.id);
    team_settings::save(tx, &standard, &settings, now)?;
    accounts::seed_chart_if_empty(tx)?;
    accounts::ensure_category_chart(tx)?;
    accounts::ensure_bank_accounts(tx)?;
    for codes in &CATEGORY_MAPS {
        let section = default_section(codes.category);
        catalogue_lists::insert_category(tx, codes.category, None, section, now)?;
    }
    for (name, family) in DEFAULT_MATERIALS {
        catalogue_lists::insert_material(tx, name, family, now)?;
    }
    numbering::ensure_sequences(tx)?;
    portal::insert_named_customer_once(tx, WALK_IN_CUSTOMER_NAME, now)?;
    rows::set_attempt_result(tx, attempt_id, team.id, now)?;
    Ok(team)
}
