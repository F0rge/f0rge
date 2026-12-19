//! Stock on hand and on order.

use actix_web::get;
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    extract::Query,
    reply::{Reply, ok},
    session::Staff,
};
use crate::{
    application::inventory,
    domain::{
        inventory::{InventoryLevel, InventorySkuResponse},
        permissions::Require,
    },
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(list_inventory).service(list_inventory_levels);
}

input! {
    #[derive(Debug)]
    pub struct LevelsQuery {
        pub sku_id: Option<Uuid> = None;
    }
}

#[utoipa::path(tag = "inventory", responses((status = 200, body = Vec<InventorySkuResponse>)))]
#[get("/api/v1/inventory")]
async fn list_inventory(staff: Staff) -> Reply {
    ok(staff
        .run(Require::STAFF, (), |tx, ()| inventory::list(tx))
        .await?)
}

#[utoipa::path(tag = "inventory", params(LevelsQuery), responses((status = 200, body = Vec<InventoryLevel>)))]
#[get("/api/v1/inventory/levels")]
async fn list_inventory_levels(staff: Staff, query: Query<LevelsQuery>) -> Reply {
    ok(staff
        .run(Require::STAFF, query, |tx, query| {
            inventory::list_levels(tx, query.sku_id)
        })
        .await?)
}
