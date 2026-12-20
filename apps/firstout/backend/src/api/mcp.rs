//! Streamable HTTP adapter for the official Rust MCP SDK.

use std::{
    collections::BTreeMap,
    io,
    rc::Rc,
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};

use actix_web::{
    HttpRequest, HttpResponse, body,
    http::{Method, StatusCode, header},
    rt::time::{sleep, timeout},
    web,
};
use futures_util::{
    future::{Either, select},
    pin_mut, stream,
};
use http_body_util::{BodyExt, Full};
use rmcp::{
    ErrorData as McpError, RoleServer, ServerHandler,
    model::*,
    service::RequestContext,
    transport::streamable_http_server::{
        session::never::NeverSessionManager,
        tower::{StreamableHttpServerConfig, StreamableHttpService},
    },
};
use serde_json::{Map, Value, json, value::RawValue};
use tokio::sync::{mpsc, oneshot};
use uuid::Uuid;

use super::{
    input::{FromInput, Reader, ge, le, max_length, min_length},
    session::bearer_token,
};
use crate::{
    app::{self, InProcess},
    application::{
        mcp::{Access, Invocation, ToolAnswer},
        mcp_tokens,
    },
    domain::{
        error::{Error, Result},
        mcp_catalogue::{BodyInput, BodyModel, Catalogue},
        mcp_route::{Route, RouteOutcome},
        time::Timestamp,
    },
    input,
    state::AppState,
};

const ACTIONS_URI: &str = "firstout://actions";
const MAX_REQUEST: usize = 64 * 1024;
const PROVIDER_BUDGET: Duration = Duration::from_secs(5);
const INSTRUCTIONS: &str = concat!(
    "Firstout is a furniture retailer's back office: catalogue, stock, warehouse, sales, till ",
    "and books. Work in three steps. 1) find_actions with a task or a sidebar tab returns up ",
    "to three actions you may use, each with its input schema; with no arguments it lists ",
    "your domains. 2) run_read runs a read action. 3) run_write runs a write action ",
    "immediately, as the token owner and under their Firstout permissions, so confirm ",
    "intent with the user first. Give every intended change a fresh UUID request_id. ",
    "Sending a recorded request_id again never repeats the change: it returns that ",
    "change's receipt, completed, failed or unknown. After a failed or unknown outcome, ",
    "check with run_read action operations_lookup and that request_id, then the record ",
    "itself, and use a new request_id for any further attempt. ",
    "The resource firstout://actions lists every action you may use now, grouped by tab. ",
    "Domains: Home, Till, Catalogue, Stock, Warehouse, Sales, Books, Admin. Access, ",
    "identity, file uploads and document downloads stay in the Firstout app."
);

struct Registry {
    actions: Catalogue,
    tools: Vec<Tool>,
}

const BODY_MODELS: &[BodyModel] = include!(concat!(env!("OUT_DIR"), "/mcp_body_models.rs"));

fn parse_parameter(schema: &Value, input: &Value) -> Option<Result<Value, String>> {
    fn scalar<T: FromInput<Inner = T>>(input: &Value) -> Option<Result<Value, String>> {
        let mut reader = Reader::capturing(input.clone());
        let value = T::read(input, &mut reader, &Ok);
        match reader.serialized(value) {
            Ok(value) => Some(Ok(value.schema)),
            Err(Error::Invalid(issues)) => issues.into_iter().next().map(|issue| Err(issue.kind)),
            Err(_) => None,
        }
    }
    match (schema["type"].as_str(), schema["format"].as_str()) {
        (Some("integer"), _) => scalar::<i64>(input),
        (Some("boolean"), _) => scalar::<bool>(input),
        (Some("string"), Some("date")) => scalar::<chrono::NaiveDate>(input),
        (Some("string"), Some("uuid")) => scalar::<Uuid>(input),
        _ => None,
    }
}

fn parse_body<T: FromInput<Inner = T>>(
    body: &Value,
    raw: Option<&RawValue>,
) -> Result<BodyInput, Vec<String>> {
    let captured = if let Some(raw) = raw {
        super::extract::mcp_decoded_model::<T>(raw.get().as_bytes())
    } else {
        let mut reader = Reader::capturing(json!({"body": body}));
        let model = reader.within("body", |reader| T::read(body, reader, &Ok));
        reader.serialized(model)
    };
    match captured {
        Ok(mut parsed) => Ok(BodyInput {
            schema: parsed.schema["body"].take(),
            receipt: parsed.receipt["body"].take(),
        }),
        Err(Error::Invalid(issues)) => {
            let faults = issues
                .iter()
                .take(5)
                .map(|issue| {
                    let path = issue
                        .loc
                        .iter()
                        .map(|part| {
                            part.as_str()
                                .map_or_else(|| part.to_string(), str::to_owned)
                        })
                        .collect::<Vec<_>>()
                        .join(".");
                    format!("{path} ({})", issue.kind)
                })
                .collect::<Vec<_>>();
            Err(faults)
        }
        Err(_) => Err(vec!["body (model_type)".into()]),
    }
}

/// Retain the exact, bounded JSON for a generated route's body before the SDK
/// reads arguments as Values. A JSON null remains distinguishable from omission.
fn raw_argument_body(payload: &[u8]) -> Option<Arc<RawValue>> {
    fn member<'a>(input: &'a [u8], key: &str) -> Option<&'a RawValue> {
        // Decode member names and keep the last occurrence, like the SDK JSON
        // map and Python. Borrow the selected value without decoding its tokens.
        let mut map: BTreeMap<String, &RawValue> = serde_json::from_slice(input).ok()?;
        map.remove(key)
    }

    let params = member(payload, "params")?;
    let tool = member(params.get().as_bytes(), "arguments")?;
    let action = member(tool.get().as_bytes(), "arguments")?;
    let body = member(action.get().as_bytes(), "body")?;
    Some(Arc::from(body.to_owned()))
}

