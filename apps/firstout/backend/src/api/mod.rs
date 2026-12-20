//! HTTP: routes, request and response models, and who may call them.

use actix_web::{
    HttpRequest, HttpResponse,
    http::header::{ALLOW, HOST, LOCATION},
    web,
};
use serde_json::json;
use utoipa::openapi::{
    ArrayBuilder, ComponentsBuilder, Content, InfoBuilder, ObjectBuilder, OpenApi, OpenApiBuilder,
    Ref, RefOr, Schema,
    response::ResponseBuilder,
    schema::{AnyOfBuilder, SchemaType, Type},
};
use utoipa_actix_web::service_config::ServiceConfig;

pub mod extract;
pub mod input;
pub mod ops_commerce;
pub mod party_archive;
pub mod portal_models;
pub mod reply;
pub mod session;
pub mod stored_files;

use crate::domain::purchase_orders::PurchaseOrderStatus;
use input::REQUEST_MODEL;

// Routes. One line per module, sorted.
pub mod accounts;
pub mod audit;
pub mod auth;
pub mod bank_imports;
pub mod bank_rules;
pub mod bills;
pub mod books_events;
pub mod books_periods;
pub mod books_reports;
pub mod catalogue_imports;
pub mod catalogue_lists;
pub mod category_accounts;
pub mod clerk_webhooks;
pub mod cost_audit;
pub mod credit_notes;
pub mod curated_catalogue;
pub mod customer_portal;
pub mod customers;
pub mod deliveries;
pub mod document_intake;
pub mod health;
pub mod held_sales;
pub mod home;
pub mod inventory;
pub mod journal_import;
pub mod journals;
pub mod laybys;
pub mod locations;
pub mod mcp;
pub mod mcp_tokens;
pub mod payments;
pub mod picks;
pub mod price_lists;
pub mod proformas;
pub mod purchase_orders;
pub mod quotes;
pub mod record_workspace;
pub mod records;
pub mod reorder;
pub mod repeating_invoices;
pub mod reports;
pub mod roles;
pub mod sales_orders;
pub mod sales_staff;
pub mod search;
pub mod settings;
pub mod skus;
pub mod stock_adjustments;
pub mod stock_returns;
pub mod stocktakes;
pub mod storefront_orders;
pub mod storefront_refunds;
pub mod suppliers;
pub mod tax_invoices;
pub mod tenant_signup;
pub mod till;
pub mod till_basket;
pub mod transfers;
pub mod users;
pub mod vat201;

/// Every route. A path with a fixed segment must be registered before one with a parameter
/// in the same place, as in FastAPI.
pub fn configure(cfg: &mut ServiceConfig<'_>) {
    // One line per module, sorted.
    cfg.configure(accounts::configure)
        .configure(audit::configure)
        .configure(auth::configure)
        .configure(bank_imports::configure)
        .configure(bank_rules::configure)
        .configure(bills::configure)
        .configure(books_events::configure)
        .configure(books_periods::configure)
        .configure(books_reports::configure)
        .configure(catalogue_imports::configure)
        .configure(catalogue_lists::configure)
        .configure(category_accounts::configure)
        .configure(clerk_webhooks::configure)
        .configure(cost_audit::configure)
        .configure(credit_notes::configure)
        .configure(curated_catalogue::configure)
        .configure(customer_portal::configure)
        .configure(customers::configure)
        .configure(deliveries::configure)
        .configure(document_intake::configure)
        .configure(health::configure)
        .configure(held_sales::configure)
        .configure(home::configure)
        .configure(inventory::configure)
        .configure(journal_import::configure)
        .configure(journals::configure)
        .configure(laybys::configure)
        .configure(locations::configure)
        .configure(mcp_tokens::configure)
        .configure(ops_commerce::configure)
        .configure(payments::configure)
        .configure(picks::configure)
        .configure(price_lists::configure)
        .configure(proformas::configure)
        .configure(purchase_orders::configure)
        .configure(quotes::configure)
        .configure(record_workspace::configure)
        .configure(records::configure)
        .configure(reorder::configure)
        .configure(repeating_invoices::configure)
        .configure(reports::configure)
        .configure(roles::configure)
        .configure(sales_orders::configure)
        .configure(sales_staff::configure)
        .configure(search::configure)
        .configure(settings::configure)
        .configure(skus::configure)
        .configure(stock_adjustments::configure)
        .configure(stock_returns::configure)
        .configure(stocktakes::configure)
        .configure(storefront_orders::configure)
        .configure(storefront_refunds::configure)
        .configure(suppliers::configure)
        .configure(tax_invoices::configure)
        .configure(tenant_signup::configure)
        .configure(till::configure)
        .configure(till_basket::configure)
        .configure(transfers::configure)
        .configure(users::configure)
        .configure(vat201::configure);
}

