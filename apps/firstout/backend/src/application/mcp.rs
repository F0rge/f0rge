//! MCP tool admission and transaction boundaries.

use std::sync::Arc;

use serde_json::{Value, json};
use uuid::Uuid;

use super::{mcp_domains, mcp_operations, mcp_tokens, staff_access};
use crate::{
    domain::{
        error::{Error, Kind, Result},
        identity::McpActor,
        mcp_catalogue::{Action, Catalogue},
        mcp_operations::route_arguments,
        mcp_route::{Route, RouteOutcome, UNAVAILABLE},
        mcp_tokens::{Credential, Token},
        permissions::STOCK_COST_VIEW,
    },
    infrastructure::db::{Tx, directory},
};

pub struct Access {
    pub credential: Credential,
    pub identity: (String, String),
}

impl Access {
    fn enter(&self, tx: &mut Tx<'_>) -> Result<(Token, McpActor)> {
        let token = mcp_tokens::authenticate(tx, &self.credential, &self.identity)?
            .ok_or_else(|| Error::unauthorized("This MCP token is no longer active"))?;
        let actor = McpActor::new(token.user_id, &self.identity.1, token.team_id)
            .ok_or_else(|| Error::unauthorized("This staff account is no longer active"))?;
        Ok((token, actor))
    }

    pub fn list(
        &self,
        tx: &mut Tx<'_>,
        catalogue: &Catalogue,
        query: &str,
        tab: &str,
        offset: usize,
    ) -> Result<Value> {
        let (token, actor) = self.enter(tx)?;
        let staff = staff_access::enter(tx, &staff_access::Credential::Mcp(actor))?;
        let result = catalogue.search(
            query,
            tab,
            offset,
            &staff.permissions,
            tx.config().mcp_writes_enabled,
        );
        mcp_tokens::record(tx, &token, "actions_found", "mcp", "success", None, None)?;
        Ok(result)
    }

    pub fn index(&self, tx: &mut Tx<'_>, catalogue: &Catalogue) -> Result<String> {
        let (token, actor) = self.enter(tx)?;
        let staff = staff_access::enter(tx, &staff_access::Credential::Mcp(actor))?;
        mcp_tokens::record(tx, &token, "actions_found", "mcp", "success", None, None)?;
        Ok(catalogue.index(&staff.permissions, tx.config().mcp_writes_enabled))
    }

    pub fn search_catalogue(
        &self,
        tx: &mut Tx<'_>,
        query: &str,
        limit: i64,
        with_cost: bool,
    ) -> Result<ToolAnswer> {
        let (token, actor) = self.enter(tx)?;
        let staff = staff_access::enter(tx, &staff_access::Credential::Mcp(actor))?;
        if with_cost && !staff.permissions.contains(STOCK_COST_VIEW) {
            mcp_tokens::record(
                tx,
                &token,
                "catalogue_searched",
                "mcp",
                "denied",
                None,
                None,
            )?;
            return Ok(ToolAnswer::Rejected(
                "Unit costs require the stock cost viewing permission".into(),
            ));
        }
        let result = mcp_domains::catalogue_search(tx, query, limit, 0, Some(with_cost))?;
        mcp_tokens::record(
            tx,
            &token,
            "catalogue_searched",
            "mcp",
            "success",
            None,
            None,
        )?;
        Ok(ToolAnswer::Completed(result))
    }

