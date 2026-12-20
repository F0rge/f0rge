//! What a release may do to the database it finds, decided from the two version tables.
//!
//! Python's `app/commands/release_migrate.py`, and the handoff from Alembic to Diesel that
//! `db/README.md` describes.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{
    error::{Error, Result},
    identity::hex,
};

/// The last Alembic revision. The baseline migration creates the schema it left.
pub const ALEMBIC_HEAD: &str = "153_home_page";
/// The Diesel migration that stands for everything up to `ALEMBIC_HEAD`.
pub const BASELINE: &str = "00000000000000";
/// Only a database with this prefix may be bootstrapped as a test database.
pub const TEST_DATABASE_PREFIX: &str = "firstout_cd_test_";

/// A release that must not happen. Its text is printed, so it never holds a credential.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct Refused(pub &'static str);

pub fn refuse(reason: &'static str) -> Error {
    Error::internal(Refused(reason))
}

/// The reviewed migrations, `db/release_policy.json`: a new or edited migration releases only
/// after its entry was reviewed.
#[derive(Debug, Clone, Deserialize)]
pub struct Policy {
    schema_version: u32,
    pub target_revision: String,
    revisions: BTreeMap<String, Reviewed>,
    /// SHA-256 of the file itself, kept in every receipt.
    #[serde(skip)]
    pub sha256: String,
}

#[derive(Debug, Clone, Deserialize)]
struct Reviewed {
    /// Of the migration's `up.sql`.
    sha256: String,
    /// Whether a release may run it without an operator.
    automatic: bool,
}

impl Policy {
    /// `image` holds the versions compiled into this program.
    pub fn read(text: &str, image: &[String]) -> Result<Self> {
        let mut policy: Self = serde_json::from_str(text).map_err(Error::internal)?;
        policy.sha256 = hex(&Sha256::digest(text));
        let reviewed = policy.revisions.keys();
        if policy.schema_version != 1 || reviewed.clone().last() != Some(&policy.target_revision) {
            return Err(refuse(
                "Migration policy must match the single image schema head",
            ));
        }
        if !reviewed.eq(image) {
            return Err(unreviewed());
        }
        Ok(policy)
    }

    /// Whether this is the text that was reviewed for `version`. The SQL is compiled in, so
    /// the test suite asks this, not the running program.
    pub fn check_source(&self, version: &str, sql: &str) -> Result<()> {
        match self.revisions.get(version) {
            Some(entry) if entry.sha256 == hex(&Sha256::digest(sql)) => Ok(()),
            _ => Err(unreviewed()),
        }
    }

    fn versions(&self) -> Vec<String> {
        self.revisions.keys().cloned().collect()
    }
}

fn unreviewed() -> Error {
    refuse("Unreviewed or modified migration in the image")
}

/// What the database says about itself.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Recorded {
    /// Versions in Diesel's table, sorted. Empty without the table.
    pub applied: Vec<String>,
    /// Rows of `alembic_version`, or `None` without the table.
    pub alembic: Option<Vec<String>>,
    /// Whether there is any table besides those two.
    pub has_tables: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// A deployed database: never created here, and only approved migrations run.
    Release,
    /// Fill an empty database whose name marks it as a test database.
    BootstrapTestDatabase,
    /// The schema alone, for a new local database and the image check. Never a handoff.
    SchemaOnly,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// Record the baseline as applied: Alembic already built that schema.
    pub adopt: bool,
    /// Versions to run, in order.
    pub pending: Vec<String>,
    /// The revision the database is at, for the receipt.
    pub from: Option<String>,
}

pub fn plan(policy: &Policy, found: &Recorded, database: &str, mode: Mode) -> Result<Plan> {
    let is_empty = found.applied.is_empty() && found.alembic.is_none() && !found.has_tables;
    if mode == Mode::BootstrapTestDatabase {
        if !is_empty || !database.starts_with(TEST_DATABASE_PREFIX) {
            return Err(refuse(
                "Test bootstrap requires an empty firstout_cd_test_ database",
            ));
        }
        return Ok(Plan::everything(policy));
    }
    if is_empty {
        return match mode {
            Mode::SchemaOnly => Ok(Plan::everything(policy)),
            _ => Err(refuse(
                "Uninitialized database: production bootstrap is never automatic",
            )),
        };
    }
    let adopt = found.applied.is_empty();
    if adopt {
        check_alembic_head(found)?;
        if mode == Mode::SchemaOnly {
            return Err(refuse(
                "Only a full release does the handoff: it also protects the version table",
            ));
        }
    } else {
        check_diesel_history(policy, found)?;
    }
    let from = found
        .applied
        .last()
        .cloned()
        .or_else(|| Some(ALEMBIC_HEAD.to_owned()));
    let mut pending = policy.versions();
    let is_done =
        |version: &String| found.applied.contains(version) || (adopt && version == BASELINE);
    pending.retain(|version| !is_done(version));
    let approved = |version: &String| policy.revisions[version].automatic;
    if mode == Mode::Release && !pending.iter().all(approved) {
        return Err(refuse(
            "Pending migration is not approved for automatic deployment",
        ));
    }
    Ok(Plan {
        adopt,
        pending,
        from,
    })
}