/// The document without its routes; `app::create` adds those as it registers them.
pub fn openapi_base() -> OpenApi {
    OpenApiBuilder::new()
        .info(
            InfoBuilder::new()
                .title("Firstout API")
                .version("0.1.0")
                .build(),
        )
        // IntoParams references this query enum without registering it as a component.
        .components(Some(
            ComponentsBuilder::new()
                .schema_from::<PurchaseOrderStatus>()
                .schema_from::<vat201::Vat201PeriodLock>()
                .build(),
        ))
        .build()
}

/// The request model information FastAPI adds around the endpoint annotations. Every field of a response
/// model is required, because the server always sends it; request models keep their optional
/// fields. And an operation ID is the function name, the path and the method.
pub fn finish_document(mut document: OpenApi) -> OpenApi {
    deliveries::document_optional_bodies(&mut document);
    repeating_invoices::document_run_body(&mut document);
    till::document_sale_discount_default(&mut document);
    vat201::document_request_constraints(&mut document);
    let validation_response: RefOr<_> = ResponseBuilder::new()
        .description("Validation Error")
        .content(
            "application/json",
            Content::new(Some(Ref::from_schema_name("HTTPValidationError"))),
        )
        .build()
        .into();
    let mut uses_validation_schema = false;
    for (path, item) in &mut document.paths.paths {
        let operations = [
            ("get", &mut item.get),
            ("put", &mut item.put),
            ("post", &mut item.post),
            ("delete", &mut item.delete),
            ("patch", &mut item.patch),
            ("head", &mut item.head),
            ("options", &mut item.options),
            ("trace", &mut item.trace),
        ];
        for (method, operation) in operations {
            let Some(operation) = operation else { continue };
            if let Some(id) = &mut operation.operation_id {
                let route = path.replace(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_', "_");
                *id = format!("{id}{route}_{method}");
            }
            // Staff, portal and account operations also validate parameters from hidden
            // dependencies. Only routes without schema-validated inputs opt out.
            let untyped = operation.extensions.as_mut().is_some_and(|extensions| {
                extensions.remove("x-firstout-no-validation") == Some(json!(true))
            });
            let responses = &mut operation.responses.responses;
            if !untyped
                && !["422", "4XX", "default"]
                    .iter()
                    .any(|status| responses.contains_key(*status))
            {
                responses.insert("422".into(), validation_response.clone());
                uses_validation_schema = true;
            }
        }
    }
    let schemas = document
        .components
        .iter_mut()
        .flat_map(|components| components.schemas.iter_mut());
    for (name, schema) in schemas {
        let RefOr::T(Schema::Object(model)) = schema else {
            continue;
        };
        let is_request = model
            .extensions
            .as_ref()
            .is_some_and(|marks| marks.contains_key(REQUEST_MODEL));
        if is_request {
            model.extensions = None;
        } else if !name.starts_with("Body_") {
            model.required = model.properties.keys().cloned().collect();
        }
    }
    if uses_validation_schema {
        let schemas = &mut document.components.get_or_insert_default().schemas;
        let string = || ObjectBuilder::new().schema_type(Type::String);
        let location = ArrayBuilder::new().items(
            AnyOfBuilder::new()
                .item(string())
                .item(ObjectBuilder::new().schema_type(Type::Integer)),
        );
        schemas.entry("ValidationError".into()).or_insert_with(|| {
            ObjectBuilder::new()
                .title(Some("ValidationError"))
                .property("loc", location)
                .property("msg", string())
                .property("type", string())
                .property(
                    "input",
                    ObjectBuilder::new().schema_type(SchemaType::AnyValue),
                )
                .property("ctx", ObjectBuilder::new())
                .required("loc")
                .required("msg")
                .required("type")
                .into()
        });
        schemas
            .entry("HTTPValidationError".into())
            .or_insert_with(|| {
                ObjectBuilder::new()
                    .title(Some("HTTPValidationError"))
                    .property(
                        "detail",
                        ArrayBuilder::new().items(Ref::from_schema_name("ValidationError")),
                    )
                    .into()
            });
    }
    document
}

/// FastAPI's answers for a path without a route, a wrong method and a trailing slash.
pub async fn no_route(req: HttpRequest) -> HttpResponse {
    let path = req.path();
    let known = |path: &str| req.resource_map().has_resource(path);
    if known(path) {
        return HttpResponse::MethodNotAllowed()
            .insert_header((ALLOW, allowed_method(&req)))
            .json(json!({"detail": "Method Not Allowed"}));
    }
    if let Some(stripped) = path.strip_suffix('/').filter(|path| known(path)) {
        let query = req
            .uri()
            .query()
            .map(|query| format!("?{query}"))
            .unwrap_or_default();
        // Not `connection_info()`: it lets `Forwarded` and `X-Forwarded-Host` choose the target.
        let server = req.app_config();
        let scheme = if server.secure() { "https" } else { "http" };
        let host = req.headers().get(HOST).and_then(|host| host.to_str().ok());
        let host = host.unwrap_or_else(|| server.host());
        return HttpResponse::TemporaryRedirect()
            .insert_header((LOCATION, format!("{scheme}://{host}{stripped}{query}")))
            .finish();
    }
    HttpResponse::NotFound().json(json!({"detail": "Not Found"}))
}

/// FastAPI names only the methods of the first route that has the path, whatever others accept.
/// That is nearly always the `GET`. These paths declare another one first; the last one is
/// also matched by `PATCH /till/held-sales/{held_id}`, which comes before it.
const NOT_GET_FIRST: [(&str, &str); 9] = [
    ("/api/v1/auth/staff-tab", "POST"),
    ("/api/v1/customers/{customer_id}/portal-invitations", "POST"),
    ("/api/v1/picks", "POST"),
    ("/api/v1/portal/orders", "POST"),
    ("/api/v1/purchase-orders/{po_id}", "PATCH"),
    ("/api/v1/settings/logo", "POST"),
    ("/api/v1/skus/{sku_id}/photo", "POST"),
    ("/api/v1/storefront/orders/{handoff_id}/refunds", "POST"),
    ("/api/v1/till/held-sales/delete", "PATCH"),
];

/// The `Allow` header of a 405. Actix does not tell the order of its routes, so the order is
/// written down here.
fn allowed_method(req: &HttpRequest) -> &'static str {
    let pattern = req
        .resource_map()
        .match_pattern(req.path())
        .unwrap_or_default();
    if let Some((_, method)) = NOT_GET_FIRST.iter().find(|(path, _)| *path == pattern) {
        return method;
    }
    let item = req
        .app_data::<web::Data<OpenApi>>()
        .and_then(|document| document.paths.get_path_item(&pattern));
    // The three pages of `configure_docs` are not in the document.
    let Some(item) = item else {
        return "GET";
    };
    // Without a `GET`, only `PATCH` and `DELETE` share a path, in that order.
    let methods = [
        ("GET", &item.get),
        ("PATCH", &item.patch),
        ("POST", &item.post),
        ("PUT", &item.put),
        ("DELETE", &item.delete),
    ];
    let first = methods.iter().find(|(_, operation)| operation.is_some());
    first.map_or("GET", |(method, _)| method)
}

