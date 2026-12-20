use std::collections::BTreeMap;

use serde_json::{Value, json};
use uuid::Uuid;

use super::{
    Render,
    actions::{self, Edit, PatchDecoder},
    claim, load, record_tokens, require_access, sku_archive,
};
use crate::{
    application::permissions,
    domain::{
        canonical_json::payload_hash,
        error::{Error, Found, Result},
        record_workspace::*,
        text_enum::TextEnum,
    },
    infrastructure::db::{OnIntegrity, Tx, record_workspace as db},
};

/// A reviewed execution. Call `start`, each `apply`, and `finish` in separate
/// transactions. Recover a domain or constraint refusal in a new transaction via `fail`.
pub struct Execution {
    pub ids: Vec<Uuid>,
    resource: WorkspaceResource,
    action: WorkspaceAction,
    actor: Uuid,
    team: Uuid,
    request: Uuid,
    replayed: bool,
    patch: Fields,
    revisions: Revisions,
    dependencies: BTreeMap<String, String>,
    edit: Option<Edit>,
}

impl Execution {
    pub fn start(
        tx: &mut Tx<'_>,
        resource: WorkspaceResource,
        token: &str,
        request: Uuid,
        decode: PatchDecoder,
    ) -> Result<Self> {
        let actor = tx.user_id()?;
        let team = tx.team_id()?;
        let claims = record_tokens::read(tx, token, "preflight", resource.as_str(), actor)?;
        let action: String = claim(&claims, "action")?;
        let action = WorkspaceAction::parse(&action)
            .ok_or_else(|| Error::validation("This action is not supported for these records"))?;
        let raw_patch: Value = claim(&claims, "patch")?;
        // Python accepts null as an empty patch for non-editing actions. Keep its original
        // representation in the persisted request digest.
        let patch = raw_patch.as_object().cloned().unwrap_or_default();
        require_access(resource, Some(action), &patch, |key| tx.may(key))?;
        require_access(resource, None, &patch, |key| tx.may(key))?;
        let ids: Vec<Uuid> = claim(&claims, "ids")?;
        if ids.is_empty() {
            return Err(Error::validation("No eligible records were selected"));
        }
        let revisions: Revisions = claim(&claims, "revisions")?;
        let dependencies = if claims.contains_key("dependencies") {
            claim(&claims, "dependencies")?
        } else {
            BTreeMap::new()
        };
        let selection = ids
            .iter()
            .map(|id| {
                let revision = revisions.get(&id.to_string()).ok_or_else(|| {
                    Error::conflict(
                        "Selection expired or is invalid. Refresh the table and review again.",
                    )
                })?;
                Ok(json!({"id": id, "revision": revision}))
            })
            .collect::<Result<Vec<_>>>()?;
        let digest = payload_hash(
            &json!({"resource": resource, "action": action, "patch": raw_patch,
            "ids": ids, "revisions": revisions, "dependencies": dependencies}),
        );
        let edit = if action == WorkspaceAction::Edit {
            Some(actions::validate_patch(resource, patch.clone(), decode)?.1)
        } else {
            None
        };
        db::lock_team(tx, team)?;
        let batch = db::batch(tx, team, actor, request)?;
        let replayed = batch.is_some();
        if let Some(batch) = batch {
            if batch.payload_hash != digest || batch.resource != resource.as_str() {
                return Err(Error::conflict(
                    "This request ID was already used for different changes",
                ));
            }
        } else {
            let now = tx.now();
            db::insert_batch(
                tx,
                db::NewBatch {
                    team,
                    actor,
                    request,
                    resource: resource.as_str(),
                    action: action.as_str(),
                    digest: &digest,
                    selection: json!(selection),
                },
                now,
            )?;
        }
        Ok(Self {
            ids,
            resource,
            action,
            actor,
            team,
            request,
            replayed,
            patch,
            revisions,
            dependencies,
            edit,
        })
    }