    pub fn execute(
        &self,
        tx: &mut Tx<'_>,
        catalogue: &Catalogue,
        name: &str,
        arguments: Value,
        id: Option<Uuid>,
    ) -> Result<ToolAnswer> {
        let (token, actor) = self.enter(tx)?;
        if id.is_some() {
            directory::lock_team_shared(tx, token.team_id)?;
        }
        let staff = staff_access::enter(tx, &staff_access::Credential::Mcp(actor.clone()))?;
        let event = if id.is_some() {
            "write_requested"
        } else {
            "action_read"
        };
        let action = catalogue.get(name);
        let audit_name = action.as_ref().map(|action| action.name.as_str());
        let reject = |tx: &mut Tx<'_>, audit, reason: String| {
            mcp_tokens::record(tx, &token, event, "mcp", audit, audit_name, None)?;
            Ok(ToolAnswer::Rejected(reason))
        };
        let Some(action) = &action else {
            return reject(tx, "denied", UNAVAILABLE.into());
        };
        if !action.permitted(&staff.permissions) {
            return reject(tx, "denied", UNAVAILABLE.into());
        }
        if id.is_some() && !tx.config().mcp_writes_enabled {
            return reject(tx, "denied", "MCP writes are paused".into());
        }
        if id.is_some() != action.writes {
            return reject(
                tx,
                "failed",
                "Use the runner matching the action's effect".into(),
            );
        }
        let parsed = match action.validate(&arguments) {
            Ok(parsed) => parsed,
            Err(reason) => return reject(tx, "failed", reason),
        };
        enum Decision {
            Invoke,
            Completed(Value),
        }
        let outcome = tx.savepoint(|tx| {
            if let Some(route) = &action.route {
                if let Some(id) = id {
                    let stored = route_arguments(&parsed, &route.path_fields);
                    if let Some(receipt) =
                        mcp_operations::begin_route(tx, &token, id, name, stored)?
                    {
                        return Ok(Decision::Completed(receipt));
                    }
                }
                return Ok(Decision::Invoke);
            }

            let result = if let Some(id) = id {
                mcp_operations::execute(tx, &token, id, name, parsed.clone(), |tx, parsed| {
                    mcp_domains::write(tx, &token, name, parsed)
                })?
            } else {
                let result = if name == "operations_lookup" {
                    let id = mcp_domains::uuid(&parsed, "request_id")?;
                    mcp_operations::lookup(tx, &token, id, |name| {
                        catalogue
                            .get(name)
                            .is_some_and(|action| action.permitted(&staff.permissions))
                    })?
                } else {
                    mcp_domains::read(tx, &token, name, &parsed)?
                };
                mcp_tokens::record(tx, &token, event, "mcp", "success", Some(name), None)?;
                result
            };
            Ok(Decision::Completed(result))
        });
        match outcome {
            Ok(Decision::Completed(result)) => Ok(ToolAnswer::Completed(result)),
            Ok(Decision::Invoke) => Ok(ToolAnswer::Invoke(Box::new(Invocation {
                actor,
                token,
                action: action.clone(),
                parsed,
                body: arguments.get("body").cloned(),
                id,
            }))),
            Err(Error::Refused(error)) => reject(
                tx,
                if error.kind == Kind::Forbidden {
                    "denied"
                } else {
                    "failed"
                },
                error
                    .detail
                    .as_str()
                    .map_or_else(|| error.detail.to_string(), str::to_owned),
            ),
            Err(error) => Err(error),
        }
    }
}

pub enum ToolAnswer {
    Completed(Value),
    Rejected(String),
    Invoke(Box<Invocation>),
}

pub struct Invocation {
    pub actor: McpActor,
    pub token: Token,
    pub action: Arc<Action>,
    pub parsed: Value,
    pub body: Option<Value>,
    pub id: Option<Uuid>,
}

impl Invocation {
    pub fn route(&self) -> Result<&Route> {
        self.action
            .route
            .as_ref()
            .ok_or_else(|| Error::internal("MCP invocation has no API route"))
    }

    pub fn finish(&self, tx: &mut Tx<'_>, outcome: RouteOutcome) -> Result<ToolAnswer> {
        let receipt = if let Some(id) = self.id {
            Some(mcp_operations::finish_route(tx, &self.token, id, &outcome)?)
        } else {
            mcp_tokens::record(
                tx,
                &self.token,
                "action_read",
                "mcp",
                outcome.audit,
                Some(&self.action.name),
                None,
            )?;
            None
        };
        if let Some(error) = outcome.error {
            return Ok(ToolAnswer::Rejected(error));
        }
        match receipt {
            None => Ok(ToolAnswer::Completed(
                outcome.result.unwrap_or_else(|| json!({})),
            )),
            Some(mut receipt) => {
                if let Some(response) = outcome.result {
                    receipt["response"] = response;
                } else {
                    receipt["response_note"] =
                        json!("The response was too large to return. Read the record.");
                }
                Ok(ToolAnswer::Completed(receipt))
            }
        }
    }
}
