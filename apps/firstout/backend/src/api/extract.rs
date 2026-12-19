//! Request parts as FastAPI treats them: malformed JSON is refused at once, everything
//! else only after the caller has been authorised, with all faults in one list.
//!
//! `Json`, `Path`, `Query` and `Form` only collect raw values. Pass them, alone or as a
//! tuple in the order path, query, body, to `Staff::run` and the like.

use std::marker::PhantomData;

use actix_web::{
    FromRequest, HttpMessage, HttpRequest, dev::Payload, http::header::CONTENT_TYPE, web::Bytes,
};
use futures_util::{StreamExt, future::LocalBoxFuture};
use serde_json::{Map, Value, json};

use super::input::{Fault, FromInput, Reader, ge, le};
use crate::domain::{
    error::{Error, Issue, Result},
    page::PageParams,
    text::strip,
};

/// The largest request body. Each upload route has its own, smaller limit.
const MAX_BODY: usize = 64 * 1024 * 1024;

/// Raw request values that can be validated later.
pub trait Input: Send + 'static {
    type Out: Send + 'static;
    fn read(self, reader: &mut Reader) -> Option<Self::Out>;
}

pub fn validate<I: Input>(input: I) -> Result<I::Out> {
    let mut reader = Reader::default();
    let value = input.read(&mut reader);
    reader.finish(value)
}

macro_rules! tuple_input {
    ($($name:ident),*) => {
        impl<$($name: Input),*> Input for ($($name,)*) {
            type Out = ($($name::Out,)*);

            #[allow(non_snake_case, unused_variables)] // The names are the type parameters.
            fn read(self, reader: &mut Reader) -> Option<Self::Out> {
                let ($($name,)*) = self;
                // Read all before giving up, so every fault is listed.
                $(let $name = $name.read(reader);)*
                Some(($($name?,)*))
            }
        }
    };
}

tuple_input!();
tuple_input!(A, B);
tuple_input!(A, B, C);

/// A JSON body.
pub struct Json<T> {
    value: Value,
    shape: PhantomData<fn() -> T>,
}

impl<T: FromInput<Inner = T> + Send + 'static> Input for Json<T> {
    type Out = T;

    fn read(self, reader: &mut Reader) -> Option<T> {
        reader.within("body", |reader| {
            if self.value.is_null() {
                reader.refuse(&Value::Null, Fault::new("missing", "Field required"));
                return None;
            }
            T::read(&self.value, reader, &Ok)
        })
    }
}

/// A JSON body that may be left out: `body: Optional[X] = None`.
impl<T: FromInput<Inner = T> + Send + 'static> Input for Option<Json<T>> {
    type Out = Option<T>;

    fn read(self, reader: &mut Reader) -> Option<Option<T>> {
        match self {
            Some(body) if !body.value.is_null() => body.read(reader).map(Some),
            _ => Some(None),
        }
    }
}

impl<T: 'static> FromRequest for Json<T> {
    type Error = Error;
    type Future = LocalBoxFuture<'static, Result<Self>>;

    fn from_request(req: &HttpRequest, payload: &mut Payload) -> Self::Future {
        let is_json = is_json(req.content_type());
        let payload = payload.take();
        Box::pin(async move {
            let body = read_body(payload).await?;
            Ok(Self {
                value: parse_body(&body, is_json)?,
                shape: PhantomData,
            })
        })
    }
}

/// `application/json` and `application/*+json`.
fn is_json(content_type: &str) -> bool {
    let kind = content_type.trim().to_ascii_lowercase();
    kind == "application/json" || (kind.starts_with("application/") && kind.ends_with("+json"))
}

fn parse_body(body: &[u8], is_json: bool) -> Result<Value> {
    if body.is_empty() {
        return Ok(Value::Null);
    }
    if !is_json {
        return Ok(Value::String(String::from_utf8_lossy(body).into_owned()));
    }
    serde_json::from_slice(body).map_err(|cause| {
        // serde counts columns from one, except past the end.
        let column = if cause.is_eof() {
            cause.column()
        } else {
            cause.column().saturating_sub(1)
        };
        let before: usize = body
            .split(|byte| *byte == b'\n')
            .take(cause.line() - 1)
            .map(|line| line.len() + 1)
            .sum();
        Error::Invalid(vec![Issue {
            kind: "json_invalid".into(),
            loc: vec![json!("body"), json!(before + column)],
            msg: "JSON decode error".into(),
            input: json!({}),
            // serde's words, not Python's: only a person reads this one.
            ctx: Some(json!({"error": cause.to_string()})),
        }])
    })
}