fn registry() -> Result<&'static Registry> {
    static REGISTRY: OnceLock<Result<Registry, String>> = OnceLock::new();
    REGISTRY
        .get_or_init(|| {
            let document =
                serde_json::to_value(app::openapi()).map_err(|error| error.to_string())?;
            let actions =
                Catalogue::from_openapi_with_inputs(&document, BODY_MODELS, parse_parameter)
                    .map_err(|error| error.to_string())?;
            let tools = serde_json::from_str(include_str!("mcp_tools.json"))
                .map_err(|error| error.to_string())?;
            Ok(Registry { actions, tools })
        })
        .as_ref()
        .map_err(|reason| Error::internal(reason.clone()))
}

/// Fail startup on a new API operation without a derivable catalogue entry or an exclusion.
pub fn verify_registration() -> Result<()> {
    registry().map(|_| ())
}

type RouteService = Rc<tokio::sync::OnceCell<InProcess>>;

pub fn configure(cfg: &mut web::ServiceConfig) {
    cfg.app_data(web::ThinData(RouteService::default()));
    cfg.service(web::resource("/mcp").to(endpoint));
}

async fn endpoint(
    req: HttpRequest,
    payload: web::Payload,
    state: web::Data<AppState>,
    web::ThinData(routes): web::ThinData<RouteService>,
) -> HttpResponse {
    if req
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok())
        .is_some_and(|length| length > MAX_REQUEST as u64)
    {
        return HttpResponse::PayloadTooLarge().body("Request body too large");
    }
    let payload = match payload.to_bytes_limited(MAX_REQUEST).await {
        Ok(Ok(bytes)) => bytes,
        Err(_) => return HttpResponse::PayloadTooLarge().body("Request body too large"),
        Ok(Err(_)) => return HttpResponse::BadRequest().finish(),
    };
    let access = match authenticate(&req, &state).await {
        Ok(Some(access)) => Arc::new(access),
        Ok(None) => {
            return HttpResponse::Unauthorized()
                .insert_header((
                    header::WWW_AUTHENTICATE,
                    r#"Bearer error="invalid_token", error_description="Authentication required""#,
                ))
                .json(
                    json!({"error":"invalid_token","error_description":"Authentication required"}),
                );
        }
        Err(_) => {
            tracing::warn!(stage = "mcp_authentication", category = "unavailable");
            return HttpResponse::ServiceUnavailable()
                .insert_header((header::CACHE_CONTROL, "no-store"))
                .json(json!({"error":"temporarily_unavailable","error_description":"MCP authentication is unavailable"}));
        }
    };
    if let Some(response) = transport_refusal(&req, &state) {
        return response;
    }
    let modern = req
        .headers()
        .get("Mcp-Protocol-Version")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|version| {
            !matches!(
                version,
                "2024-11-05" | "2025-03-26" | "2025-06-18" | "2025-11-25"
            )
        });
    if req.method() != Method::POST {
        return other_method(&req, &state, modern);
    }
    if !accepts(&req, "application/json", "application/*") {
        return if modern {
            HttpResponse::NotAcceptable().finish()
        } else {
            rpc_error(
                StatusCode::NOT_ACCEPTABLE,
                "Not Acceptable: Client must accept application/json",
            )
        };
    }
    if modern && serde_json::from_slice::<&serde_json::value::RawValue>(&payload).is_err() {
        return HttpResponse::BadRequest().json(json!({
            "jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": "Parse error"},
        }));
    }

    let registry = match registry() {
        Ok(registry) => registry,
        Err(error) => {
            tracing::error!(reason = %error, "invalid MCP catalogue");
            return HttpResponse::InternalServerError().finish();
        }
    };
    let (dispatch, mut requests) = mpsc::channel::<Dispatch>(1);
    let server = Firstout {
        state: state.get_ref().clone(),
        registry,
        access,
        dispatch,
        modern,
        raw_body: raw_argument_body(&payload),
    };
    // Host, origin and the Python JSON-only Accept negotiation were checked above. The
    // SDK handles both JSON-RPC dialects and emits the Streamable HTTP response.
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .with_max_request_body_bytes(MAX_REQUEST)
        .disable_allowed_hosts()
        .disable_allowed_origins();
    let service = StreamableHttpService::new(
        move || Ok(server.clone()),
        Arc::new(NeverSessionManager::default()),
        config,
    );
    let mut request = http::Request::builder()
        .method(http::Method::POST)
        .uri("/mcp")
        .header(http::header::ACCEPT, "application/json, text/event-stream")
        .header(http::header::CONTENT_TYPE, "application/json");
    for (name, value) in req.headers() {
        if name.as_str().starts_with("mcp-") || matches!(name.as_str(), "host" | "last-event-id") {
            request = request.header(name.as_str(), value.as_bytes());
        }
    }
    let Ok(request) = request.body(Full::new(payload)) else {
        return HttpResponse::BadRequest().finish();
    };
    let response = service.handle(request);
    let run_route = async {
        if let Some(request) = requests.recv().await {
            let outcome = dispatch_route(
                state.get_ref().clone(),
                &routes,
                &request.invocation,
                request.raw_body.as_deref(),
            )
            .await;
            let _ = request.response.send(outcome);
        }
    };
    // The SDK server is Send, while an Actix Service is local to this worker. Keep the
    // relay on the request future so aborting one request cannot leave an actor installed.
    pin_mut!(response, run_route);
    let response = match select(response, run_route).await {
        Either::Left((response, _)) => response,
        Either::Right(((), response)) => response.await,
    };
    let (parts, response) = response.into_parts();
    let status =
        StatusCode::from_u16(parts.status.as_u16()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let mut answer = HttpResponse::build(status);
    for (name, value) in &parts.headers {
        if let (Ok(name), Ok(value)) = (
            header::HeaderName::try_from(name.as_str()),
            header::HeaderValue::from_bytes(value.as_bytes()),
        ) {
            answer.append_header((name, value));
        }
    }
    if status == StatusCode::ACCEPTED && !parts.headers.contains_key(http::header::CONTENT_TYPE) {
        answer.content_type("application/json");
    }
    answer.streaming(response.into_data_stream())
}

