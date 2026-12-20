//! An HTTP client that calls the app in-process, like httpx's `ASGITransport`.

use actix_web::{
    body::to_bytes,
    http::{Method, StatusCode, header::HeaderMap},
    test::TestRequest,
    web::Bytes,
};
use firstout_backend::{
    api::reply::RequiredPermissions, app::InProcess, domain::identity::McpActor,
};
use serde_json::Value;

/// A caller with their own headers and cookies. Clone it for a second one.
#[derive(Clone)]
pub struct Client {
    app: InProcess,
    headers: Vec<(String, String)>,
    cookies: Vec<(String, String)>,
    actor: Option<McpActor>,
}

impl Client {
    pub fn new(app: InProcess) -> Self {
        Self {
            app,
            headers: vec![("host".into(), "test".into())],
            cookies: Vec::new(),
            actor: None,
        }
    }

    /// The same client with a header set on every request.
    pub fn with_header(mut self, name: &str, value: &str) -> Self {
        self.headers
            .retain(|(known, _)| !known.eq_ignore_ascii_case(name));
        self.headers.push((name.to_owned(), value.to_owned()));
        self
    }

    pub fn with_bearer(self, token: &str) -> Self {
        self.with_header("Authorization", &format!("Bearer {token}"))
    }

    pub fn without_header(mut self, name: &str) -> Self {
        self.headers
            .retain(|(known, _)| !known.eq_ignore_ascii_case(name));
        self
    }

    pub fn with_cookie(mut self, name: &str, value: &str) -> Self {
        self.cookies.push((name.to_owned(), value.to_owned()));
        self
    }

    /// Python's `with mcp_actor(...)`: in-process calls as a colleague, without a token.
    pub fn acting_as(mut self, actor: McpActor) -> Self {
        self.actor = Some(actor);
        self
    }

    pub async fn get(&self, path: &str) -> Response {
        self.request(Method::GET, path).send().await
    }

    pub async fn post(&self, path: &str, body: Value) -> Response {
        self.request(Method::POST, path).json(body).send().await
    }

    pub async fn patch(&self, path: &str, body: Value) -> Response {
        self.request(Method::PATCH, path).json(body).send().await
    }

    pub async fn put(&self, path: &str, body: Value) -> Response {
        self.request(Method::PUT, path).json(body).send().await
    }

    pub async fn delete(&self, path: &str) -> Response {
        self.request(Method::DELETE, path).send().await
    }

    /// Anything else: headers, query parameters, forms, files.
    pub fn request(&self, method: Method, path: &str) -> Request {
        Request {
            client: self.clone(),
            method,
            path: path.to_owned(),
            body: Body::Empty,
        }
    }
}

enum Body {
    Empty,
    Bytes(String, Vec<u8>),
}

#[must_use = "call .send().await"]
pub struct Request {
    client: Client,
    method: Method,
    path: String,
    body: Body,
}

const BOUNDARY: &str = "firstout-test-boundary";

impl Request {
    pub fn header(mut self, name: &str, value: &str) -> Self {
        self.client = self.client.with_header(name, value);
        self
    }

    /// Encodes and appends query parameters.
    pub fn query(mut self, pairs: &[(&str, &str)]) -> Self {
        let mut url = reqwest::Url::parse("http://test").unwrap();
        url.query_pairs_mut().extend_pairs(pairs);
        let joint = if self.path.contains('?') { '&' } else { '?' };
        self.path = format!("{}{joint}{}", self.path, url.query().unwrap_or_default());
        self
    }

    pub fn json(mut self, body: Value) -> Self {
        self.body = Body::Bytes("application/json".into(), body.to_string().into_bytes());
        self
    }

    pub fn bytes(mut self, content_type: &str, body: impl Into<Vec<u8>>) -> Self {
        self.body = Body::Bytes(content_type.into(), body.into());
        self
    }

    /// httpx's `data=` and `files=`: each file is (field, filename, content type, bytes).
    pub fn multipart(mut self, data: &[(&str, &str)], files: &[(&str, &str, &str, &[u8])]) -> Self {
        let mut body = Vec::new();
        for (name, value) in data {
            body.extend(format!("--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").bytes());
        }
        for (name, filename, content_type, bytes) in files {
            body.extend(
                format!(
                    "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{name}\"; filename=\"{filename}\"\r\n\
                     Content-Type: {content_type}\r\n\r\n"
                )
                .bytes(),
            );
            body.extend_from_slice(bytes);
            body.extend(b"\r\n");
        }
        body.extend(format!("--{BOUNDARY}--\r\n").bytes());
        self.body = Body::Bytes(format!("multipart/form-data; boundary={BOUNDARY}"), body);
        self
    }

    pub async fn send(self) -> Response {
        let mut request = TestRequest::with_uri(&self.path).method(self.method);
        if let Body::Bytes(content_type, bytes) = self.body {
            if !content_type.is_empty() {
                request = request.insert_header(("content-type", content_type));
            }
            request = request.set_payload(bytes);
        }
        for (name, value) in &self.client.headers {
            request = request.insert_header((name.as_str(), value.as_str()));
        }
        if !self.client.cookies.is_empty() {
            let pairs: Vec<String> = self
                .client
                .cookies
                .iter()
                .map(|(name, value)| format!("{name}={value}"))
                .collect();
            request = request.append_header(("cookie", pairs.join("; ")));
        }
        let request = request.to_request();
        let answer = match self.client.actor {
            Some(actor) => self.client.app.call_as(actor, request).await,
            None => self.client.app.call(request).await,
        };
        let response = answer.map_or_else(
            |error| error.error_response(),
            |answer| answer.into_parts().1,
        );
        let required = response.extensions().get::<RequiredPermissions>().copied();
        Response {
            status: response.status(),
            headers: response.headers().clone(),
            required_permissions: required.map(|required| required.0),
            body: to_bytes(response.into_body()).await.unwrap_or_default(),
        }
    }
}

pub struct Response {
    status: StatusCode,
    headers: HeaderMap,
    body: Bytes,
    /// The keys a 403 asked for, when the permission check refused.
    pub required_permissions: Option<&'static [&'static str]>,
}

impl Response {
    pub fn status(&self) -> u16 {
        self.status.as_u16()
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    pub fn bytes(&self) -> &[u8] {
        &self.body
    }

    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body)
            .unwrap_or_else(|cause| panic!("{cause}: {}", self.text()))
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(|value| value.to_str().unwrap())
    }

    /// Asserts the status and returns the JSON body, `null` when there is none.
    #[track_caller]
    pub fn expect(&self, status: u16) -> Value {
        assert_eq!(self.status(), status, "{}", self.text());
        if self.body.is_empty() {
            Value::Null
        } else {
            self.json()
        }
    }

    /// The `detail` of an error answer as text.
    #[track_caller]
    pub fn detail(&self) -> String {
        match &self.json()["detail"] {
            Value::String(text) => text.clone(),
            other => other.to_string(),
        }
    }
}