/// The whole body, for routes that check a signature over it.
pub async fn read_body(mut payload: Payload) -> Result<Bytes> {
    let mut body = actix_web::web::BytesMut::new();
    while let Some(chunk) = payload.next().await {
        let chunk = chunk.map_err(|_| Error::validation("There was an error parsing the body"))?;
        if body.len() + chunk.len() > MAX_BODY {
            return Err(Error::validation("The request body is too large"));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body.freeze())
}

/// Path parameters: one value, or a tuple in path order.
pub struct Path<T> {
    segments: Vec<(String, String)>,
    shape: PhantomData<fn() -> T>,
}

impl<T: 'static> FromRequest for Path<T> {
    type Error = Error;
    type Future = std::future::Ready<Result<Self>>;

    fn from_request(req: &HttpRequest, _: &mut Payload) -> Self::Future {
        let segments = req.match_info().iter();
        std::future::ready(Ok(Self {
            segments: segments
                .map(|(name, value)| (name.to_owned(), value.to_owned()))
                .collect(),
            shape: PhantomData,
        }))
    }
}

pub trait PathShape: Sized {
    fn read(segments: &[(String, String)], reader: &mut Reader) -> Option<Self>;
}

impl<T: FromInput<Inner = T>> PathShape for T {
    fn read(segments: &[(String, String)], reader: &mut Reader) -> Option<T> {
        let (name, value) = segments.first()?;
        reader.within(name.as_str(), |reader| T::read(&json!(value), reader, &Ok))
    }
}

impl<A: PathShape, B: PathShape> PathShape for (A, B) {
    fn read(segments: &[(String, String)], reader: &mut Reader) -> Option<Self> {
        let first = A::read(segments, reader);
        let second = B::read(segments.get(1..)?, reader);
        Some((first?, second?))
    }
}

impl<A: PathShape, B: PathShape, C: PathShape> PathShape for (A, B, C) {
    fn read(segments: &[(String, String)], reader: &mut Reader) -> Option<Self> {
        let first = A::read(segments, reader);
        let rest = <(B, C)>::read(segments.get(1..)?, reader);
        let (second, third) = rest?;
        Some((first?, second, third))
    }
}

impl<T: PathShape + Send + 'static> Input for Path<T> {
    type Out = T;

    fn read(self, reader: &mut Reader) -> Option<T> {
        reader.within("path", |reader| T::read(&self.segments, reader))
    }
}

/// Query parameters as an `input!` struct. Repeated keys fill `Vec` fields; elsewhere the
/// last one counts.
pub struct Query<T> {
    pairs: Vec<(String, String)>,
    shape: PhantomData<fn() -> T>,
}

impl<T: 'static> FromRequest for Query<T> {
    type Error = Error;
    type Future = std::future::Ready<Result<Self>>;

    fn from_request(req: &HttpRequest, _: &mut Payload) -> Self::Future {
        std::future::ready(Ok(Self {
            pairs: form_pairs(req.query_string()),
            shape: PhantomData,
        }))
    }
}

pub(super) fn form_pairs(encoded: &str) -> Vec<(String, String)> {
    let address = reqwest::Url::parse("http://query").map(|mut url| {
        url.set_query(Some(encoded));
        url
    });
    address
        .iter()
        .flat_map(|url| url.query_pairs())
        .map(|(name, value)| (name.into_owned(), value.into_owned()))
        .collect()
}

