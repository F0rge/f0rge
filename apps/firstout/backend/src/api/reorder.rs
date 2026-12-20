//! The reorder table and its multi-supplier purchase order action.

use std::collections::HashMap;

use actix_web::{get, post};
use serde_json::Value;
use utoipa::openapi::{
    ObjectBuilder,
    schema::{AdditionalProperties, Type},
};
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    extract::Json,
    input::{Fault, FromInput, Reader, SchemaRef, SpelledDecimal, digits, gt, min_length},
    reply::{Reply, created, ok},
    session::Staff,
};
use crate::{
    application::reorder,
    domain::{
        permissions::Require,
        reorder::{FactoryAmount, ReorderDraftPoResponse, ReorderItemResponse},
    },
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(list_reorder).service(create_reorder_draft_po);
}

input! {
    #[derive(Debug)]
    pub struct ReorderFactoryUnitAmount {
        pub supplier_id: Uuid;
        pub amount: SpelledDecimal, [digits(18, 4), gt(0)];
    }
}

#[derive(Debug, Default)]
pub struct FactoryAmountMap(HashMap<Uuid, FactoryAmount>);

impl FromInput for FactoryAmountMap {
    type Inner = Self;

    fn schema_ref() -> SchemaRef {
        ObjectBuilder::new()
            .schema_type(Type::Object)
            .additional_properties(Some(AdditionalProperties::RefOr(
                ReorderFactoryUnitAmount::schema_ref(),
            )))
            .into()
    }

    fn collect_schemas(schemas: &mut Vec<(String, SchemaRef)>) {
        ReorderFactoryUnitAmount::collect_schemas(schemas);
    }

    fn read(
        value: &Value,
        reader: &mut Reader,
        rule: &dyn Fn(Self) -> Result<Self, Fault>,
    ) -> Option<Self> {
        let Some(object) = value.as_object() else {
            reader.refuse(
                value,
                Fault::new("dict_type", "Input should be a valid dictionary"),
            );
            return None;
        };
        let mut map = HashMap::new();
        for (key, value) in object {
            reader.within(key.as_str(), |reader| {
                let id = reader.within("[key]", |reader| {
                    Uuid::read(&Value::String(key.clone()), reader, &Ok)
                });
                let amount = ReorderFactoryUnitAmount::read(value, reader, &Ok);
                if let (Some(id), Some(amount)) = (id, amount) {
                    map.insert(
                        id,
                        FactoryAmount {
                            supplier_id: amount.supplier_id,
                            amount: amount.amount.value,
                            spelling: amount.amount.text,
                        },
                    );
                }
            });
        }
        rule(Self(map))
            .map_err(|fault| reader.refuse(value, fault))
            .ok()
    }
}

input! {
    #[derive(Debug)]
    pub struct ReorderDraftPoCreate {
        pub sku_ids: Vec<Uuid>, [min_length(1)];
        pub factory_unit_amounts: FactoryAmountMap = FactoryAmountMap::default() => factory;
    }
}

#[utoipa::path(tag = "reorder", responses((status = 200, body = Vec<ReorderItemResponse>)))]
#[get("/api/v1/reorder")]
async fn list_reorder(staff: Staff) -> Reply {
    ok(staff
        .run(Require::STAFF, (), |tx, ()| reorder::list(tx))
        .await?)
}

#[utoipa::path(tag = "reorder", responses((status = 201, body = ReorderDraftPoResponse)))]
#[post("/api/v1/reorder/draft-po")]
async fn create_reorder_draft_po(staff: Staff, body: Json<ReorderDraftPoCreate>) -> Reply {
    created(
        staff
            .run(Require::CATALOGUE_MUTATE, body, |tx, body| {
                reorder::create_drafts(tx, &body.sku_ids, &body.factory_unit_amounts.0)
            })
            .await?,
    )
}
