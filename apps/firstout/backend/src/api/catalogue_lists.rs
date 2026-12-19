//! Managed catalogue lists: categories (with sub-categories) and materials.

use actix_web::{get, patch, post};
use utoipa_actix_web::service_config::ServiceConfig;
use uuid::Uuid;

use super::{
    extract::{Json, Path, Query},
    input::{Patch, max_length, min_length, strip},
    reply::{Reply, created, ok},
    session::Staff,
};
use crate::{
    application::catalogue_lists,
    domain::{
        catalogue_lists::{
            CategoryChange, CategoryResponse, CategoryTree, MaterialChange, MaterialFamily,
            MaterialResponse,
        },
        permissions::Require,
        skus::Lifecycle,
    },
    input,
};

pub fn configure(cfg: &mut ServiceConfig<'_>) {
    cfg.service(list_categories)
        .service(create_category)
        .service(update_category)
        .service(list_materials)
        .service(create_material)
        .service(update_material);
}

input! {
    #[derive(Debug)]
    pub struct LifecycleQuery {
        pub lifecycle: Lifecycle = Lifecycle::Active;
    }
}

input! {
    #[derive(Debug)]
    pub struct CategoryCreate {
        pub name: String, [strip(), min_length(1), max_length(64)];
        /// Set to create a sub-category of this (active, top-level) category.
        pub parent_id: Option<Uuid> = None;
        pub shop_category: Option<String> = None;
    }
}

input! {
    /// Fields left out are unchanged; `shop_category: null` clears the shop section.
    #[derive(Debug)]
    pub struct CategoryUpdate {
        pub name: Option<String> = None, [strip(), min_length(1), max_length(64)];
        pub is_archived: Option<bool> = None;
        pub shop_category: Patch<String>;
        /// Accepted only to refuse a move clearly: a category's level and parent are fixed.
        pub parent_id: Patch<Uuid>;
    }
}

input! {
    #[derive(Debug)]
    pub struct MaterialCreate {
        pub name: String, [strip(), min_length(1), max_length(64)];
        pub family: MaterialFamily;
    }
}

input! {
    #[derive(Debug)]
    pub struct MaterialUpdate {
        pub name: Option<String> = None, [strip(), min_length(1), max_length(64)];
        pub family: Option<MaterialFamily> = None;
        pub is_archived: Option<bool> = None;
    }
}

#[utoipa::path(tag = "categories", params(LifecycleQuery), responses((status = 200, body = CategoryTree)))]
#[get("/api/v1/categories")]
async fn list_categories(staff: Staff, query: Query<LifecycleQuery>) -> Reply {
    ok(staff
        .run(Require::STAFF, query, |tx, query| {
            catalogue_lists::category_tree(tx, query.lifecycle)
        })
        .await?)
}

#[utoipa::path(tag = "categories", responses((status = 201, body = CategoryResponse)))]
#[post("/api/v1/categories")]
async fn create_category(staff: Staff, body: Json<CategoryCreate>) -> Reply {
    created(
        staff
            .run(Require::CATALOGUE_MUTATE, body, |tx, new| {
                let shop_category = new.shop_category.as_deref();
                catalogue_lists::create_category(tx, &new.name, new.parent_id, shop_category)
            })
            .await?,
    )
}

#[utoipa::path(tag = "categories", responses((status = 200, body = CategoryResponse)))]
#[patch("/api/v1/categories/{category_id}")]
async fn update_category(
    staff: Staff,
    category_id: Path<Uuid>,
    body: Json<CategoryUpdate>,
) -> Reply {
    ok(staff
        .run(
            Require::CATALOGUE_MUTATE,
            (category_id, body),
            |tx, (id, body)| {
                let change = CategoryChange {
                    name: body.name,
                    is_archived: body.is_archived,
                    shop_category: body.shop_category.into_option(),
                    parent_id: body.parent_id.into_option(),
                };
                catalogue_lists::update_category(tx, id, &change)
            },
        )
        .await?)
}

#[utoipa::path(tag = "materials", params(LifecycleQuery), responses((status = 200, body = Vec<MaterialResponse>)))]
#[get("/api/v1/materials")]
async fn list_materials(staff: Staff, query: Query<LifecycleQuery>) -> Reply {
    ok(staff
        .run(Require::STAFF, query, |tx, query| {
            catalogue_lists::list_materials(tx, query.lifecycle)
        })
        .await?)
}

#[utoipa::path(tag = "materials", responses((status = 201, body = MaterialResponse)))]
#[post("/api/v1/materials")]
async fn create_material(staff: Staff, body: Json<MaterialCreate>) -> Reply {
    created(
        staff
            .run(Require::CATALOGUE_MUTATE, body, |tx, new| {
                catalogue_lists::create_material(tx, &new.name, new.family)
            })
            .await?,
    )
}

#[utoipa::path(tag = "materials", responses((status = 200, body = MaterialResponse)))]
#[patch("/api/v1/materials/{material_id}")]
async fn update_material(
    staff: Staff,
    material_id: Path<Uuid>,
    body: Json<MaterialUpdate>,
) -> Reply {
    ok(staff
        .run(
            Require::CATALOGUE_MUTATE,
            (material_id, body),
            |tx, (id, body)| {
                let change = MaterialChange {
                    name: body.name,
                    family: body.family,
                    is_archived: body.is_archived,
                };
                catalogue_lists::update_material(tx, id, &change)
            },
        )
        .await?)
}