/// A struct read from text pairs rather than from a JSON object.
pub trait FromPairs: FromInput<Inner = Self> {
    /// The fields that collect every value of their key.
    const MANY_FIELDS: &'static [(&'static str, bool)];

    fn from_pairs(
        section: &str,
        pairs: Vec<(String, String)>,
        reader: &mut Reader,
    ) -> Option<Self> {
        let mut object = Map::new();
        for (name, value) in pairs {
            let many = Self::MANY_FIELDS
                .iter()
                .any(|(field, many)| *many && field.trim_start_matches("r#") == name);
            if many {
                let list = object.entry(name).or_insert_with(|| json!([]));
                if let Value::Array(items) = list {
                    items.push(Value::String(value));
                }
            } else {
                object.insert(name, Value::String(value));
            }
        }
        let mut found = Reader::default();
        let object = Value::Object(object);
        let value = found.within(section, |reader| Self::read(&object, reader, &Ok));
        // FastAPI reads each parameter alone, so a missing one has no surrounding object.
        reader.absorb(found, |issue| {
            if issue.kind == "missing" && issue.loc.len() == 2 {
                issue.input = Value::Null;
            }
        });
        value
    }
}

impl<T: FromPairs + Send + 'static> Input for Query<T> {
    type Out = T;

    fn read(self, reader: &mut Reader) -> Option<T> {
        T::from_pairs("query", self.pairs, reader)
    }
}

/// A received file. `data` is held in memory, up to the body limit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Upload {
    pub filename: String,
    pub content_type: Option<String>,
    pub data: Vec<u8>,
}

/// The files of a form by field name.
#[derive(Debug, Default)]
pub struct Uploads(Vec<(String, Upload)>);

impl Uploads {
    pub fn take(&mut self, name: &str) -> Option<Upload> {
        let index = self.0.iter().position(|(field, _)| field == name)?;
        Some(self.0.swap_remove(index).1)
    }

    /// Every file of a `list[UploadFile]` field.
    pub fn take_all(&mut self, name: &str) -> Vec<Upload> {
        let (wanted, rest) = std::mem::take(&mut self.0)
            .into_iter()
            .partition(|(field, _)| field == name);
        self.0 = rest;
        let wanted: Vec<(String, Upload)> = wanted;
        wanted.into_iter().map(|(_, upload)| upload).collect()
    }
}

crate::input! {
    /// Python's `Depends(get_page_params)`.
    #[derive(Debug)]
    pub struct PageQuery {
        pub limit: i64 = 50, [ge(1), le(100)];
        pub offset: i64 = 0, [ge(0)];
        pub q: Option<String> = None;
    }
}

impl From<PageQuery> for PageParams {
    fn from(query: PageQuery) -> Self {
        Self {
            limit: query.limit,
            offset: query.offset,
            q: query
                .q
                .map(|text| strip(&text).to_owned())
                .filter(|text| !text.is_empty()),
        }
    }
}

/// The text fields of a form as an `input!` struct; its files arrive beside it.
pub trait FormFields: FromPairs {
    /// `UploadFile = File(...)` parameters.
    const REQUIRED_FILES: &'static [&'static str] = &[];
}

/// A multipart or URL-encoded form. Reads into `(T, Uploads)`.
pub struct Form<T> {
    pairs: Vec<(String, String)>,
    uploads: Uploads,
    shape: PhantomData<fn() -> T>,
}

impl<T: 'static> FromRequest for Form<T> {
    type Error = Error;
    type Future = LocalBoxFuture<'static, Result<Self>>;

    fn from_request(req: &HttpRequest, payload: &mut Payload) -> Self::Future {
        Self::collect(req, payload.take(), false)
    }
}

impl<T: 'static> Form<T> {
    /// Uses the common parsing rules with the tighter shape of a single-image form.
    pub(super) fn collect_photo(
        req: &HttpRequest,
        payload: Payload,
    ) -> LocalBoxFuture<'static, Result<Self>> {
        Self::collect(req, payload, true)
    }

    fn collect(
        req: &HttpRequest,
        payload: Payload,
        photo: bool,
    ) -> LocalBoxFuture<'static, Result<Self>> {
        let headers = req.headers().clone();
        Box::pin(async move {
            let kind = headers
                .get(CONTENT_TYPE)
                .and_then(|value| value.to_str().ok())
                .unwrap_or_default();
            let (pairs, uploads) = if kind.starts_with("multipart/form-data") {
                read_multipart(actix_multipart::Multipart::new(&headers, payload), photo).await?
            } else {
                let body = read_body(payload).await?;
                (
                    form_pairs(&String::from_utf8_lossy(&body)),
                    Uploads::default(),
                )
            };
            Ok(Self {
                pairs,
                uploads,
                shape: PhantomData,
            })
        })
    }
}