fn transport_refusal(req: &HttpRequest, state: &AppState) -> Option<HttpResponse> {
    let Some((expected_host, origin)) = state.config().mcp_authority() else {
        return Some(HttpResponse::ServiceUnavailable().finish());
    };
    let host = req
        .headers()
        .get(header::HOST)
        .and_then(|value| value.to_str().ok());
    if req.method() == Method::POST
        && !req
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.to_ascii_lowercase().starts_with("application/json"))
    {
        return Some(HttpResponse::BadRequest().body("Invalid Content-Type header"));
    }
    if host != Some(expected_host) || req.headers().get_all(header::HOST).count() != 1 {
        return Some(
            HttpResponse::build(StatusCode::MISDIRECTED_REQUEST).body("Invalid Host header"),
        );
    }
    if let Some(candidate) = req.headers().get(header::ORIGIN) {
        let allowed = candidate.to_str().is_ok_and(|candidate| {
            candidate.is_empty()
                || candidate == origin
                || state.config().cors_origins.iter().any(|allowed| {
                    candidate == allowed
                        || allowed.strip_suffix(":*").is_some_and(|prefix| {
                            candidate
                                .strip_prefix(prefix)
                                .is_some_and(|rest| rest.starts_with(':'))
                        })
                })
        });
        if !allowed || req.headers().get_all(header::ORIGIN).count() != 1 {
            return Some(HttpResponse::Forbidden().body("Invalid Origin header"));
        }
    }
    None
}

fn accepts(req: &HttpRequest, kind: &str, wildcard: &str) -> bool {
    req.headers()
        .get(header::ACCEPT)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            value.split(',').any(|entry| {
                let media = entry.split(';').next().unwrap_or_default().trim();
                media.eq_ignore_ascii_case(kind)
                    || media.eq_ignore_ascii_case(wildcard)
                    || media == "*/*"
            })
        })
}

fn rpc_error(status: StatusCode, message: &str) -> HttpResponse {
    HttpResponse::build(status).json(json!({
        "jsonrpc":"2.0","id":null,"error":{"code":-32600,"message":message},
    }))
}

fn other_method(req: &HttpRequest, state: &AppState, modern: bool) -> HttpResponse {
    if modern {
        return HttpResponse::MethodNotAllowed()
            .insert_header((header::ALLOW, "POST"))
            .finish();
    }
    match *req.method() {
        Method::GET if accepts(req, "text/event-stream", "text/*") => {
            // Legacy stateless clients can hold a standalone stream, but Firstout has no
            // server-initiated events to publish. The subscription ends with this response.
            let keep_alive = stream::unfold(state.ports().clock.clone(), |clock| async {
                sleep(Duration::from_secs(15)).await;
                let timestamp = Timestamp::from(clock.now()).python_text();
                let frame = web::Bytes::from(format!(": ping - {timestamp}+00:00\r\n\r\n"));
                Some((Ok::<_, io::Error>(frame), clock))
            });
            HttpResponse::Ok()
                .content_type("text/event-stream")
                .insert_header((header::CACHE_CONTROL, "no-cache, no-transform"))
                .insert_header((header::CONNECTION, "keep-alive"))
                .insert_header(("x-accel-buffering", "no"))
                .streaming(keep_alive)
        }
        Method::GET => rpc_error(StatusCode::NOT_ACCEPTABLE, "Not Acceptable: Client must accept text/event-stream"),
        Method::DELETE => rpc_error(StatusCode::METHOD_NOT_ALLOWED, "Method Not Allowed: Session termination not supported"),
        _ => HttpResponse::MethodNotAllowed().insert_header((header::ALLOW,"GET, POST, DELETE"))
            .json(json!({"jsonrpc":"2.0","id":null,"error":{"code":-32600,"message":"Method Not Allowed"}})),
    }
}

async fn authenticate(req: &HttpRequest, state: &AppState) -> Result<Option<Access>> {
    let Some(secret) = bearer_token(req) else {
        return Ok(None);
    };
    let Some(credential) = mcp_tokens::parse_credential(state.config(), &secret)? else {
        return Ok(None);
    };
    let team = credential.team_id;
    let first = transact(state.clone(), team, move |tx| {
        let identity = mcp_tokens::clerk_identity(tx, &credential)?;
        Ok((credential, identity))
    })
    .await?;
    let (credential, Some(identity)) = first else {
        return Ok(None);
    };
    if state.config().clerk_secret_key.is_empty() {
        return Err(Error::unavailable("MCP authentication is unavailable"));
    }
    let active = clerk_active(state, &identity.0, &identity.1).await?;
    if !active {
        return Ok(None);
    }
    transact(state.clone(), team, move |tx| {
        let active = mcp_tokens::authenticate(tx, &credential, &identity)?.is_some();
        Ok(active.then_some(Access {
            credential,
            identity,
        }))
    })
    .await
}

async fn clerk_active(state: &AppState, subject: &str, organisation: &str) -> Result<bool> {
    let unavailable = || Error::unavailable("MCP authentication is unavailable");
    let started = Instant::now();
    let check = state
        .ports()
        .identity
        .mcp_staff_access_active(subject, organisation);
    let category = match timeout(PROVIDER_BUDGET, check).await {
        Ok(Ok(active)) => return Ok(active),
        Ok(Err(_)) => "provider_unavailable",
        Err(_) => "provider_timeout",
    };
    tracing::warn!(
        stage = "mcp_authentication",
        category,
        elapsed_ms = started.elapsed().as_millis() as u64
    );
    Err(unavailable())
}

async fn transact<T: Send + 'static>(
    state: AppState,
    team: Uuid,
    work: impl FnOnce(&mut crate::application::Tx<'_>) -> Result<T> + Send + 'static,
) -> Result<T> {
    web::block(move || state.tx(Some(team), work))
        .await
        .map_err(Error::internal)?
}

struct Dispatch {
    invocation: Arc<Invocation>,
    response: oneshot::Sender<RouteOutcome>,
    raw_body: Option<Arc<RawValue>>,
}

