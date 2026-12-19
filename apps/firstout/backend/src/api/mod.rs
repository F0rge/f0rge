//! HTTP: routes, request and response models, and who may call them.

use actix_web::{
    HttpRequest, HttpResponse,
    http::header::{ALLOW, HOST, LOCATION},
    web,
};
use serde_json::json;
use utoipa::openapi::{InfoBuilder, OpenApi, OpenApiBuilder, RefOr, Schema};
use utoipa_actix_web::service_config::ServiceConfig;

pub mod extract;
pub mod input;
pub mod party_archive;
pub mod portal_models;
pub mod reply;
pub mod session;
pub mod stored_files;

use input::REQUEST_MODEL;

// Routes. One line per module, sorted.
pub mod accounts;
pub mod auth;
pub mod bills;
pub mod books_events;
pub mod books_periods;
pub mod catalogue_lists;
pub mod category_accounts;
pub mod clerk_webhooks;
pub mod cost_audit;
pub mod credit_notes;
pub mod customers;
pub mod health;
pub mod inventory;
pub mod journal_import;
pub mod journals;
pub mod locations;
pub mod payments;
pub mod price_lists;
pub mod roles;
pub mod sales_staff;
pub mod settings;
pub mod stocktakes;
pub mod suppliers;
pub mod tax_invoices;
pub mod tenant_signup;
pub mod users;

/// Every route. A path with a fixed segment must be registered before one with a parameter
/// in the same place, as in FastAPI.
pub fn configure(cfg: &mut ServiceConfig<'_>) {
    // One line per module, sorted.
    cfg.configure(accounts::configure)
        .configure(auth::configure)
        .configure(bills::configure)
        .configure(books_events::configure)
        .configure(books_periods::configure)
        .configure(catalogue_lists::configure)
        .configure(category_accounts::configure)
        .configure(clerk_webhooks::configure)
        .configure(cost_audit::configure)
        .configure(credit_notes::configure)
        .configure(customers::configure)
        .configure(health::configure)
        .configure(inventory::configure)
        .configure(journal_import::configure)
        .configure(journals::configure)
        .configure(locations::configure)
        .configure(payments::configure)
        .configure(price_lists::configure)
        .configure(roles::configure)
        .configure(sales_staff::configure)
        .configure(settings::configure)
        .configure(stocktakes::configure)
        .configure(suppliers::configure)
        .configure(tax_invoices::configure)
        .configure(tenant_signup::configure)
        .configure(users::configure);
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
        .build()
}

/// Two things FastAPI writes that the annotations cannot say. Every field of a response
/// model is required, because the server always sends it; request models keep their optional
/// fields. And an operation ID is the function name, the path and the method.
pub fn finish_document(mut document: OpenApi) -> OpenApi {
    for (path, item) in &mut document.paths.paths {
        let operations = [
            ("get", &mut item.get),
            ("put", &mut item.put),
            ("post", &mut item.post),
            ("delete", &mut item.delete),
            ("patch", &mut item.patch),
        ];
        for (method, operation) in operations {
            if let Some(id) = operation
                .as_mut()
                .and_then(|operation| operation.operation_id.as_mut())
            {
                let route = path.replace(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_', "_");
                *id = format!("{id}{route}_{method}");
            }
        }
    }
    let schemas = document
        .components
        .iter_mut()
        .flat_map(|components| components.schemas.values_mut());
    for schema in schemas {
        let RefOr::T(Schema::Object(model)) = schema else {
            continue;
        };
        let is_request = model
            .extensions
            .as_ref()
            .is_some_and(|marks| marks.contains_key(REQUEST_MODEL));
        if is_request {
            model.extensions = None;
        } else {
            model.required = model.properties.keys().cloned().collect();
        }
    }
    document
}

/// FastAPI's answers for a path without a route, a wrong method and a trailing slash.
pub async fn no_route(req: HttpRequest) -> HttpResponse {
    let path = req.path();
    let known = |path: &str| req.resource_map().has_resource(path);
    if known(path) {
        return HttpResponse::MethodNotAllowed()
            .insert_header((ALLOW, allowed_methods(&req)))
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

/// The methods some route accepts at this path, from the OpenAPI document.
fn allowed_methods(req: &HttpRequest) -> String {
    let pattern = req
        .resource_map()
        .match_pattern(req.path())
        .unwrap_or_default();
    let item = req
        .app_data::<web::Data<OpenApi>>()
        .and_then(|document| document.paths.get_path_item(&pattern).cloned());
    let item = item.unwrap_or_default();
    let methods = [
        ("DELETE", item.delete.is_some()),
        ("GET", item.get.is_some()),
        ("PATCH", item.patch.is_some()),
        ("POST", item.post.is_some()),
        ("PUT", item.put.is_some()),
    ];
    let allowed: Vec<&str> = methods
        .into_iter()
        .filter_map(|(name, known)| known.then_some(name))
        .collect();
    allowed.join(", ")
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
