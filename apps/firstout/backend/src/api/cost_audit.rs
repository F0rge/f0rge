//! The history of a SKU's unit cost, and correcting it.

use actix_web::{get, patch};
use rust_decimal::Decimal;
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    extract::{Json, Path, Query},
    reply::{Reply, ok},
    session::Staff,
};
use crate::{
    application::cost_audit,
    domain::{cost_audit::UnitCostAuditResponse, permissions::Require},
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(list_cost_audit).service(correct_unit_cost);
}

input! {
    #[derive(Debug)]
    pub struct CostAuditQuery {
        pub location_id: Option<Uuid> = None;
    }
}

input! {
    #[derive(Debug)]
    pub struct UnitCostCorrectionRequest {
        pub location_id: Uuid;
        pub unit_cost_zar: Decimal;
    }
}

#[utoipa::path(tag = "cost-audit", params(CostAuditQuery), responses((status = 200, body = Vec<UnitCostAuditResponse>)))]
#[get("/api/v1/skus/{sku_id}/cost-audit")]
async fn list_cost_audit(staff: Staff, sku_id: Path<Uuid>, query: Query<CostAuditQuery>) -> Reply {
    ok(staff
        .run(
            Require::COST_AUDIT_VIEW,
            (sku_id, query),
            |tx, (sku_id, query)| cost_audit::list_for_sku(tx, sku_id, query.location_id),
        )
        .await?)
}

#[utoipa::path(tag = "cost-audit", responses((status = 200, body = UnitCostAuditResponse)))]
#[patch("/api/v1/skus/{sku_id}/unit-cost")]
async fn correct_unit_cost(
    staff: Staff,
    sku_id: Path<Uuid>,
    data: Json<UnitCostCorrectionRequest>,
) -> Reply {
    ok(staff
        .run(Require::OWNER, (sku_id, data), |tx, (sku_id, data)| {
            cost_audit::correct_unit_cost(tx, sku_id, data.location_id, data.unit_cost_zar)
        })
        .await?)
}