    pub fn apply(
        &self,
        tx: &mut Tx<'_>,
        id: Uuid,
        render: &Render,
        record_label: &mut String,
    ) -> Result<()> {
        db::lock_team(tx, self.team)?;
        let mut outcomes = self.outcomes(tx)?;
        if already_done(&outcomes, id) {
            return Ok(());
        }

        db::lock_record(tx, self.team, self.resource, id)?
            .ok_or_else(|| Error::conflict("Record is no longer available"))?;
        let current = permissions::keys_for_user(tx, self.actor)?;
        let mut identity = tx.staff()?.clone();
        if identity.permissions != current {
            identity.permissions = current;
            tx.enter_staff(identity)?;
        }
        let mut rows = load(tx, self.resource, &[id], render)?;
        let row = rows.remove(&id).found("Record not found")?;
        *record_label = label(id, &row);
        let key = id.to_string();
        if self.revisions.get(&key) != Some(&revision(self.resource, &row)) {
            return Err(Error::conflict(
                "Record changed after review; refresh and review again",
            ));
        }
        if self.resource == WorkspaceResource::Skus {
            let impact = sku_archive::impact(tx, id, self.action == WorkspaceAction::Archive)?;
            if self.dependencies.get(&key) != Some(&impact.fingerprint) {
                return Err(Error::conflict(
                    "SKU stock, commitments or kit dependencies changed after review; refresh and review again",
                ));
            }
        }
        require_access(self.resource, Some(self.action), &self.patch, |key| {
            tx.may(key)
        })?;
        let reason = actions::eligibility(
            tx,
            self.resource,
            self.action,
            id,
            &row,
            self.ids.len(),
            &self.patch,
        )?;
        if let Some(reason) = reason {
            return Err(Error::conflict(reason));
        }

        // A proforma commits before it refreshes its response. Stage the outcome first
        // so that commit includes it. Every other mutation commits with this update when
        // the transaction returns successfully.
        outcomes.succeeded.push(id);
        self.save(tx, &outcomes)?;
        actions::apply(
            tx,
            self.resource,
            self.action,
            id,
            self.actor,
            self.edit.as_ref(),
        )
    }

    fn fail(&self, tx: &mut Tx<'_>, failure: db::Failure) -> Result<()> {
        db::lock_team(tx, self.team)?;
        let mut outcomes = self.outcomes(tx)?;
        // A different request can complete the record between the rollback and this
        // checkpoint. The committed batch is authoritative for either outcome.
        if record_failure(&mut outcomes, failure) {
            self.save(tx, &outcomes)?;
        }
        Ok(())
    }

    pub fn finish(&self, tx: &mut Tx<'_>) -> Result<WorkspaceExecuteResponse> {
        let result = self.outcomes(tx)?;
        Ok(WorkspaceExecuteResponse {
            request_id: self.request,
            replayed: self.replayed,
            succeeded: result.succeeded,
            failed: result
                .failed
                .into_iter()
                .map(|failure| WorkspaceBlocked {
                    id: failure.id,
                    label: failure.label,
                    reason: failure.reason,
                    warnings: Vec::new(),
                    dependencies: Vec::new(),
                })
                .collect(),
        })
    }

    fn outcomes(&self, tx: &mut Tx<'_>) -> Result<db::Outcomes> {
        let batch = db::batch(tx, self.team, self.actor, self.request)?
            .found("Record workspace batch not found")?;
        serde_json::from_value(batch.result).map_err(Error::internal)
    }

    fn save(&self, tx: &mut Tx<'_>, outcomes: &db::Outcomes) -> Result<()> {
        let now = tx.now();
        db::save_batch(tx, self.team, self.actor, self.request, outcomes, now)?;
        Ok(())
    }
}

fn already_done(outcomes: &db::Outcomes, id: Uuid) -> bool {
    outcomes.succeeded.contains(&id) || outcomes.failed.iter().any(|failed| failed.id == id)
}

fn record_failure(outcomes: &mut db::Outcomes, failure: db::Failure) -> bool {
    if already_done(outcomes, failure.id) {
        return false;
    }
    outcomes.failed.push(failure);
    true
}

pub struct FailedRecord {
    pub id: Uuid,
    pub label: String,
    pub error: Error,
}

impl Execution {
    pub fn recover(&self, tx: &mut Tx<'_>, failure: FailedRecord) -> Result<()> {
        let refusal = Err::<(), _>(failure.error)
            .on_integrity(|| {
                Error::conflict("Record is linked to other data or violates a constraint")
            })
            .err()
            .ok_or_else(|| Error::internal("Workspace recovery requires a refusal"))?;
        let reason = match refusal {
            Error::Refused(refusal) => match refusal.detail {
                Value::String(detail) => detail,
                detail => detail.to_string(),
            },
            error => return Err(error),
        };
        self.fail(
            tx,
            db::Failure {
                id: failure.id,
                label: failure.label,
                reason,
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_postcommit_response_failure_preserves_durable_success() {
        let id = Uuid::from_u128(1);
        // The successful mutation and outcome are committed together before recovery.
        let mut committed: db::Outcomes = serde_json::from_value(json!({
            "succeeded": [id], "failed": [],
        }))
        .unwrap();
        assert!(!record_failure(
            &mut committed,
            db::Failure {
                id,
                label: "Synthetic customer".into(),
                reason: "Response reload failed after commit".into(),
            }
        ));
        assert_eq!(committed.succeeded, [id]);
        assert!(committed.failed.is_empty());
        assert!(already_done(&committed, id));
    }
}