async fn read_multipart(
    mut form: actix_multipart::Multipart,
    photo: bool,
) -> Result<(Vec<(String, String)>, Uploads)> {
    let broken = || Error::validation("There was an error parsing the body");
    let (mut pairs, mut uploads, mut total) = (Vec::new(), Vec::new(), 0);
    while let Some(field) = form.next().await {
        if photo && pairs.len() + uploads.len() >= 16 {
            return Err(Error::validation("The photo form has too many fields"));
        }
        let mut field = field.map_err(|_| broken())?;
        let name = field.name().unwrap_or_default().to_owned();
        let filename = field
            .content_disposition()
            .and_then(|value| value.get_filename())
            .map(str::to_owned);
        let mut data = Vec::new();
        while let Some(chunk) = field.next().await {
            let chunk = chunk.map_err(|_| broken())?;
            total += chunk.len();
            if total > MAX_BODY {
                return Err(Error::validation("The request body is too large"));
            }
            if photo && filename.is_none() && data.len() + chunk.len() > 8 * 1024 {
                return Err(Error::validation("A photo form text field is too large"));
            }
            if photo {
                let needed = data.len() + chunk.len();
                if needed > data.capacity() {
                    let reserved = needed.next_power_of_two().min(MAX_BODY);
                    data.try_reserve_exact(reserved - data.len())
                        .map_err(Error::internal)?;
                }
            }
            data.extend_from_slice(&chunk);
        }
        match filename {
            Some(filename) => uploads.push((
                name,
                Upload {
                    filename,
                    content_type: field.content_type().map(ToString::to_string),
                    data,
                },
            )),
            None => pairs.push((name, String::from_utf8_lossy(&data).into_owned())),
        }
    }
    Ok((pairs, Uploads(uploads)))
}

impl<T: FormFields + Send + 'static> Input for Form<T> {
    type Out = (T, Uploads);

    fn read(self, reader: &mut Reader) -> Option<Self::Out> {
        // FastAPI takes an empty form value for an absent one.
        let pairs = self
            .pairs
            .iter()
            .filter(|(_, value)| !value.is_empty())
            .cloned()
            .collect();
        let fields = T::from_pairs("body", pairs, reader);
        let mut complete = true;
        for name in T::REQUIRED_FILES {
            if self.uploads.0.iter().any(|(field, _)| field == name) {
                continue;
            }
            complete = false;
            let text = self.pairs.iter().find(|(field, _)| field == name);
            let (input, fault) = match text {
                Some((_, value)) => (
                    json!(value),
                    Fault::value_error("Expected UploadFile, received: <class 'str'>"),
                ),
                None => (Value::Null, Fault::new("missing", "Field required")),
            };
            reader.within("body", |reader| {
                reader.within(*name, |reader| reader.refuse(&input, fault))
            });
        }
        complete.then_some((fields?, self.uploads))
    }
}

#[cfg(test)]
mod tests {
    use actix_web::test::TestRequest;
    use uuid::Uuid;

    use super::*;

    crate::input! {
        #[derive(Debug)]
        struct Filter {
            limit: i64 = 50, [ge(1), le(100)];
            ids: Vec<Uuid> = vec![];
            need: String;
        }
    }

    fn issues<T>(result: Result<T>) -> Value {
        match result {
            Err(Error::Invalid(issues)) => serde_json::to_value(issues).unwrap(),
            _ => panic!("expected a 422"),
        }
    }

    async fn query(address: &str) -> Query<Filter> {
        Query::extract(&TestRequest::with_uri(address).to_http_request())
            .await
            .unwrap()
    }

    #[actix_web::test]
    async fn path_and_query_faults_share_one_list() {
        let path = Path::<Uuid> {
            segments: vec![("pid".into(), "x".into())],
            shape: PhantomData,
        };
        let got = issues(validate((path, query("/q?limit=0").await)));
        let places: Vec<&Value> = got
            .as_array()
            .unwrap()
            .iter()
            .map(|issue| &issue["loc"])
            .collect();
        assert_eq!(
            places,
            [
                &json!(["path", "pid"]),
                &json!(["query", "limit"]),
                &json!(["query", "need"])
            ]
        );
        assert_eq!(got[1]["input"], "0");
        assert_eq!(got[2]["input"], Value::Null);
    }