impl Plan {
    fn everything(policy: &Policy) -> Self {
        Self {
            adopt: false,
            pending: policy.versions(),
            from: None,
        }
    }
}

/// Diesel has recorded nothing: only a database at exactly the last Alembic revision is
/// handed over.
fn check_alembic_head(found: &Recorded) -> Result<()> {
    let Some(revisions) = &found.alembic else {
        return Err(refuse(
            "Unknown database: it has tables but no recorded schema version",
        ));
    };
    let [revision] = revisions.as_slice() else {
        return Err(refuse(if revisions.is_empty() {
            "Database has no recorded Alembic revision"
        } else {
            "Multiple database schema heads are unsupported"
        }));
    };
    if revision != ALEMBIC_HEAD {
        return Err(if number(revision) < number(ALEMBIC_HEAD) {
            refuse(
                "Database is behind the last Alembic revision; release the last Python commit first",
            )
        } else {
            refuse("Database revision is not an ancestor of this image")
        });
    }
    if !found.has_tables {
        return Err(refuse("Database has a recorded revision but no tables"));
    }
    Ok(())
}

/// Alembic revisions start with their number, `152_repeating_invoice_end`. One without a
/// number is unknown, and counts as ahead.
fn number(revision: &str) -> u32 {
    revision
        .split('_')
        .next()
        .and_then(|digits| digits.parse().ok())
        .unwrap_or(u32::MAX)
}

fn check_diesel_history(policy: &Policy, found: &Recorded) -> Result<()> {
    let known = |version: &String| policy.revisions.contains_key(version);
    if !found.applied.iter().all(known) || !found.applied.iter().any(|done| done == BASELINE) {
        return Err(refuse("Database revision is not an ancestor of this image"));
    }
    let handed_over = |revisions: &Vec<String>| *revisions == [ALEMBIC_HEAD];
    if !found.alembic.as_ref().is_none_or(handed_over) {
        return Err(refuse("Alembic changed this database after the handoff"));
    }
    Ok(())
}

/// Proof that the release step of one commit finished. One row per source commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Receipt {
    pub schema_revision: String,
    pub policy_sha256: String,
}

impl Receipt {
    pub fn of(policy: &Policy) -> Self {
        Self {
            schema_revision: policy.target_revision.clone(),
            policy_sha256: policy.sha256.clone(),
        }
    }
}

/// The full commit an image was built from.
pub fn is_source_commit(text: &str) -> bool {
    text.len() == 40
        && text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// What `GET /ready` answers. The names are those the deployment has always read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Readiness {
    pub status: &'static str,
    pub source_commit: String,
    pub schema_revision: String,
    pub image_schema_revision: String,
    pub receipt_schema_revision: String,
    pub policy_sha256: String,
    pub migration_receipt: bool,
}

