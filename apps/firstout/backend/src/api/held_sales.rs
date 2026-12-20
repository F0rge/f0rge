//! Held sales for a showroom.

use std::collections::HashSet;

use actix_web::{get, patch, post};
use serde::Serialize;
use utoipa::ToSchema;
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    extract::{Json, Path, Query},
    input::{Fault, ge, max_length, min_length},
    reply::{Reply, created, ok},
    session::Staff,
    till_basket::{HeldSaleLineCreate, LinkedPicks, TillLocationQuery, cart, validate},
};
use crate::{
    application::held_sales,
    domain::{
        held_sales::{HeldSale, HeldSaleResumeResult, HoldSale, ResumeSale},
        permissions::Require,
        tax_invoices::tidy_note,
        till_basket::{Cart, StoredLine, TillBasketLine},
    },
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(list_held_sales)
        .service(create_held_sale)
        .service(edit_held_sale_note)
        .service(resume_held_sale)
        .service(delete_held_sales);
}

input! {
    #[derive(Debug)]
    pub struct HeldSaleCreate {
        pub id: Uuid;
        pub location_id: Uuid;
        pub customer_id: Option<Uuid> = None;
        pub lines: Vec<HeldSaleLineCreate>, [min_length(1), max_length(100)];
        pub pick_id: Option<Uuid> = None;
        pub linked_pick_ids: LinkedPicks = LinkedPicks::default();
        pub note: Option<String> = None, [max_length(500)];
        pub note_printed: Option<String> = None, [max_length(2000)];
        pub note_internal: Option<String> = None, [max_length(2000)];
        pub sales_staff_id: Option<Uuid> = None;
        pub quote_id: Option<Uuid> = None;
        pub basket_id: Option<Uuid> = None;
    }
    strict
    check valid_hold
}

fn valid_hold(input: &HeldSaleCreate) -> Result<(), Fault> {
    validate(&input.lines, &input.linked_pick_ids)
}

impl From<HeldSaleCreate> for HoldSale {
    fn from(body: HeldSaleCreate) -> Self {
        Self {
            id: body.id,
            location_id: body.location_id,
            basket_id: body.basket_id,
            cart: cart!(body),
        }
    }
}

input! {
    #[derive(Debug)]
    pub struct HeldSaleNoteUpdate {
        pub location_id: Uuid;
        pub version: i32, [ge(1)];
        pub note: Option<String>, [max_length(500)];
    }
    strict
}

input! {
    #[derive(Debug)]
    pub struct HeldSaleResume {
        pub location_id: Uuid;
        pub operation_id: Uuid;
        pub version: i32, [ge(1)];
        pub current: Option<HeldSaleCreate> = None;
        pub basket_id: Option<Uuid> = None;
    }
    strict
    check same_showroom
}

fn same_showroom(body: &HeldSaleResume) -> Result<(), Fault> {
    if body
        .current
        .as_ref()
        .is_some_and(|cart| cart.location_id != body.location_id)
    {
        return Err(Fault::value_error(
            "Both baskets must be in the same showroom",
        ));
    }
    Ok(())
}

input! {
    #[derive(Debug)]
    pub struct HeldSaleDelete {
        pub location_id: Uuid;
        pub ids: Vec<Uuid>;
        pub all: bool = false;
    }
    strict
    check unique_ids
}

fn unique_ids(body: &HeldSaleDelete) -> Result<(), Fault> {
    if body.ids.iter().collect::<HashSet<_>>().len() != body.ids.len() {
        return Err(Fault::value_error("Held-sale IDs must be unique"));
    }
    if body.ids.is_empty() && !body.all {
        return Err(Fault::value_error(
            "Choose at least one held sale to delete",
        ));
    }
    Ok(())
}

#[derive(Serialize, ToSchema)]
struct HeldSaleDeleteResult {
    deleted_count: usize,
}

#[utoipa::path(tag = "till", params(TillLocationQuery), responses((status = 200, body = Vec<HeldSale>)))]
#[get("/api/v1/till/held-sales")]
async fn list_held_sales(staff: Staff, query: Query<TillLocationQuery>) -> Reply {
    ok(staff
        .run(Require::TILL, query, |tx, query| {
            held_sales::list(tx, query.location_id)
        })
        .await?)
}

#[utoipa::path(tag = "till", responses((status = 201, body = HeldSale)))]
#[post("/api/v1/till/held-sales")]
async fn create_held_sale(staff: Staff, body: Json<HeldSaleCreate>) -> Reply {
    created(
        staff
            .run(Require::TILL, body, |tx, body| {
                held_sales::create(tx, body.into())
            })
            .await?,
    )
}

#[utoipa::path(tag = "till", responses((status = 200, body = HeldSale)))]
#[patch("/api/v1/till/held-sales/{held_id}")]
async fn edit_held_sale_note(
    staff: Staff,
    held_id: Path<Uuid>,
    body: Json<HeldSaleNoteUpdate>,
) -> Reply {
    ok(staff
        .run(Require::TILL, (held_id, body), |tx, (id, body)| {
            held_sales::edit_note(tx, id, body.location_id, body.version, body.note.as_deref())
        })
        .await?)
}

#[utoipa::path(tag = "till", responses((status = 200, body = HeldSaleResumeResult)))]
#[post("/api/v1/till/held-sales/{held_id}/resume")]
async fn resume_held_sale(staff: Staff, held_id: Path<Uuid>, body: Json<HeldSaleResume>) -> Reply {
    ok(staff
        .run(Require::TILL, (held_id, body), |tx, (id, body)| {
            held_sales::resume(
                tx,
                id,
                ResumeSale {
                    location_id: body.location_id,
                    operation_id: body.operation_id,
                    version: body.version,
                    current: body.current.map(HoldSale::from),
                    basket_id: body.basket_id,
                },
            )
        })
        .await?)
}

#[utoipa::path(tag = "till", responses((status = 200, body = HeldSaleDeleteResult)))]
#[post("/api/v1/till/held-sales/delete")]
async fn delete_held_sales(staff: Staff, body: Json<HeldSaleDelete>) -> Reply {
    let count = staff
        .run(Require::TILL, body, |tx, body| {
            held_sales::delete(tx, body.location_id, &body.ids, body.all)
        })
        .await?;
    ok(HeldSaleDeleteResult {
        deleted_count: count,
    })
}
