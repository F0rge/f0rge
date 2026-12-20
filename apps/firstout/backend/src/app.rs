//! Builds the Actix application. `main`, the tests and the in-process MCP caller all use it.

use std::{rc::Rc, time::Duration, time::Instant};

use actix_web::{
    App, Error as ActixError, HttpMessage, HttpResponse,
    body::{BoxBody, MessageBody},
    dev::{Service, ServiceFactory, ServiceRequest, ServiceResponse},
    http::{Method, header},
    middleware::{Next, from_fn},
    web,
};
use futures_util::future::LocalBoxFuture;
use utoipa::openapi::OpenApi;
use utoipa_actix_web::AppExt;

use crate::{api, config::Config, domain::identity::McpActor, state::AppState};

const SLOW_REQUEST: Duration = Duration::from_secs(1);

/// Every route, with CORS and the slow-request warning around them.
pub fn create(
    state: AppState,
) -> App<
    impl ServiceFactory<
        ServiceRequest,
        Config = (),
        Response = ServiceResponse<impl MessageBody>,
        Error = ActixError,
        InitError = (),
    >,
> {
    staff_app(state).configure(api::mcp::configure)
}

fn staff_app(
    state: AppState,
) -> App<
    impl ServiceFactory<
        ServiceRequest,
        Config = (),
        Response = ServiceResponse<impl MessageBody>,
        Error = ActixError,
        InitError = (),
    >,
> {
    let config = web::Data::new(state.config().clone());
    let (app, document) = App::new()
        .into_utoipa_app()
        .openapi(api::openapi_base())
        .configure(api::configure)
        .split_for_parts();
    let document = api::finish_document(document);
    app.app_data(web::Data::new(state))
        .app_data(config)
        .app_data(web::Data::new(document.clone()))
        .configure(api::configure_docs(document))
        .default_service(web::to(api::no_route))
        .wrap(from_fn(cors))
        .wrap(from_fn(|req, next| warn_when_slow(SLOW_REQUEST, req, next)))
}

/// The OpenAPI document, without starting anything.
pub fn openapi() -> OpenApi {
    let app = App::new()
        .into_utoipa_app()
        .openapi(api::openapi_base())
        .configure(api::configure);
    api::finish_document(app.split_for_parts().1)
}

/// Starlette's `CORSMiddleware` with credentials, every method and every header allowed.
async fn cors(
    req: ServiceRequest,
    next: Next<impl MessageBody + 'static>,
) -> Result<ServiceResponse<BoxBody>, ActixError> {
    let Some(origin) = req.headers().get(header::ORIGIN).cloned() else {
        return Ok(next.call(req).await?.map_into_boxed_body());
    };
    let allowed = req.app_data::<web::Data<Config>>().is_some_and(|config| {
        config
            .cors_origins
            .iter()
            .any(|known| known.as_bytes() == origin.as_bytes())
    });
    let wanted_method = req
        .headers()
        .get(header::ACCESS_CONTROL_REQUEST_METHOD)
        .cloned();
    if req.method() == Method::OPTIONS
        && let Some(method) = wanted_method
    {
        let wanted_headers = req
            .headers()
            .get(header::ACCESS_CONTROL_REQUEST_HEADERS)
            .cloned();
        return Ok(req.into_response(preflight(&origin, allowed, &method, wanted_headers)));
    }
    let mut res = next.call(req).await?.map_into_boxed_body();
    let headers = res.headers_mut();
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_CREDENTIALS,
        header::HeaderValue::from_static("true"),
    );
    if allowed {
        headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin);
        headers.append(header::VARY, header::HeaderValue::from_static("Origin"));
    }
    Ok(res)
}

const CORS_METHODS: [&str; 7] = ["DELETE", "GET", "HEAD", "OPTIONS", "PATCH", "POST", "PUT"];