/// `None` when this image must not serve. A newer schema is fine: an image that is kept for
/// recovery stays ready after a later, additive migration.
pub fn readiness(
    policy: &Policy,
    source_commit: &str,
    applied: &[String],
    receipt: Option<Receipt>,
) -> Option<Readiness> {
    let complete = policy
        .revisions
        .keys()
        .all(|version| applied.contains(version));
    let receipt = receipt.filter(|receipt| *receipt == Receipt::of(policy))?;
    complete.then_some(Readiness {
        status: "ok",
        source_commit: source_commit.to_owned(),
        schema_revision: applied.last()?.clone(),
        image_schema_revision: policy.target_revision.clone(),
        receipt_schema_revision: receipt.schema_revision,
        policy_sha256: receipt.policy_sha256,
        migration_receipt: true,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const LATER: &str = "20270101000000";
    const LAST: &str = "20270201000000";

    fn policy(later_is_automatic: bool) -> Policy {
        let text = json!({"schema_version": 1, "target_revision": LAST, "revisions": {
            BASELINE: {"sha256": "", "automatic": false},
            LATER: {"sha256": "", "automatic": later_is_automatic},
            LAST: {"sha256": "", "automatic": true},
        }});
        Policy::read(
            &text.to_string(),
            &[BASELINE, LATER, LAST].map(str::to_owned),
        )
        .unwrap()
    }

    fn found(applied: &[&str], alembic: Option<&[&str]>, has_tables: bool) -> Recorded {
        let owned = |list: &[&str]| list.iter().map(|item| (*item).to_owned()).collect();
        Recorded {
            applied: owned(applied),
            alembic: alembic.map(owned),
            has_tables,
        }
    }

    /// The table of `db/README.md`, row by row.
    #[test]
    fn every_state_of_the_version_tables_has_one_answer() {
        let head: Option<&[&str]> = Some(&[ALEMBIC_HEAD]);
        let refusals: [(Recorded, &str); 12] = [
            (found(&[], None, false), "Uninitialized"),
            (found(&[], None, true), "no recorded schema version"),
            (found(&[], Some(&[]), true), "no recorded Alembic"),
            (found(&[], Some(&[ALEMBIC_HEAD, "x"]), true), "Multiple"),
            (
                found(&[], Some(&["152_repeating_invoice_end"]), true),
                "is behind",
            ),
            (found(&[], Some(&["154_later"]), true), "not an ancestor"),
            (
                found(&[], Some(&["unrecognized_revision"]), true),
                "not an ancestor",
            ),
            (found(&[], head, false), "no tables"),
            (
                found(&[BASELINE], Some(&["154_later"]), true),
                "after the handoff",
            ),
            (found(&[BASELINE], Some(&[]), true), "after the handoff"),
            (
                found(&[BASELINE, "29990101000000"], head, true),
                "not an ancestor",
            ),
            (found(&[LATER], head, true), "not an ancestor"),
        ];
        for (state, reason) in refusals {
            let refused = plan(&policy(true), &state, "firstout", Mode::Release).unwrap_err();
            assert!(refused.to_string().contains(reason), "{state:?}: {refused}");
        }

        let adopted = plan(
            &policy(true),
            &found(&[], head, true),
            "firstout",
            Mode::Release,
        );
        let expected = Plan {
            adopt: true,
            pending: vec![LATER.into(), LAST.into()],
            from: Some(ALEMBIC_HEAD.into()),
        };
        assert_eq!(adopted.unwrap(), expected);
        for alembic in [head, None] {
            let state = found(&[BASELINE, LATER], alembic, true);
            let next = plan(&policy(true), &state, "firstout", Mode::Release).unwrap();
            assert_eq!((next.adopt, next.pending), (false, vec![LAST.to_owned()]));
            assert_eq!(next.from.as_deref(), Some(LATER));
        }
    }

    #[test]
    fn an_unapproved_migration_waits_for_an_operator() {
        let state = found(&[BASELINE], None, true);
        let refused = plan(&policy(false), &state, "firstout", Mode::Release).unwrap_err();
        assert!(refused.to_string().contains("not approved"));
        assert!(plan(&policy(false), &state, "firstout", Mode::SchemaOnly).is_ok());
    }

    #[test]
    fn only_an_empty_database_is_created() {
        let (empty, full) = (found(&[], None, false), found(&[], None, true));
        let all = plan(&policy(false), &empty, "f0rge", Mode::SchemaOnly).unwrap();
        assert_eq!((all.pending.len(), all.from), (3, None));
        assert!(plan(&policy(true), &full, "f0rge", Mode::SchemaOnly).is_err());
        // Nor does that mode take over from Alembic: it could not protect the version table.
        let left_by_alembic = found(&[], Some(&[ALEMBIC_HEAD]), true);
        let refused = plan(&policy(true), &left_by_alembic, "f0rge", Mode::SchemaOnly);
        assert!(refused.unwrap_err().to_string().contains("handoff"));
        let bootstrap = |state, name| plan(&policy(true), state, name, Mode::BootstrapTestDatabase);
        assert_eq!(
            bootstrap(&empty, "firstout_cd_test_1")
                .unwrap()
                .pending
                .len(),
            3
        );
        assert!(bootstrap(&empty, "firstout").is_err());
        assert!(bootstrap(&full, "firstout_cd_test_1").is_err());
    }

    #[test]
    fn readiness_needs_every_migration_and_this_commits_receipt() {
        let policy = policy(true);
        let versions = |list: &[&str]| found(list, None, true).applied;
        let (all, future) = (
            versions(&[BASELINE, LATER, LAST]),
            "29990101000000".to_owned(),
        );
        let receipt = Some(Receipt::of(&policy));
        let ready = readiness(&policy, "c", &all, receipt.clone()).unwrap();
        assert_eq!(ready.schema_revision, LAST);
        let newer = [all.clone(), vec![future.clone()]].concat();
        let ready = readiness(&policy, "c", &newer, receipt.clone()).unwrap();
        assert_eq!(
            (ready.schema_revision, ready.image_schema_revision),
            (future, LAST.into())
        );

        assert!(readiness(&policy, "c", &all, None).is_none());
        assert!(readiness(&policy, "c", &versions(&[BASELINE, LAST]), receipt).is_none());
        for wrong in [
            Receipt {
                policy_sha256: "0".repeat(64),
                ..Receipt::of(&policy)
            },
            Receipt {
                schema_revision: LATER.into(),
                ..Receipt::of(&policy)
            },
        ] {
            assert!(readiness(&policy, "c", &all, Some(wrong)).is_none());
        }
    }

    #[test]
    fn a_source_commit_is_a_full_lowercase_sha() {
        assert!(is_source_commit(&"a".repeat(40)));
        for wrong in [
            "",
            "main",
            &"A".repeat(40),
            &"a".repeat(39),
            &format!("{}\n", "a".repeat(40)),
        ] {
            assert!(!is_source_commit(wrong), "{wrong}");
        }
    }
}
