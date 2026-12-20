//! One receipt per token/request. Generated routes run between committed transactions.

use serde_json::{Value, json};
use uuid::Uuid;

use super::mcp_tokens;
use crate::{
    domain::{
        error::{Error, Found, Result},
        mcp_operations::Operation,
        mcp_route::RouteOutcome,
        mcp_tokens::Token,
    },
    infrastructure::db::{Tx, mcp_operations as operations},
};

const MISSING_RECEIPT: &str = "No operation found for this token and request ID";

pub fn lookup(
    tx: &mut Tx<'_>,
    token: &Token,
    request_id: Uuid,
    allowed: impl FnOnce(&str) -> bool,
) -> Result<Value> {
    let op = operations::by_request(tx, token, request_id)?
        .filter(|op| token.version == op.token_version)
        .found(MISSING_RECEIPT)?;
    if !allowed(&op.action_name) {
        return Err(Error::forbidden(
            "You no longer have permission for this action",
        ));
    }
    Ok(op.receipt())
}

fn replay(
    tx: &mut Tx<'_>,
    token: &Token,
    request_id: Uuid,
    name: &str,
    arguments: &Value,
) -> Result<Option<Value>> {
    let Some(op) = operations::by_request(tx, token, request_id)? else {
        return Ok(None);
    };
    if op.action_name != name || &op.arguments != arguments || op.token_version != token.version {
        return Err(Error::conflict(
            "This request ID was already used for a different change",
        ));
    }
    mcp_tokens::record(
        tx,
        token,
        "write_replayed",
        "mcp",
        "success",
        Some(name),
        Some(op.id),
    )?;
    Ok(Some(op.receipt()))
}

pub fn begin_route(
    tx: &mut Tx<'_>,
    token: &Token,
    request_id: Uuid,
    name: &str,
    arguments: Value,
) -> Result<Option<Value>> {
    if let Some(receipt) = replay(tx, token, request_id, name, &arguments)? {
        return Ok(Some(receipt));
    }
    let op = Operation {
        id: Uuid::new_v4(),
        request_id,
        token_version: token.version,
        action_name: name.to_owned(),
        arguments,
        result: Some(json!({"state": "started"})),
        completed_at: None,
    };
    let now = tx.now().and_utc();
    let inserted = tx.savepoint(|tx| Ok(operations::insert(tx, token, &op, now)?));
    if let Err(error) = inserted {
        if let Some(receipt) = replay(tx, token, request_id, name, &op.arguments)? {
            return Ok(Some(receipt));
        }
        return Err(error);
    }
    mcp_tokens::record(
        tx,
        token,
        "write_requested",
        "mcp",
        "started",
        Some(name),
        Some(op.id),
    )?;
    Ok(None)
}

pub fn finish_route(
    tx: &mut Tx<'_>,
    token: &Token,
    request_id: Uuid,
    outcome: &RouteOutcome,
) -> Result<Value> {
    let mut op = operations::by_request(tx, token, request_id)?.found(MISSING_RECEIPT)?;
    if let Some(receipt) = &outcome.receipt {
        op.result = Some(receipt.clone());
        op.completed_at = Some(tx.now().and_utc());
        operations::save_outcome(tx, token, &op)?;
    } else if let Some(status) = outcome.status {
        op.result =
            Some(json!({"state": "failed", "http_status": status, "message": outcome.error}));
        operations::save_outcome(tx, token, &op)?;
    }
    let result = if outcome.status.is_none() {
        "unknown"
    } else {
        outcome.audit
    };
    mcp_tokens::record(
        tx,
        token,
        "write_requested",
        "mcp",
        result,
        Some(&op.action_name),
        Some(op.id),
    )?;
    Ok(op.receipt())
}

pub fn execute(
    tx: &mut Tx<'_>,
    token: &Token,
    request_id: Uuid,
    name: &str,
    arguments: Value,
    run: impl FnOnce(&mut Tx<'_>, &Value) -> Result<Value>,
) -> Result<Value> {
    if let Some(receipt) = replay(tx, token, request_id, name, &arguments)? {
        return Ok(receipt);
    }
    let result = run(tx, &arguments)?;
    let now = tx.now().and_utc();
    let op = Operation {
        id: Uuid::new_v4(),
        request_id,
        token_version: token.version,
        action_name: name.to_owned(),
        arguments,
        result: Some(result),
        completed_at: Some(now),
    };
    operations::insert(tx, token, &op, now)?;
    mcp_tokens::record(
        tx,
        token,
        "write_requested",
        "mcp",
        "success",
        Some(name),
        Some(op.id),
    )?;
    Ok(op.receipt())
}