/// The OpenAPI document and the two pages that show it.
pub fn configure_docs(document: OpenApi) -> impl FnOnce(&mut web::ServiceConfig) {
    let document = web::Bytes::from(document.to_json().unwrap_or_default());
    move |cfg| {
        cfg.route(
            "/openapi.json",
            web::get().to(move || {
                let document = document.clone();
                async move {
                    HttpResponse::Ok()
                        .content_type("application/json")
                        .body(document)
                }
            }),
        )
        .route("/docs", web::get().to(async || html(SWAGGER)))
        .route("/redoc", web::get().to(async || html(REDOC)));
    }
}

fn html(page: &'static str) -> HttpResponse {
    HttpResponse::Ok()
        .content_type("text/html; charset=utf-8")
        .body(page)
}

const SWAGGER: &str = r##"<!DOCTYPE html>
<html>
<head>
<meta name="viewport" content="width=device-width, initial-scale=1.0">
<link type="text/css" rel="stylesheet" href="https://cdn.jsdelivr.net/npm/swagger-ui-dist@5/swagger-ui.css">
<title>Firstout API - Swagger UI</title>
</head>
<body>
<div id="swagger-ui"></div>
<script src="https://cdn.jsdelivr.net/npm/swagger-ui-dist@5/swagger-ui-bundle.js"></script>
<script>SwaggerUIBundle({url: "/openapi.json", dom_id: "#swagger-ui", deepLinking: true});</script>
</body>
</html>
"##;

const REDOC: &str = r#"<!DOCTYPE html>
<html>
<head>
<title>Firstout API - ReDoc</title>
<meta charset="utf-8"/>
<meta name="viewport" content="width=device-width, initial-scale=1">
</head>
<body>
<redoc spec-url="/openapi.json"></redoc>
<script src="https://cdn.jsdelivr.net/npm/redoc@2/bundles/redoc.standalone.js"></script>
</body>
</html>
"#;