async fn dispatch_route(
    state: AppState,
    routes: &RouteService,
    call: &Invocation,
    raw_body: Option<&RawValue>,
) -> RouteOutcome {
    let Ok(route) = call.route() else {
        return RouteOutcome::unsafe_path("route");
    };
    run_route(
        route,
        &call.parsed,
        raw_body,
        Duration::from_secs(30),
        |req| async {
            let app = routes.get_or_init(|| InProcess::staff_routes(state)).await;
            let response = match app.call_as(call.actor.clone(), req).await {
                Ok(response) => response,
                Err(_) => {
                    route_diagnostic(route, "service_failed", None, None);
                    return None;
                }
            };
            let status = response.status().as_u16();
            let body = match body::to_bytes(response.into_body()).await {
                Ok(body) => body,
                Err(_) => {
                    route_diagnostic(route, "response_failed", Some(status), None);
                    return None;
                }
            };
            Some((status, body))
        },
    )
    .await
}

fn route_diagnostic(
    route: &Route,
    category: &'static str,
    status: Option<u16>,
    elapsed: Option<Duration>,
) {
    tracing::warn!(
        stage = "mcp_dispatch",
        category,
        method = route.method,
        route = route.path,
        status,
        elapsed_ms = elapsed.map(|duration| duration.as_millis() as u64),
    );
}

async fn run_route<F>(
    route: &Route,
    parsed: &Value,
    body: Option<&RawValue>,
    limit: Duration,
    send: impl FnOnce(actix_http::Request) -> F,
) -> RouteOutcome
where
    F: Future<Output = Option<(u16, web::Bytes)>>,
{
    let uri = match route_uri(route, parsed) {
        Ok(uri) => uri,
        Err(field) => return RouteOutcome::unsafe_path(&field),
    };
    let started = Instant::now();
    let request = async {
        let method = route.method.parse::<Method>().ok()?;
        let mut req = actix_web::test::TestRequest::default()
            .method(method)
            .uri(&uri);
        if let Some(body) = body
            && body.get() != "null"
        {
            req = req
                .insert_header((header::CONTENT_TYPE, "application/json"))
                .set_payload(web::Bytes::copy_from_slice(body.get().as_bytes()));
        }
        let (status, body) = send(req.to_request()).await?;
        if status >= 500 {
            route_diagnostic(route, "route_failed", Some(status), Some(started.elapsed()));
        }
        Some(route.interpret(status, &body))
    };
    match timeout(limit, request).await {
        Ok(Some(outcome)) => outcome,
        Ok(None) => route.no_answer(),
        Err(_) => {
            route_diagnostic(route, "route_timeout", None, Some(started.elapsed()));
            route.no_answer()
        }
    }
}

fn route_uri(route: &Route, parsed: &Value) -> Result<String, String> {
    let path = route.path_with(parsed)?;
    let mut url = reqwest::Url::parse("http://firstout.mcp").map_err(|_| "path".to_owned())?;
    url.set_path(&path);
    for (field, alias) in &route.query_fields {
        let item = &parsed[field];
        if item.is_null() {
            continue;
        }
        let mut query = url.query_pairs_mut();
        let values = item
            .as_array()
            .map_or_else(|| std::slice::from_ref(item), Vec::as_slice);
        for value in values {
            let encoded = value.to_string();
            query.append_pair(alias, value.as_str().unwrap_or(&encoded));
        }
    }
    Ok(url.path().to_owned()
        + &url
            .query()
            .map(|query| format!("?{query}"))
            .unwrap_or_default())
}

#[derive(Clone)]
struct Firstout {
    state: AppState,
    registry: &'static Registry,
    access: Arc<Access>,
    dispatch: mpsc::Sender<Dispatch>,
    modern: bool,
    raw_body: Option<Arc<RawValue>>,
}

fn server_meta() -> MetaObject {
    let mut meta = MetaObject::default();
    meta.insert(
        "io.modelcontextprotocol/serverInfo".to_owned(),
        json!({"name":"Firstout","version":""}),
    );
    meta
}