fn preflight(
    origin: &header::HeaderValue,
    allowed: bool,
    method: &header::HeaderValue,
    wanted_headers: Option<header::HeaderValue>,
) -> HttpResponse {
    let mut faults = Vec::new();
    if !allowed {
        faults.push("origin");
    }
    if !CORS_METHODS
        .iter()
        .any(|known| known.as_bytes() == method.as_bytes())
    {
        faults.push("method");
    }
    let mut res = if faults.is_empty() {
        HttpResponse::Ok()
    } else {
        HttpResponse::BadRequest()
    };
    res.insert_header((header::VARY, "Origin"))
        .insert_header((
            header::ACCESS_CONTROL_ALLOW_METHODS,
            CORS_METHODS.join(", "),
        ))
        .insert_header((header::ACCESS_CONTROL_MAX_AGE, "600"))
        .insert_header((header::ACCESS_CONTROL_ALLOW_CREDENTIALS, "true"))
        .content_type("text/plain; charset=utf-8");
    if allowed {
        res.insert_header((header::ACCESS_CONTROL_ALLOW_ORIGIN, origin.clone()));
    }
    if let Some(wanted) = wanted_headers {
        res.insert_header((header::ACCESS_CONTROL_ALLOW_HEADERS, wanted));
    }
    if faults.is_empty() {
        res.body("OK")
    } else {
        res.body(format!("Disallowed CORS {}", faults.join(", ")))
    }
}

async fn warn_when_slow(
    threshold: Duration,
    req: ServiceRequest,
    next: Next<impl MessageBody>,
) -> Result<ServiceResponse<impl MessageBody>, ActixError> {
    let (method, started) = (req.method().clone(), Instant::now());
    let result = next.call(req).await;
    let elapsed = started.elapsed();
    if elapsed >= threshold {
        let status = result.as_ref().map_or(500, |res| res.status().as_u16());
        let template = result
            .as_ref()
            .ok()
            .and_then(|res| res.request().match_pattern());
        let path = template.as_deref().unwrap_or("<unmatched route>");
        tracing::warn!(
            target: "app.http",
            "Slow request {method} {path} status={status} duration={:.3}s",
            elapsed.as_secs_f64(),
        );
    }
    result
}

type Call = dyn Fn(
    actix_http::Request,
) -> LocalBoxFuture<'static, Result<ServiceResponse<BoxBody>, ActixError>>;

/// Calls the real routes without a socket: the same middleware, checks and errors.
///
/// Not `Send`: build one per worker thread.
#[derive(Clone)]
pub struct InProcess {
    call: Rc<Call>,
}

impl InProcess {
    pub async fn new(state: AppState) -> Self {
        Self::from_service(actix_web::test::init_service(create(state)).await)
    }

    /// Main API routes without the MCP transport that calls them.
    pub(crate) async fn staff_routes(state: AppState) -> Self {
        Self::from_service(actix_web::test::init_service(staff_app(state)).await)
    }

    fn from_service<S, B>(service: S) -> Self
    where
        S: Service<actix_http::Request, Response = ServiceResponse<B>, Error = ActixError>
            + 'static,
        B: MessageBody + 'static,
    {
        let service = Rc::new(service);
        Self {
            call: Rc::new(move |req| {
                let service = Rc::clone(&service);
                Box::pin(async move { Ok(service.call(req).await?.map_into_boxed_body()) })
            }),
        }
    }

    pub async fn call(
        &self,
        req: actix_http::Request,
    ) -> Result<ServiceResponse<BoxBody>, ActixError> {
        (self.call)(req).await
    }

    /// Calls a route as a colleague the MCP server has authenticated.
    pub async fn call_as(
        &self,
        actor: McpActor,
        req: actix_http::Request,
    ) -> Result<ServiceResponse<BoxBody>, ActixError> {
        req.extensions_mut().insert(actor);
        self.call(req).await
    }
}

#[cfg(test)]
mod tests {
    use std::{
        io,
        sync::{Arc, Mutex},
    };

    use actix_web::test;

    use super::*;

    #[derive(Clone, Default)]
    struct Captured(Arc<Mutex<Vec<u8>>>);

    impl io::Write for Captured {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(data);
            Ok(data.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[actix_web::test]
    async fn slow_request_logs_warning() {
        let captured = Captured::default();
        let writer = captured.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(move || writer.clone())
            .finish();
        let _guard = tracing::subscriber::set_default(subscriber);
        let app = test::init_service(
            App::new()
                .route(
                    "/api/v1/inventory/{record_id}",
                    web::get().to(HttpResponse::Ok),
                )
                .wrap(from_fn(|req, next| {
                    warn_when_slow(Duration::ZERO, req, next)
                })),
        )
        .await;
        let req = test::TestRequest::with_uri("/api/v1/inventory/slow-path-private-fixture-id")
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 200);
        let log = String::from_utf8(captured.0.lock().unwrap().clone()).unwrap();
        assert!(
            log.contains("WARN")
                && log.contains("Slow request GET /api/v1/inventory/{record_id} status=200")
                && log.contains("duration=")
                && !log.contains("slow-path-private-fixture-id"),
            "{log}"
        );
    }
}