    #[actix_web::test]
    async fn repeated_keys_fill_lists_and_otherwise_the_last_counts() {
        let id = Uuid::nil();
        let filter =
            validate(query(&format!("/q?need=&limit=1&limit=2&ids={id}&ids={id}")).await).unwrap();
        assert_eq!(
            (filter.need.as_str(), filter.limit, filter.ids.len()),
            ("", 2, 2)
        );
        let got = issues(validate(query("/q?need=1&ids=x&ids=y").await));
        assert_eq!(got[1]["loc"], json!(["query", "ids", 1]));
    }

    #[test]
    fn malformed_json_says_where() {
        let got = issues(parse_body(br#"{"name":"a","n":1"#, true));
        assert_eq!(
            (&got[0]["type"], &got[0]["loc"]),
            (&json!("json_invalid"), &json!(["body", 17]))
        );
        assert_eq!(parse_body(b"plain", false).unwrap(), json!("plain"));
    }

    #[actix_web::test]
    async fn page_queries_have_fastapis_defaults_and_bounds() {
        let read = |address: &'static str| async move {
            let request = TestRequest::with_uri(address).to_http_request();
            validate(Query::<PageQuery>::extract(&request).await.unwrap()).map(PageParams::from)
        };
        let default = PageParams {
            limit: 50,
            offset: 0,
            q: None,
        };
        assert_eq!(read("/x?q=%20").await.unwrap(), default);
        assert_eq!(
            read("/x?q=%20sofa%20").await.unwrap().q.as_deref(),
            Some("sofa")
        );
        assert!(read("/x?limit=101").await.is_err());
    }

    crate::input! {
        #[derive(Debug)]
        struct Landing {
            invoice: String;
            copies: i64 = 1;
        }
    }

    impl FormFields for Landing {
        const REQUIRED_FILES: &'static [&'static str] = &["scan"];
    }

    async fn form(parts: &str) -> Result<(Landing, Uploads)> {
        let body = parts.replace('|', "\r\n");
        let (request, mut payload) = TestRequest::post()
            .insert_header((CONTENT_TYPE, "multipart/form-data; boundary=b"))
            .set_payload(body)
            .to_http_parts();
        validate(
            Form::<Landing>::from_request(&request, &mut payload)
                .await
                .unwrap(),
        )
    }

    #[actix_web::test]
    async fn forms_read_fields_and_files_and_report_both() {
        let scan = "--b|Content-Disposition: form-data; name=\"scan\"; filename=\"a.pdf\"|Content-Type: application/pdf||%PDF|";
        let invoice = "--b|Content-Disposition: form-data; name=\"invoice\"||INV-1|";
        let (fields, mut uploads) = form(&format!("{invoice}{scan}--b--|")).await.unwrap();
        assert_eq!((fields.invoice.as_str(), fields.copies), ("INV-1", 1));
        let file = uploads.take("scan").unwrap();
        assert_eq!(
            (file.filename.as_str(), file.data.as_slice()),
            ("a.pdf", b"%PDF".as_slice())
        );
        assert_eq!(file.content_type.as_deref(), Some("application/pdf"));

        // FastAPI takes an empty field for an absent one, and text is not a file.
        let empty = "--b|Content-Disposition: form-data; name=\"invoice\"|||";
        let text = "--b|Content-Disposition: form-data; name=\"scan\"||str|";
        let got = issues(form(&format!("{empty}{text}--b--|")).await);
        assert_eq!(
            (&got[0]["type"], &got[0]["loc"]),
            (&json!("missing"), &json!(["body", "invoice"]))
        );
        assert_eq!(
            got[1]["msg"],
            "Value error, Expected UploadFile, received: <class 'str'>"
        );
        let got = issues(form(&format!("{invoice}--b--|")).await);
        assert_eq!(
            got,
            json!([{"type": "missing", "loc": ["body", "scan"], "msg": "Field required", "input": null}])
        );
    }
}