impl ServerHandler for Firstout {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(capabilities(false))
            .with_protocol_version(ProtocolVersion::V_2025_11_25)
            .with_server_info(Implementation::new("Firstout", ""))
            .with_instructions(INSTRUCTIONS)
    }

    async fn discover(&self, _: RequestContext<RoleServer>) -> Result<DiscoverResult, McpError> {
        let mut result =
            DiscoverResult::new(vec![ProtocolVersion::V_2026_07_28], capabilities(true))
                .with_server_info(Implementation::new("Firstout", ""));
        result.instructions = Some(INSTRUCTIONS.into());
        Ok(result)
    }

    fn get_tool(&self, name: &str) -> Option<Tool> {
        self.registry
            .tools
            .iter()
            .find(|tool| tool.name == name)
            .cloned()
    }

    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, McpError> {
        let mut result = ListToolsResult::with_all_items(self.registry.tools.clone());
        if self.modern {
            result = result.with_cache_scope(CacheScope::Private).with_ttl_ms(0);
            result.meta = Some(server_meta());
        }
        Ok(result)
    }

    async fn list_resources(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, McpError> {
        let resource = Resource::new(ACTIONS_URI, "actions")
            .with_title("Firstout actions")
            .with_description(
                "Every action your current permissions allow, grouped by sidebar tab.",
            )
            .with_mime_type("text/plain");
        let mut result = ListResourcesResult::with_all_items(vec![resource]);
        if self.modern {
            result = result.with_cache_scope(CacheScope::Private).with_ttl_ms(0);
            result.meta = Some(server_meta());
        }
        Ok(result)
    }

    async fn read_resource(
        &self,
        req: ReadResourceRequestParams,
        _: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, McpError> {
        if req.uri != ACTIONS_URI {
            return Err(McpError::invalid_params("Unknown resource", None));
        }
        let (access, registry) = (self.access.clone(), self.registry);
        let text = transact(self.state.clone(), access.credential.team_id, move |tx| {
            access.index(tx, &registry.actions)
        })
        .await
        .map_err(|error| McpError::internal_error(safe_detail(error), None))?;
        let content = ResourceContents::text(text, ACTIONS_URI);
        let mut result = ReadResourceResult::new(vec![content]);
        if self.modern {
            result = result.with_cache_scope(CacheScope::Private).with_ttl_ms(0);
            result.meta = Some(server_meta());
        }
        Ok(result.into())
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, McpError> {
        let name = request.name.as_ref();
        let arguments = Value::Object(request.arguments.unwrap_or_default());
        let mut answer = match self.tool(name, arguments).await {
            Ok(ToolAnswer::Completed(value)) => {
                let mut answer = CallToolResult::structured(value);
                if let Some(value) = &answer.structured_content
                    && let Ok(text) = serde_json::to_string_pretty(value)
                {
                    answer.content = vec![ContentBlock::text(text)];
                }
                answer
            }
            Ok(ToolAnswer::Rejected(message)) if message.starts_with("Unknown tool: ") => {
                CallToolResult::error(vec![ContentBlock::text(message)])
            }
            Ok(ToolAnswer::Rejected(message)) | Err(message) => {
                CallToolResult::error(vec![ContentBlock::text(format!(
                    "Error executing tool {name}: {message}"
                ))])
            }
            Ok(ToolAnswer::Invoke(_)) => CallToolResult::error(vec![ContentBlock::text(
                "Firstout could not complete this action. Try again later.",
            )]),
        };
        if self.modern {
            answer.meta = Some(server_meta());
        }
        Ok(answer.into())
    }

    async fn on_custom_request(
        &self,
        request: CustomRequest,
        _: RequestContext<RoleServer>,
    ) -> Result<CustomResult, McpError> {
        Err(McpError::new(
            ErrorCode::METHOD_NOT_FOUND,
            "Method not found",
            Some(json!(request.method)),
        ))
    }
}

fn capabilities(modern: bool) -> ServerCapabilities {
    let mut cap = ServerCapabilities::builder()
        .enable_prompts()
        .enable_resources()
        .enable_tools()
        .build();
    if let Some(prompts) = &mut cap.prompts {
        prompts.list_changed = Some(modern);
    }
    if let Some(resources) = &mut cap.resources {
        resources.list_changed = Some(modern);
        resources.subscribe = Some(modern);
    }
    if let Some(tools) = &mut cap.tools {
        tools.list_changed = Some(modern);
    }
    cap
}

input! {
    struct SearchRequest {
        query: String, [min_length(1), max_length(120)];
        limit: i64 = 10, [ge(1), le(25)];
        include_unit_cost: bool = false;
    }
}

input! {
    struct FindRequest {
        query: String = String::new(), [max_length(160)];
        tab: String = String::new(), [max_length(80)];
        offset: i64 = 0, [ge(0), le(10000)];
    }
}

input! {
    struct ReadRequest {
        action: String, [max_length(80)];
        arguments: Map<String, Value>;
    }
}

input! {
    struct WriteRequest {
        action: String, [max_length(80)];
        arguments: Map<String, Value>;
        request_id: Uuid;
    }
}

fn decode<T: FromInput<Inner = T>>(name: &str, arguments: &Value) -> Result<T, String> {
    let mut reader = Reader::default();
    let parsed = T::read(arguments, &mut reader, &Ok);
    reader.finish(parsed).map_err(|error| {
        let Error::Invalid(issues) = error else {
            return safe_detail(error);
        };
        let plural = if issues.len() == 1 { "" } else { "s" };
        let mut detail = format!("{} validation error{plural} for {name}Arguments", issues.len());
        for issue in issues {
            use std::fmt::Write;

            let location = issue.loc.iter()
                .map(|part| part.as_str().map_or_else(|| part.to_string(), str::to_owned))
                .collect::<Vec<_>>().join(".");
            let (input_type, input) = match &issue.input {
                crate::domain::error::IssueInput::Decoded(input) => tool_input(input),
                crate::domain::error::IssueInput::Exact(input) => {
                    let text = input.get();
                    let kind = match text.as_bytes().first() {
                        Some(b'{') => "dict",
                        Some(b'[') => "list",
                        _ => "int",
                    };
                    bounded_tool_input(kind, text.to_owned())
                }
            };
            let _ = write!(detail, "\n{location}\n  {} [type={}, input_value={input}, input_type={input_type}]\n    For further information visit https://errors.pydantic.dev/2.13/v/{}",
                issue.msg, issue.kind, issue.kind);
        }
        detail
    })
}

fn tool_input(value: &Value) -> (&'static str, String) {
    let (kind, text) = match value {
        Value::String(text) => ("str", format!("'{}'", text.escape_debug())),
        Value::Null => ("NoneType", "None".to_owned()),
        Value::Bool(value) => ("bool", if *value { "True" } else { "False" }.to_owned()),
        Value::Number(number) => (
            if number.is_f64() { "float" } else { "int" },
            number.to_string(),
        ),
        Value::Object(_) => ("dict", value.to_string()),
        Value::Array(_) => ("list", value.to_string()),
    };
    bounded_tool_input(kind, text)
}

fn bounded_tool_input(kind: &'static str, text: String) -> (&'static str, String) {
    if text.chars().count() > 50 {
        let start = text.chars().take(25).collect::<String>();
        let end = text
            .chars()
            .skip(text.chars().count() - 22)
            .collect::<String>();
        (kind, format!("{start}...{end}"))
    } else {
        (kind, text)
    }
}

fn safe_detail(error: Error) -> String {
    match error {
        Error::Refused(error) => error
            .detail
            .as_str()
            .map_or_else(|| error.detail.to_string(), str::to_owned),
        Error::Invalid(issues) => format!(
            "Invalid arguments: {}",
            issues
                .iter()
                .take(5)
                .map(|issue| {
                    let loc = issue
                        .loc
                        .iter()
                        .map(|value| {
                            value
                                .as_str()
                                .map_or_else(|| value.to_string(), str::to_owned)
                        })
                        .collect::<Vec<_>>()
                        .join(".");
                    format!("{loc} ({})", issue.kind)
                })
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Error::Internal(_) => "Firstout could not complete this action. Try again later.".into(),
    }
}

impl Firstout {
    async fn tool(&self, name: &str, arguments: Value) -> Result<ToolAnswer, String> {
        let (access, registry) = (self.access.clone(), self.registry);
        let team = access.credential.team_id;
        let state = self.state.clone();
        let answer = match name {
            "catalogue_search" => {
                let SearchRequest {
                    query,
                    limit,
                    include_unit_cost,
                } = decode(name, &arguments)?;
                if query.trim().is_empty() {
                    return Err("Enter a name, SKU code, or barcode to search".into());
                }
                transact(state, team, move |tx| {
                    access.search_catalogue(tx, query.trim(), limit, include_unit_cost)
                })
                .await
            }
            "find_actions" => {
                let FindRequest { query, tab, offset } = decode(name, &arguments)?;
                transact(state, team, move |tx| {
                    access
                        .list(tx, &registry.actions, &query, &tab, offset as usize)
                        .map(ToolAnswer::Completed)
                })
                .await
            }
            "run_read" | "run_write" => {
                let (action, arguments, id) = if name == "run_write" {
                    let WriteRequest {
                        action,
                        arguments,
                        request_id,
                    } = decode(name, &arguments)?;
                    (action, arguments, Some(request_id))
                } else {
                    let ReadRequest { action, arguments } = decode(name, &arguments)?;
                    (action, arguments, None)
                };
                let raw_body = self.raw_body.clone();
                if arguments.contains_key("body") != raw_body.is_some() {
                    return Err("Invalid arguments: body (json_invalid)".into());
                }
                transact(state, team, move |tx| {
                    access.execute(
                        tx,
                        &registry.actions,
                        &action,
                        Value::Object(arguments),
                        id,
                        raw_body.as_deref(),
                    )
                })
                .await
            }
            _ => return Ok(ToolAnswer::Rejected(format!("Unknown tool: {name}"))),
        }
        .map_err(safe_detail)?;
        let ToolAnswer::Invoke(call) = answer else {
            return Ok(answer);
        };
        let call = Arc::from(call);
        let (response, outcome) = oneshot::channel();
        self.dispatch
            .send(Dispatch {
                invocation: Arc::clone(&call),
                response,
                raw_body: self.raw_body.clone(),
            })
            .await
            .map_err(|_| "Firstout could not route this action".to_owned())?;
        let outcome = outcome
            .await
            .map_err(|_| "Firstout could not route this action".to_owned())?;
        let route = call.route().map_err(safe_detail)?.clone();
        let started = Instant::now();
        transact(self.state.clone(), team, move |tx| call.finish(tx, outcome))
            .await
            .map_err(|_| {
                route_diagnostic(
                    &route,
                    "receipt_store_failed",
                    None,
                    Some(started.elapsed()),
                );
                route.no_answer().error.unwrap_or_default()
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn body_decoder_must_match_the_registered_method_path_and_handler() {
        let document = serde_json::to_value(app::openapi()).unwrap();
        let mut models = BODY_MODELS.to_vec();
        let transfer = models
            .iter_mut()
            .find(|(method, path, handler, _)| {
                (*method, *path, *handler) == ("post", "/api/v1/transfers", "create_transfer")
            })
            .unwrap();
        transfer.2 = "another_transfer_handler";
        let error = Catalogue::from_openapi_with_inputs(&document, &models, parse_parameter)
            .err()
            .expect("stale body decoder must fail startup");
        assert!(
            error
                .to_string()
                .contains("MCP cannot find a typed body for POST /api/v1/transfers")
        );
    }

    #[test]
    fn typed_body_distinguishes_fields_with_identical_openapi_shapes() {
        use crate::api::{input::StrictInt, skus::SkuBomLineWrite, transfers::TransferLineCreate};
        use utoipa::PartialSchema;

        let strict = serde_json::to_value(StrictInt::schema_ref()).unwrap();
        let lax = serde_json::to_value(i64::schema_ref()).unwrap();
        assert_eq!(strict, lax);
        assert_eq!(
            parse_body::<i64>(&json!("10"), None).unwrap().receipt,
            json!(10)
        );
        assert_eq!(
            parse_body::<StrictInt>(&json!("10"), None).err(),
            Some(vec!["body (int_type)".to_owned()]),
        );

        let quantity = serde_json::to_value(TransferLineCreate::schema()).unwrap();
        let decimal = serde_json::to_value(SkuBomLineWrite::schema()).unwrap();
        assert_eq!(quantity["properties"]["qty"], decimal["properties"]["qty"]);
        let id = Uuid::nil();
        let quantity =
            parse_body::<TransferLineCreate>(&json!({"sku_id": id, "qty": "1"}), None).unwrap();
        let decimal =
            parse_body::<SkuBomLineWrite>(&json!({"component_sku_id": id, "qty": 1}), None)
                .unwrap();
        assert_eq!(quantity.receipt["qty"].to_string(), "1.0");
        assert_eq!(decimal.receipt["qty"], "1");
    }

    #[test]
    fn price_receipts_keep_python_decimal_scientific_text_and_scale() {
        let action = registry()
            .unwrap()
            .actions
            .get("upsert_price_list_item")
            .unwrap();
        let id = Uuid::nil();
        for (price, expected) in [
            (json!("1e2"), "1E+2"),
            (json!("100.00"), "100.00"),
            (json!("10.50"), "10.50"),
            (json!(0.0000001), "1E-7"),
            (json!("0.00000010"), "1.0E-7"),
        ] {
            let arguments =
                json!({"price_list_id": id, "body": {"sku_id": id, "unit_ex_vat": price}});
            let parsed = action.validate(&arguments).unwrap();
            assert_eq!(parsed["body"]["unit_ex_vat"], expected, "{price}");
        }
    }

    #[test]
    fn typed_map_keys_and_values_are_canonical_in_generated_receipts() {
        use crate::domain::mcp_operations::route_arguments;

        let id = Uuid::parse_str("abcdef01-abcd-4030-8000-0123456789ab").unwrap();
        let canonical = id.to_string();
        let uppercase = canonical.to_uppercase();
        let other = Uuid::nil();
        for (action, field, body, original, equivalent, changed) in [
            (
                "create_reorder_draft_po",
                "factory_unit_amounts",
                json!({"sku_ids":[id]}),
                json!({"supplier_id":other,"amount":"1e2"}),
                json!({"supplier_id":other,"amount":"1E+2"}),
                json!({"supplier_id":other,"amount":"2e2"}),
            ),
            (
                "confirm_auto_match",
                "expected_targets",
                json!({"line_ids":[id]}),
                json!({"kind":"invoice","document_id":uppercase}),
                json!({"kind":"invoice","document_id":id}),
                json!({"kind":"invoice","document_id":other}),
            ),
            (
                "create_held_sale",
                "linked_pick_ids",
                json!({"id":other,"location_id":other,"lines":[{"sku_id":id,"qty":1}]}),
                json!(uppercase),
                json!(id),
                json!(other),
            ),
        ] {
            let action = registry().unwrap().actions.get(action).unwrap();
            let parse = |key: &str, value| {
                let mut body = body.clone();
                body[field] = json!({ (key): value });
                action.validate(&json!({"body":body})).unwrap()
            };
            let first = parse(&uppercase, original);
            assert_eq!(
                first["body"][field],
                json!({ (&canonical): equivalent }),
                "{}",
                action.name
            );
            assert_eq!(
                route_arguments(&first, &[]),
                route_arguments(&parse(&canonical, equivalent), &[])
            );
            assert_ne!(
                route_arguments(&first, &[]),
                route_arguments(&parse(&canonical, changed), &[])
            );
        }
    }

    #[test]
    fn valid_uuid_aliases_match_route_order_and_distinct_keys_can_be_reordered() {
        use crate::domain::mcp_operations::route_arguments;

        let action = registry()
            .unwrap()
            .actions
            .get("create_reorder_draft_po")
            .unwrap();
        let lower = "abcdef01-abcd-4030-8000-0123456789ab";
        let upper = lower.to_uppercase();
        let other = "00000000-0000-4000-8000-000000000001";
        let project = |values: [(&str, i32); 2]| {
            let properties: serde_json::Map<_, _> = values
                .into_iter()
                .map(|(key, price)| (key.to_owned(), json!({"supplier_id":other,"amount":price})))
                .collect();
            action
                .validate(&json!({"body":{
                    "sku_ids":[lower],"factory_unit_amounts": properties,
                }}))
                .unwrap()
        };
        let last_ten = project([(&upper, 20), (lower, 10)]);
        let last_twenty = project([(lower, 10), (&upper, 20)]);
        assert_eq!(
            last_ten["body"]["factory_unit_amounts"][lower]["amount"],
            "10"
        );
        assert_eq!(
            last_twenty["body"]["factory_unit_amounts"][lower]["amount"],
            "20"
        );
        assert_ne!(
            route_arguments(&last_ten, &[]),
            route_arguments(&last_twenty, &[])
        );
        let first = project([(lower, 10), (other, 20)]);
        let reordered = project([(other, 20), (lower, 10)]);
        assert_eq!(
            route_arguments(&first, &[]),
            route_arguments(&reordered, &[])
        );
    }

    #[test]
    fn delivery_docs_keep_nonnullable_defaulted_body_and_nullable_run_control() {
        let document = serde_json::to_value(app::openapi()).unwrap();
        for (suffix, model) in [("pack", "DeliveryPack"), ("complete", "DeliveryComplete")] {
            let path = format!("/api/v1/deliveries/{{delivery_id}}/{suffix}");
            let body = &document["paths"][path]["post"]["requestBody"];
            assert_ne!(body["required"], true, "{suffix}");
            let schema = &body["content"]["application/json"]["schema"];
            assert_eq!(
                schema,
                &json!({
                    "$ref": format!("#/components/schemas/{model}"),
                    "default": {},
                })
            );
        }
        let run = registry()
            .unwrap()
            .actions
            .get("run_repeating_invoice")
            .unwrap();
        assert!(
            run.validate(&json!({"schedule_id": Uuid::nil(), "body": null}))
                .is_ok()
        );
    }

    #[actix_web::test]
    async fn test_a_parameter_value_cannot_change_which_route_is_called() {
        use actix_web::{App, test};
        use std::cell::Cell;

        let calls = Rc::new(Cell::new(0));
        let counted = calls.clone();
        let app = test::init_service(App::new().route(
            "/api/v1/skus/{sku_id}",
            web::get().to(move |req: HttpRequest| {
                let counted = counted.clone();
                async move {
                    counted.set(counted.get() + 1);
                    let query = req.query_string().to_owned();
                    HttpResponse::Ok().json(json!({"path":req.path(),"query":query}))
                }
            }),
        ))
        .await;
        let send = |req| async {
            let response = test::call_service(&app, req).await;
            let status = response.status().as_u16();
            let body = body::to_bytes(response.into_body()).await.ok()?;
            Some((status, body))
        };
        let route = Route {
            method: "GET".to_owned(),
            path: "/api/v1/skus/{sku_id}".to_owned(),
            path_fields: vec!["sku_id".into()],
            query_fields: vec![("query".into(), "q".into())],
        };
        let limit = Duration::from_secs(1);
        for segment in [
            "x/secret",
            "..",
            "../other",
            ".",
            "x?y=1",
            "x%2Fsecret",
            "x#f",
            "x\\secret",
            "",
        ] {
            let refused = run_route(&route, &json!({"sku_id":segment}), None, limit, send).await;
            assert_eq!(refused.status, Some(422));
            assert_eq!(
                refused.error.as_deref(),
                Some("Invalid arguments: sku_id (unsafe_path_value)")
            );
        }
        assert_eq!(calls.get(), 0);
        let sku_id = Uuid::new_v4();
        let query = "a/../b?c=d&q=e%2F#f";
        let result = run_route(
            &route,
            &json!({"sku_id":sku_id,"query":query}),
            None,
            limit,
            send,
        )
        .await
        .result
        .unwrap();
        assert_eq!(calls.get(), 1);
        assert_eq!(result["path"], format!("/api/v1/skus/{sku_id}"));
        let addressed = reqwest::Url::parse(&format!(
            "http://firstout.mcp/?{}",
            result["query"].as_str().unwrap()
        ))
        .unwrap();
        assert_eq!(
            addressed.query_pairs().collect::<Vec<_>>(),
            [("q".into(), query.into())]
        );
    }

    #[actix_web::test]
    async fn an_unanswered_route_has_a_bounded_unknown_outcome() {
        let route = Route {
            method: "POST".to_owned(),
            path: "/api/v1/suppliers".to_owned(),
            path_fields: Vec::new(),
            query_fields: Vec::new(),
        };
        let limit = Duration::from_millis(5);
        let crashed = run_route(&route, &json!({}), None, limit, |_| async { None }).await;
        let slow = run_route(&route, &json!({}), None, limit, |_| async {
            std::future::pending::<Option<(u16, web::Bytes)>>().await
        })
        .await;
        for outcome in [crashed, slow] {
            assert_eq!(outcome.audit, "failed");
            assert_eq!(outcome.status, None);
            assert_eq!(outcome.error, route.no_answer().error);
        }
    }

    #[actix_web::test]
    async fn dispatch_preserves_exact_json_number_tokens_from_the_mcp_envelope() {
        use actix_web::{App, test};

        let payload = br#"{"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"run_write","arguments":{"action":"fixture","arguments":{"body":{"amount":1.1475999999999999e2,"count":18446744073709551617,"zero":-0.00}}}}}"#;
        let raw = raw_argument_body(payload).unwrap();
        let exact = r#"{"amount":1.1475999999999999e2,"count":18446744073709551617,"zero":-0.00}"#;
        assert_eq!(raw.get(), exact);
        let explicit = br#"{"params":{"arguments":{"arguments":{"body":null}}}}"#;
        let absent = br#"{"params":{"arguments":{"arguments":{}}}}"#;
        assert_eq!(raw_argument_body(explicit).unwrap().get(), "null");
        assert!(raw_argument_body(absent).is_none());
        let app = test::init_service(App::new().route(
            "/fixture",
            web::post().to(|body: web::Bytes| async move {
                HttpResponse::Ok().json(json!({"raw": std::str::from_utf8(&body).unwrap()}))
            }),
        ))
        .await;
        let route = Route {
            method: "POST".into(),
            path: "/fixture".into(),
            path_fields: Vec::new(),
            query_fields: Vec::new(),
        };
        let outcome = run_route(
            &route,
            &json!({}),
            Some(&raw),
            Duration::from_secs(1),
            |request| async {
                let response = test::call_service(&app, request).await;
                Some((response.status().as_u16(), test::read_body(response).await))
            },
        )
        .await;
        assert_eq!(outcome.result.unwrap()["raw"], exact);
    }

    #[test]
    fn raw_mcp_body_uses_the_last_decoded_member_even_with_an_escape() {
        let valid_first = br#"{"params":{"arguments":{"arguments":{"body":{"qty":1},"b\u006fdy":{"qty":18446744073709551617}}}}}"#;
        let valid_last = br#"{"params":{"arguments":{"arguments":{"b\u006fdy":{"qty":18446744073709551617},"body":{"qty":1}}}}}"#;
        assert_eq!(
            raw_argument_body(valid_first).unwrap().get(),
            r#"{"qty":18446744073709551617}"#,
        );
        assert_eq!(raw_argument_body(valid_last).unwrap().get(), r#"{"qty":1}"#);
    }

    #[actix_web::test]
    async fn dispatch_diagnostics_keep_status_and_template_without_request_data() {
        use std::{io::Write, sync::Mutex};
        use tracing::instrument::WithSubscriber;
        use tracing_subscriber::{Layer, filter::filter_fn, layer::SubscriberExt};

        #[derive(Clone, Default)]
        struct Log(Arc<Mutex<Vec<u8>>>);
        impl Write for Log {
            fn write(&mut self, data: &[u8]) -> io::Result<usize> {
                self.0.lock().unwrap().write(data)
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let log = Log::default();
        let writer = log.clone();
        let subscriber = tracing_subscriber::registry().with(
            tracing_subscriber::fmt::layer()
                .json()
                .with_writer(move || writer.clone())
                .with_filter(filter_fn(|metadata| {
                    metadata.target() != "rmcp" && !metadata.target().starts_with("rmcp::")
                })),
        );
        let route = Route {
            method: "PUT".into(),
            path: "/api/v1/suppliers/{supplier_id}".into(),
            path_fields: vec!["supplier_id".into()],
            query_fields: Vec::new(),
        };
        let parsed = json!({"supplier_id": "fixture-resource-sentinel"});
        let body =
            serde_json::value::to_raw_value(&json!({"name": "fixture-argument-sentinel"})).unwrap();
        run_route(
            &route,
            &parsed,
            Some(&body),
            Duration::from_secs(1),
            |_| async {
                tracing::trace!(target: "rmcp::service", "fixture-credential-sentinel");
                Some((500, web::Bytes::from_static(b"fixture-response-sentinel")))
            },
        )
        .with_subscriber(subscriber)
        .await;
        let bytes = log.0.lock().unwrap();
        let line = std::str::from_utf8(&bytes).unwrap();
        assert!(!line.contains("sentinel"), "{line}");
        let event: Value = serde_json::from_str(line).unwrap();
        assert_eq!(event["fields"]["stage"], "mcp_dispatch");
        assert_eq!(event["fields"]["category"], "route_failed");
        assert_eq!(event["fields"]["route"], route.path);
        assert!(event["fields"]["elapsed_ms"].is_u64(), "{event}");
        assert!(event["fields"].get("status").is_some(), "{event}");
    }
}
