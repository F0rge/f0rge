use super::Tx;
use crate::{
    domain::{
        audit::{AuditEventItem, AuditSource},
        error::Result,
        page::{Page, PageParams},
        permissions::{STOCK_COST_VIEW, USERS_MANAGE},
    },
    infrastructure::db::audit as queries,
};

/// All visible events, or one page. The record workspace uses the unpaged stream.
pub fn list_events(
    tx: &mut Tx<'_>,
    params: Option<&PageParams>,
    source: Option<AuditSource>,
) -> Result<Page<AuditEventItem>> {
    let team = tx.team_id()?;
    let user = if tx.may(USERS_MANAGE) {
        None
    } else {
        Some(tx.user_id()?)
    };
    let show_cost = tx.may(STOCK_COST_VIEW);
    queries::list_events(tx, team, user, source, show_cost, params)
}
