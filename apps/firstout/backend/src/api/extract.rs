//! Request parts as FastAPI treats them: malformed JSON is refused at once, everything
//! else only after the caller has been authorised, with all faults in one list.
//!
//! `Json`, `Path`, `Query` and `Form` only collect raw values. Pass them, alone or as a
//! tuple in the order path, query, body, to `Staff::run` and the like.

mod json_diagnostic;

use std::{
    cell::{Cell, RefCell},
    marker::PhantomData,
    pin::Pin,
    rc::Rc,
    task::{Context, Poll},
};

use actix_web::{
    FromRequest, HttpMessage, HttpRequest,
    dev::Payload,
    error::PayloadError,
    http::header::{CONTENT_LENGTH, CONTENT_TYPE, HeaderMap},
    mime,
    web::Bytes,
};
use chrono::{DateTime, Utc};
use futures_util::{Stream, StreamExt, future::LocalBoxFuture, stream};
use serde_json::{Map, Value, json};

use super::input::{Fault, FromInput, Reader, WideIntegers, ge, le};
use crate::domain::{
    error::{Error, Issue, Result},
    page::PageParams,
    stored_files::MAX_PHOTO_INPUT_BYTES,
    text::strip,
};

/// The largest request body. Each upload route has its own, smaller limit.
const MAX_BODY: usize = 64 * 1024 * 1024;

// Starlette's multipart defaults. Smaller file size limits belong to the upload use case.
const MAX_FORM_PARTS_OF_EACH_KIND: usize = 1000;
const MAX_FORM_TEXT: usize = 1024 * 1024;

const PHOTO_FORM_PARTS: usize = 16;
const PHOTO_FORM_TEXT: usize = 8 * 1024;
const PHOTO_MULTIPART_WIRE: usize = MAX_PHOTO_INPUT_BYTES + 64 * 1024;
const MULTIPART_METADATA: usize = 16 * 1024;
const MULTIPART_CHUNK: usize = 4 * 1024;
const PHOTO_FILE_SLACK: usize = 64 * 1024;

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

/// An input read at a known time, for the rules that compare a date with now.
pub struct At<I> {
    pub now: DateTime<Utc>,
    pub input: I,
}

impl<I: Input> Input for At<I> {
    type Out = I::Out;

    fn read(self, reader: &mut Reader) -> Option<I::Out> {
        reader.now = self.now;
        self.input.read(reader)
    }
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
    body: DecodedBody,
    shape: PhantomData<fn() -> T>,
}

impl<T: FromInput<Inner = T> + Send + 'static> Input for Json<T> {
    type Out = T;

    fn read(self, reader: &mut Reader) -> Option<T> {
        reader.with_body(self.body.wide, |reader| {
            if self.body.value.is_null() {
                reader.refuse(&Value::Null, Fault::new("missing", "Field required"));
                return None;
            }
            T::read(&self.body.value, reader, &Ok)
        })
    }
}

/// A missing body or a JSON null is allowed. Malformed JSON and payload errors
/// are returned to Actix. Its blanket `Option<T>` extractor would swallow them.
pub struct OptionalJson<T>(Json<T>);

impl<T: FromInput<Inner = T> + Send + 'static> Input for OptionalJson<T> {
    type Out = Option<T>;

    fn read(self, reader: &mut Reader) -> Option<Self::Out> {
        if self.0.body.value.is_null() {
            Some(None)
        } else {
            self.0.read(reader).map(Some)
        }
    }
}

impl<T: 'static> FromRequest for OptionalJson<T> {
    type Error = Error;
    type Future = LocalBoxFuture<'static, Result<Self>>;

    fn from_request(req: &HttpRequest, payload: &mut Payload) -> Self::Future {
        let body = Json::<T>::from_request(req, payload);
        Box::pin(async move { body.await.map(Self) })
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
                body: parse_body(&body, is_json)?,
                shape: PhantomData,
            })
        })
    }
}

/// The pinned FastAPI uses strict content types: only `application/json` and
/// `application/*+json` enable JSON decoding, even for JSON-looking bytes.
fn is_json(content_type: &str) -> bool {
    let kind = content_type.trim().to_ascii_lowercase();
    // Python's header parser takes a type with a second slash for plain text.
    kind.strip_prefix("application/").is_some_and(|subtype| {
        subtype == "json" || (subtype.ends_with("+json") && !subtype.contains('/'))
    })
}

struct DecodedBody {
    value: Value,
    wide: Option<WideIntegers>,
}

fn invalid_json((position, reason): (usize, &'static str)) -> Error {
    Error::Invalid(vec![Issue {
        kind: "json_invalid".into(),
        loc: vec![json!("body"), json!(position)],
        msg: "JSON decode error".into(),
        input: json!({}).into(),
        ctx: Some(json!({"error": reason})),
    }])
}

fn parse_body(body: &[u8], is_json: bool) -> Result<DecodedBody> {
    if body.is_empty() {
        return Ok(DecodedBody {
            value: Value::Null,
            wide: None,
        });
    }
    if !is_json {
        return Ok(DecodedBody {
            value: Value::String(String::from_utf8_lossy(body).into_owned()),
            wide: None,
        });
    }
    let text = std::str::from_utf8(body.strip_prefix(b"\xef\xbb\xbf").unwrap_or(body))
        .map_err(|_| broken_body())?;
    let mut value = serde_json::from_str(text)
        .map_err(|cause| invalid_json(json_diagnostic::describe(text, &cause)))?;
    let wide = json_diagnostic::repair_numbers(text, &mut value).map_err(invalid_json)?;
    Ok(DecodedBody { value, wide })
}

/// Run the ordinary exact JSON decoder before collecting the MCP receipt values.
pub(super) fn mcp_decoded_model<T: FromInput<Inner = T>>(
    raw: &[u8],
) -> Result<super::input::CapturedInput> {
    let body = parse_body(raw, true)?;
    let mut reader = Reader::capturing(json!({"body": body.value}));
    let parsed = reader.with_body(body.wide, |reader| T::read(&body.value, reader, &Ok));
    reader.serialized(parsed)
}

/// The whole body, for routes that check a signature over it.
pub async fn read_body(mut payload: Payload) -> Result<Bytes> {
    let mut body = actix_web::web::BytesMut::new();
    while let Some(chunk) = payload.next().await {
        let chunk = chunk.map_err(|_| broken_body())?;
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
        Self::from_values(
            section,
            pairs
                .into_iter()
                .map(|(name, value)| (name, Value::String(value))),
            false,
            reader,
        )
    }

    fn from_values(
        section: &str,
        pairs: impl IntoIterator<Item = (String, Value)>,
        empty_scalar_is_missing: bool,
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
                    items.push(value);
                }
            } else if empty_scalar_is_missing && value.as_str() == Some("") {
                object.shift_remove(&name);
            } else {
                object.insert(name, value);
            }
        }
        let mut found = Reader::default();
        let object = Value::Object(object);
        let value = found.within(section, |reader| Self::read(&object, reader, &Ok));
        // FastAPI reads each parameter alone, so a missing one has no surrounding object.
        reader.absorb(found, |issue| {
            if issue.kind == "missing" && issue.loc.len() == 2 {
                issue.input = Value::Null.into();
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

/// The text or file parts of a form, in wire order.
#[derive(Debug, Default)]
pub struct Uploads(Vec<(String, FormPart)>);

#[derive(Debug)]
enum FormPart {
    Text(String),
    File {
        upload: Upload,
        headers: Map<String, Value>,
    },
}

/// FastAPI includes the UploadFile's metadata when a file reaches a scalar validator.
/// The spool fields are an error representation only. The contents never enter it.
fn upload_error_input(upload: &Upload, headers: &Map<String, Value>) -> Value {
    let size = upload.data.len();
    let rolled = size > MAX_FORM_TEXT;
    let mut file = json!({});
    if size != 0 {
        file = json!({"_file": {}, "_max_size": MAX_FORM_TEXT, "_rolled": rolled});
        if !rolled {
            file["_TemporaryFileArgs"] = json!({
                "mode": "w+b", "buffering": -1, "suffix": null, "prefix": null,
                "encoding": null, "newline": null, "dir": null, "errors": null
            });
        }
    }
    json!({"filename": upload.filename, "file": file, "size": size,
           "headers": headers, "_max_mem_size": MAX_FORM_TEXT})
}

impl Uploads {
    /// A scalar file field uses the last occurrence, which can be a text part.
    pub fn take(&mut self, name: &str) -> Option<Upload> {
        let index = self.0.iter().rposition(|(field, _)| field == name)?;
        let (_, part) = self.0.remove(index);
        self.0.retain(|(field, _)| field != name);
        match part {
            FormPart::File { upload, .. } => Some(upload),
            FormPart::Text(_) => None,
        }
    }

    /// Every file of a `list[UploadFile]` field, in its original order.
    pub fn take_all(&mut self, name: &str) -> Vec<Upload> {
        let mut files = Vec::new();
        let mut rest = Vec::new();
        for (field, part) in std::mem::take(&mut self.0) {
            match part {
                FormPart::File { upload, .. } if field == name => files.push(upload),
                part if field != name => rest.push((field, part)),
                _ => {}
            }
        }
        self.0 = rest;
        files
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

/// The text fields of a form as an `input!` struct. Declare file parameters separately.
pub trait FormFields: FromPairs {
    const REQUIRED_FILES: &'static [&'static str] = &[];
    const OPTIONAL_FILES: &'static [&'static str] = &[];
    const REQUIRED_FILE_LISTS: &'static [&'static str] = &[];
    /// Use when FastAPI declares the file parameters before the metadata.
    const FILE_ISSUES_FIRST: bool = false;
    /// Signature order when file and scalar issues interleave.
    const ISSUE_ORDER: &'static [&'static str] = &[];
}

/// A multipart or URL-encoded form. Reads into `(T, Uploads)`.
pub struct Form<T> {
    uploads: Uploads,
    shape: PhantomData<fn() -> T>,
}

impl<T: 'static> FromRequest for Form<T> {
    type Error = Error;
    type Future = LocalBoxFuture<'static, Result<Self>>;

    fn from_request(req: &HttpRequest, payload: &mut Payload) -> Self::Future {
        Self::collect(req, payload.take(), FormProfile::Ordinary)
    }
}

#[derive(Clone, Copy)]
enum FormProfile {
    Ordinary,
    Photo,
}

impl<T: 'static> Form<T> {
    /// The common collector with tighter wire and multipart limits for a single photo.
    pub(super) fn collect_photo(
        req: &HttpRequest,
        payload: Payload,
    ) -> LocalBoxFuture<'static, Result<Self>> {
        Self::collect(req, payload, FormProfile::Photo)
    }

    fn collect(
        req: &HttpRequest,
        payload: Payload,
        profile: FormProfile,
    ) -> LocalBoxFuture<'static, Result<Self>> {
        let headers = req.headers().clone();
        Box::pin(async move {
            let kind = headers
                .get(CONTENT_TYPE)
                .and_then(|value| value.to_str().ok())
                .unwrap_or_default();
            let media_type = kind.split(';').next().unwrap_or_default().trim();
            let multipart = media_type.eq_ignore_ascii_case("multipart/form-data");
            let wire_limit = match (profile, multipart) {
                (FormProfile::Ordinary, _) => MAX_BODY,
                (FormProfile::Photo, true) => PHOTO_MULTIPART_WIRE,
                (FormProfile::Photo, false) => PHOTO_FORM_TEXT,
            };
            if matches!(profile, FormProfile::Photo)
                && headers
                    .get(CONTENT_LENGTH)
                    .and_then(|value| value.to_str().ok()?.parse::<u64>().ok())
                    .is_some_and(|length| length > wire_limit as u64)
            {
                return Err(form_payload_error(PayloadError::Overflow));
            }
            let uploads = if multipart {
                let content_type = kind.parse::<mime::Mime>().map_err(|_| broken_body())?;
                let boundary = content_type
                    .get_param(mime::BOUNDARY)
                    .filter(|value| !value.as_str().is_empty())
                    .ok_or_else(|| Error::validation("Missing boundary in multipart."))?;
                let boundary = boundary.as_str();
                if boundary.len() > 70 || boundary.ends_with(' ') {
                    return Err(broken_body());
                }
                read_multipart(&headers, boundary, payload, wire_limit, profile).await?
            } else if media_type.eq_ignore_ascii_case("application/x-www-form-urlencoded") {
                read_urlencoded(FormBody::new(payload, wire_limit)).await?
            } else {
                FormBody::new(payload, wire_limit).discard().await?;
                Uploads::default()
            };
            Ok(Self {
                uploads,
                shape: PhantomData,
            })
        })
    }
}

fn broken_body() -> Error {
    Error::validation("There was an error parsing the body")
}

fn form_payload_error(error: PayloadError) -> Error {
    match error {
        PayloadError::Overflow => Error::validation("The request body is too large"),
        _ => broken_body(),
    }
}

fn multipart_error(error: actix_multipart::MultipartError) -> Error {
    match error {
        actix_multipart::MultipartError::Payload(cause) => form_payload_error(cause),
        _ => broken_body(),
    }
}

/// One wire budget shared with the multipart parser. After it recognizes the closing
/// boundary, the caller can finish polling the same payload without buffering the epilogue.
#[derive(Clone)]
struct FormBody(Rc<RefCell<(stream::Fuse<Payload>, usize)>>);

impl FormBody {
    fn new(payload: Payload, limit: usize) -> Self {
        Self(Rc::new(RefCell::new((payload.fuse(), limit))))
    }

    async fn discard(&mut self) -> Result<()> {
        while let Some(chunk) = self.next().await {
            chunk.map_err(form_payload_error)?;
        }
        Ok(())
    }
}

impl Stream for FormBody {
    type Item = std::result::Result<Bytes, PayloadError>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let (payload, remaining) = &mut *self.0.borrow_mut();
        let chunk = match payload.poll_next_unpin(cx) {
            Poll::Ready(Some(Ok(chunk))) => chunk,
            other => return other,
        };
        match remaining.checked_sub(chunk.len()) {
            Some(left) => {
                *remaining = left;
                Poll::Ready(Some(Ok(chunk)))
            }
            None => Poll::Ready(Some(Err(PayloadError::Overflow))),
        }
    }
}

async fn read_urlencoded(mut body: FormBody) -> Result<Uploads> {
    let mut parts = Vec::new();
    let mut field = Vec::new();
    while let Some(chunk) = body.next().await {
        let chunk = chunk.map_err(form_payload_error)?;
        for segment in chunk.split_inclusive(|&byte| byte == b'&') {
            if let Some(last) = segment.strip_suffix(b"&") {
                extend_encoded_field(&mut field, last)?;
                push_encoded_field(&mut parts, &field)?;
                field.clear();
            } else {
                extend_encoded_field(&mut field, segment)?;
            }
        }
    }
    push_encoded_field(&mut parts, &field)?;
    Ok(Uploads(parts))
}

fn extend_encoded_field(field: &mut Vec<u8>, more: &[u8]) -> Result<()> {
    // Starlette counts the undecoded name and value, excluding the first equals sign.
    let mut size = field.len() + more.len();
    if size > MAX_FORM_TEXT {
        size -= usize::from(field.contains(&b'=') || more.contains(&b'='));
        if size > MAX_FORM_TEXT {
            return Err(Error::validation(format!(
                "Field exceeded maximum size of {}KB.",
                MAX_FORM_TEXT / 1024
            )));
        }
    }
    field.extend_from_slice(more);
    Ok(())
}

fn push_encoded_field(parts: &mut Vec<(String, FormPart)>, field: &[u8]) -> Result<()> {
    if field.is_empty() {
        return Ok(());
    }
    if parts.len() >= MAX_FORM_PARTS_OF_EACH_KIND {
        return Err(Error::validation(format!(
            "Too many fields. Maximum number of fields is {MAX_FORM_PARTS_OF_EACH_KIND}."
        )));
    }
    let (name, value) = match field.iter().position(|&byte| byte == b'=') {
        Some(index) => (&field[..index], &field[index + 1..]),
        None => (field, &[][..]),
    };
    parts.push((
        decode_form_component(name),
        FormPart::Text(decode_form_component(value)),
    ));
    Ok(())
}

fn decode_form_component(mut encoded: &[u8]) -> String {
    fn escape(bytes: &[u8]) -> Option<u8> {
        let [b'%', high, low, ..] = bytes else {
            return None;
        };
        Some((char::from(*high).to_digit(16)? * 16 + char::from(*low).to_digit(16)?) as u8)
    }

    let mut text = String::new();
    let mut escaped = Vec::new();
    while let Some(&first) = encoded.first() {
        if let Some(byte) = escape(encoded) {
            escaped.push(byte);
            encoded = &encoded[3..];
        } else {
            text.push_str(&String::from_utf8_lossy(&escaped));
            escaped.clear();
            // Raw bytes use Latin-1. Percent escapes use UTF-8.
            text.push(if first == b'+' {
                ' '
            } else {
                char::from(first)
            });
            encoded = &encoded[1..];
        }
    }
    text.push_str(&String::from_utf8_lossy(&escaped));
    text
}

/// Feed Actix a complete first delimiter, because its preamble handling cannot safely
/// skip every line for short boundaries. A closing delimiter alone denotes an empty form.
async fn multipart_start(body: &mut FormBody, boundary: &str) -> Result<Option<(Bytes, Bytes)>> {
    let opening = format!("--{boundary}\r\n");
    let closing = format!("--{boundary}--");
    let mut line = Vec::new();
    let mut remaining = MULTIPART_METADATA;
    while let Some(chunk) = body.next().await {
        let chunk = chunk.map_err(form_payload_error)?;
        let mut start = 0;
        for slice in chunk.split_inclusive(|&byte| byte == b'\n') {
            start += slice.len();
            remaining = remaining.checked_sub(slice.len()).ok_or_else(broken_body)?;
            line.extend_from_slice(slice);
            if line.ends_with(b"\n") {
                if line == opening.as_bytes() {
                    return Ok(Some((Bytes::from(opening), chunk.slice(start..))));
                }
                if line.strip_suffix(b"\r\n") == Some(closing.as_bytes()) {
                    body.discard().await?;
                    return Ok(None);
                }
                line.clear();
            }
        }
    }
    if remaining == MULTIPART_METADATA || line == closing.as_bytes() {
        Ok(None)
    } else {
        Err(broken_body())
    }
}

/// If the parser still needs bytes after EOF, no new wakeup can complete the form.
async fn multipart_next<T>(
    parser: &mut (impl Stream<Item = std::result::Result<T, actix_multipart::MultipartError>> + Unpin),
    eof: &Cell<bool>,
) -> Result<Option<T>> {
    std::future::poll_fn(|cx| match parser.poll_next_unpin(cx) {
        Poll::Ready(item) => Poll::Ready(item.transpose().map_err(multipart_error)),
        Poll::Pending if eof.get() => Poll::Ready(Err(broken_body())),
        Poll::Pending => Poll::Pending,
    })
    .await
}

async fn read_multipart(
    headers: &HeaderMap,
    boundary: &str,
    payload: Payload,
    limit: usize,
    profile: FormProfile,
) -> Result<Uploads> {
    let mut body = FormBody::new(payload, limit);
    let Some((opening, queued)) = multipart_start(&mut body, boundary).await? else {
        return Ok(Uploads::default());
    };

    // Actix drains all ready input before parsing. Yield after each slice, and constrain
    // how much new input it may read without returning a field or part content.
    let allowance = Rc::new(Cell::new(MULTIPART_METADATA));
    let eof = Rc::new(Cell::new(false));
    let input = stream::unfold(
        (queued, body.clone(), allowance.clone(), eof.clone()),
        |(mut queued, mut body, allowance, eof)| async move {
            tokio::task::yield_now().await;
            let left = allowance.get();
            if left == 0 {
                return Some((
                    Err(PayloadError::Incomplete(None)),
                    (queued, body, allowance, eof),
                ));
            }
            while queued.is_empty() {
                match body.next().await {
                    Some(Ok(bytes)) => queued = bytes,
                    Some(Err(cause)) => return Some((Err(cause), (queued, body, allowance, eof))),
                    None => {
                        eof.set(true);
                        return None;
                    }
                }
            }
            let count = queued.len().min(MULTIPART_CHUNK).min(left);
            allowance.set(left - count);
            let piece = queued.split_to(count);
            Some((Ok(piece), (queued, body, allowance, eof)))
        },
    );
    let input = stream::iter([Ok(opening)]).chain(input).fuse();
    let mut form = actix_multipart::Multipart::new(headers, input);
    let mut parts = Vec::new();
    let (mut files, mut fields) = (0, 0);
    let mut photo_remaining = MAX_PHOTO_INPUT_BYTES;
    let photo = matches!(profile, FormProfile::Photo);
    while let Some(mut field) = multipart_next(&mut form, &eof).await? {
        if field
            .headers()
            .iter()
            .map(|(name, value)| name.as_str().len() + value.as_bytes().len())
            .sum::<usize>()
            > MULTIPART_METADATA
        {
            return Err(broken_body());
        }
        allowance.set(MULTIPART_METADATA);
        if photo && parts.len() == PHOTO_FORM_PARTS {
            return Err(Error::validation("The photo form has too many fields"));
        }
        let filename = field
            .content_disposition()
            .and_then(|value| value.get_filename())
            .map(str::to_owned);
        let (count, kind) = if filename.is_some() {
            (&mut files, "files")
        } else {
            (&mut fields, "fields")
        };
        *count += 1;
        if *count > MAX_FORM_PARTS_OF_EACH_KIND {
            return Err(Error::validation(format!(
                "Too many {kind}. Maximum number of {kind} is {MAX_FORM_PARTS_OF_EACH_KIND}."
            )));
        }
        let mut data = Vec::new();
        while let Some(chunk) = multipart_next(&mut field, &eof).await? {
            allowance.set(MULTIPART_METADATA);
            let needed = data.len() + chunk.len();
            if photo {
                photo_remaining = photo_remaining
                    .checked_sub(chunk.len())
                    .ok_or_else(|| form_payload_error(PayloadError::Overflow))?;
                if filename.is_none() && needed > PHOTO_FORM_TEXT {
                    return Err(Error::validation("A photo form text field is too large"));
                }
                if needed > data.capacity() {
                    let reserved = needed.next_power_of_two().min(needed + photo_remaining);
                    data.try_reserve_exact(reserved - data.len())
                        .map_err(Error::internal)?;
                }
            } else if filename.is_none() && needed > MAX_FORM_TEXT {
                return Err(Error::validation(format!(
                    "Part exceeded maximum size of {}KB.",
                    MAX_FORM_TEXT / 1024
                )));
            }
            data.extend_from_slice(&chunk);
        }
        let name = field.name().unwrap_or_default().to_owned();
        let part = match filename {
            Some(filename) => {
                if photo && data.capacity() - data.len() > PHOTO_FILE_SLACK {
                    let mut compact = Vec::new();
                    compact
                        .try_reserve_exact(data.len())
                        .map_err(Error::internal)?;
                    compact.extend_from_slice(&data);
                    data = compact;
                }
                FormPart::File {
                    upload: Upload {
                        filename,
                        content_type: field.content_type().map(ToString::to_string),
                        data,
                    },
                    headers: field
                        .headers()
                        .iter()
                        .map(|(name, value)| {
                            // Starlette's Headers decodes HTTP header bytes as Latin-1.
                            let text: String = value
                                .as_bytes()
                                .iter()
                                .map(|&byte| char::from(byte))
                                .collect();
                            (name.as_str().to_owned(), Value::String(text))
                        })
                        .collect(),
                }
            }
            None => FormPart::Text(String::from_utf8_lossy(&data).into_owned()),
        };
        parts.push((name, part));
        allowance.set(MULTIPART_METADATA);
    }
    drop(form);
    body.discard().await?;
    Ok(Uploads(parts))
}

impl<T: FormFields + Send + 'static> Input for Form<T> {
    type Out = (T, Uploads);

    fn read(self, parent: &mut Reader) -> Option<Self::Out> {
        let mut issues = Reader::default();
        let reader = &mut issues;
        let declared_file = |name: &str| {
            [T::REQUIRED_FILES, T::OPTIONAL_FILES, T::REQUIRED_FILE_LISTS]
                .iter()
                .any(|names| names.contains(&name))
        };
        let values = self.uploads.0.iter().filter_map(|(name, part)| {
            if declared_file(name) {
                return None;
            }
            let value = match part {
                FormPart::Text(value) => json!(value),
                FormPart::File { upload, headers } if T::ISSUE_ORDER.contains(&name.as_str()) => {
                    upload_error_input(upload, headers)
                }
                FormPart::File { upload, .. } if T::MANY_FIELDS.iter().any(|(field, _)| field.trim_start_matches("r#") == name) => {
                    json!({"filename": upload.filename, "content_type": upload.content_type, "size": upload.data.len()})
                }
                FormPart::File { .. } => return None,
            };
            Some((name.clone(), value))
        });
        let mut metadata = Reader::default();
        let fields = T::from_values("body", values, true, &mut metadata);
        if !T::FILE_ISSUES_FIRST {
            reader.absorb(std::mem::take(&mut metadata), |_| {});
        }
        let mut complete = true;
        for (names, required) in [(T::REQUIRED_FILES, true), (T::OPTIONAL_FILES, false)] {
            for name in names {
                let part = self
                    .uploads
                    .0
                    .iter()
                    .rev()
                    .find(|(field, _)| field == name)
                    .map(|(_, part)| part);
                match part {
                    Some(FormPart::File { .. }) => {}
                    Some(FormPart::Text(text)) if !text.is_empty() => {
                        file_fault(reader, name, None, Some(text));
                        complete = false;
                    }
                    _ if required => {
                        file_fault(reader, name, None, None);
                        complete = false;
                    }
                    _ => {}
                }
            }
        }
        for name in T::REQUIRED_FILE_LISTS {
            let mut matching = self
                .uploads
                .0
                .iter()
                .filter(|(field, _)| field == name)
                .enumerate()
                .peekable();
            if matching.peek().is_none() {
                file_fault(reader, name, None, None);
                complete = false;
            }
            for (index, (_, part)) in matching {
                if let FormPart::Text(text) = part {
                    file_fault(reader, name, Some(index), Some(text));
                    complete = false;
                }
            }
        }
        reader.absorb(metadata, |_| {});
        reader.order_form_issues(T::ISSUE_ORDER);
        parent.absorb(issues, |_| {});
        complete.then_some((fields?, self.uploads))
    }
}

fn file_fault(reader: &mut Reader, name: &str, index: Option<usize>, text: Option<&str>) {
    let fault = match text {
        Some(_) => Fault::value_error("Expected UploadFile, received: <class 'str'>"),
        None => Fault::new("missing", "Field required"),
    };
    reader.within("body", |reader| {
        reader.within(name, |reader| {
            if let Some(index) = index {
                reader.within(index, |reader| reader.refuse(&json!(text), fault));
            } else {
                reader.refuse(&json!(text), fault);
            }
        })
    });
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
        assert_eq!(parse_body(b"plain", false).unwrap().value, json!("plain"));
    }

    #[test]
    fn exact_json_tokens_survive_nested_and_duplicate_fields() {
        let wire = br#"{"integer":18446744073709551617,"duplicate":{"n":18446744073709551617},"duplicate":{"n":1},"array":[114.75999999999999,-18446744073709551617,{"$serde_json::private::Number":"4.2"}],"zero":-0}"#;
        let body = parse_body(wire, true).unwrap();
        assert_eq!(body.value["zero"], 0);
        let mut reader = Reader::default();
        reader.with_body(body.wide, |reader| {
            let maximum = super::super::input::InputConstraint::Maximum(9);
            assert!(
                reader
                    .field_checked::<i64>(&body.value, "integer", None, &[Some(maximum)], &le(9))
                    .is_none()
            );
            reader.refuse(&body.value, Fault::new("model_type", "Expected a model"));
        });
        let Error::Invalid(issues) = reader.finish::<()>(None).unwrap_err() else {
            panic!("expected a validation error");
        };
        assert_eq!(issues[0].kind, "less_than_equal");
        assert_eq!(issues[0].ctx, Some(json!({"le": 9})));
        let narrow = serde_json::to_string(&issues[0]).unwrap();
        assert!(
            narrow.contains("\"input\":18446744073709551617"),
            "{narrow}"
        );
        let nested = serde_json::to_string(&issues[1]).unwrap();
        assert!(nested.contains(r#""input":{"integer":18446744073709551617,"duplicate":{"n":1},"array":[114.75999999999999,-18446744073709551617,{"$serde_json::private::Number":"4.2"}],"zero":0}"#), "{nested}");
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

    async fn form<T: FormFields + Send + 'static>(parts: &str) -> Result<(T, Uploads)> {
        let body = parts.replace('|', "\r\n");
        let (request, mut payload) = TestRequest::post()
            .insert_header((CONTENT_TYPE, "multipart/form-data; boundary=b"))
            .set_payload(body)
            .to_http_parts();
        validate(Form::<T>::from_request(&request, &mut payload).await?)
    }

    #[actix_web::test]
    async fn forms_read_fields_and_files_and_report_both() {
        let scan = "--b|Content-Disposition: form-data; name=\"scan\"; filename=\"a.pdf\"|Content-Type: application/pdf||%PDF|";
        let invoice = "--b|Content-Disposition: form-data; name=\"invoice\"||INV-1|";
        let (fields, mut uploads) = form::<Landing>(&format!("{invoice}{scan}--b--|"))
            .await
            .unwrap();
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
        let got = issues(form::<Landing>(&format!("{empty}{text}--b--|")).await);
        assert_eq!(
            (&got[0]["type"], &got[0]["loc"]),
            (&json!("missing"), &json!(["body", "invoice"]))
        );
        assert_eq!(
            got[1]["msg"],
            "Value error, Expected UploadFile, received: <class 'str'>"
        );
        let got = issues(form::<Landing>(&format!("{invoice}--b--|")).await);
        assert_eq!(
            got,
            json!([{"type": "missing", "loc": ["body", "scan"], "msg": "Field required", "input": null}])
        );
    }

    crate::input! {
        #[derive(Debug)]
        struct MixedUploads {
            note: Option<String> = None;
            labels: Vec<String> = vec![];
        }
        strict
    }

    impl FormFields for MixedUploads {
        const OPTIONAL_FILES: &'static [&'static str] = &["cover"];
        const REQUIRED_FILE_LISTS: &'static [&'static str] = &["scans"];
    }

    #[actix_web::test]
    async fn multipart_lists_preserve_order_and_scalar_blanks_replace_earlier_values() {
        let file = |name, filename| {
            format!(
                "--b|Content-Disposition: form-data; name=\"{name}\"; filename=\"{filename}\"||file|"
            )
        };
        let text =
            |name, value| format!("--b|Content-Disposition: form-data; name=\"{name}\"||{value}|");
        let cover = file("cover", "cover.jpg");
        let first = file("scans", "one.pdf");
        let second = file("scans", "two.pdf");
        let note = text("note", "earlier");
        let blank_note = text("note", "");
        let labels = format!("{}{}", text("labels", "a"), text("labels", ""));
        let (fields, mut uploads) = form::<MixedUploads>(&format!(
            "{cover}{first}{note}{blank_note}{labels}{second}--b--|"
        ))
        .await
        .unwrap();
        assert_eq!(fields.note, None);
        assert_eq!(fields.labels, ["a", ""]);
        assert_eq!(uploads.take("cover").unwrap().filename, "cover.jpg");
        let files = uploads.take_all("scans");
        assert_eq!(
            files
                .iter()
                .map(|file| file.filename.as_str())
                .collect::<Vec<_>>(),
            ["one.pdf", "two.pdf"]
        );

        let blank_cover = text("cover", "");
        let (_, mut uploads) = form::<MixedUploads>(&format!("{cover}{first}{blank_cover}--b--|"))
            .await
            .unwrap();
        assert!(uploads.take("cover").is_none());
        assert!(uploads.take("cover").is_none());
        let bad = text("scans", "");
        let got = issues(form::<MixedUploads>(&format!("{first}{bad}{second}--b--|")).await);
        assert_eq!(
            got,
            json!([{"type":"value_error", "loc":["body","scans",1], "msg":"Value error, Expected UploadFile, received: <class 'str'>", "input":"", "ctx":{"error":{}}}])
        );
    }

    #[actix_web::test]
    async fn multipart_wire_limit_and_empty_delimiter_apply_across_chunks() {
        let request = TestRequest::post()
            .insert_header((CONTENT_TYPE, "multipart/form-data; boundary=b"))
            .to_http_request();
        let payload = || -> Payload {
            let chunks: actix_http::BoxedPayloadStream = Box::pin(stream::iter([
                Ok(Bytes::from_static(b"-")),
                Ok(Bytes::from_static(b"-b-")),
                Ok(Bytes::from_static(b"-\r")),
                Ok(Bytes::from_static(b"\n")),
            ]));
            chunks.into()
        };
        assert!(
            read_multipart(request.headers(), "b", payload(), 7, FormProfile::Ordinary)
                .await
                .unwrap()
                .0
                .is_empty()
        );
        assert_eq!(
            read_multipart(request.headers(), "b", payload(), 6, FormProfile::Ordinary)
                .await
                .unwrap_err()
                .to_string(),
            "The request body is too large"
        );
    }

    #[actix_web::test]
    async fn multipart_budget_counts_delayed_epilogue_after_a_file() {
        let form = b"--b\r\nContent-Disposition: form-data; name=\"scan\"; filename=\"a.pdf\"\r\n\r\n%PDF\r\n--b--\r\n";
        let epilogue = b"trailing text";
        let request = TestRequest::post()
            .insert_header((CONTENT_TYPE, "multipart/form-data; boundary=b"))
            .to_http_request();
        let payload = || -> Payload {
            let first = stream::iter([Ok(Bytes::from_static(form))]);
            let last = stream::once(async {
                actix_web::rt::time::sleep(std::time::Duration::from_millis(5)).await;
                Ok(Bytes::from_static(epilogue))
            });
            let chunks: actix_http::BoxedPayloadStream = Box::pin(first.chain(last));
            chunks.into()
        };
        let mut accepted = read_multipart(
            request.headers(),
            "b",
            payload(),
            form.len() + epilogue.len(),
            FormProfile::Ordinary,
        )
        .await
        .unwrap();
        assert_eq!(accepted.take("scan").unwrap().data, b"%PDF");
        let refused = read_multipart(
            request.headers(),
            "b",
            payload(),
            form.len(),
            FormProfile::Ordinary,
        )
        .await
        .unwrap_err();
        assert_eq!(refused.to_string(), "The request body is too large");
    }

    #[actix_web::test]
    async fn multipart_part_header_budget_applies_to_both_profiles() {
        let boundary = "sample-form";
        let req = TestRequest::post()
            .insert_header((
                CONTENT_TYPE,
                format!("multipart/form-data; boundary={boundary}"),
            ))
            .to_http_request();
        let form = format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"first\"\r\n\r\nhello\r\n\
             --{boundary}\r\nContent-Disposition: form-data; name=\"second\"\r\n\
             X-Notes: {}\r\n\r\nworld\r\n--{boundary}--\r\n",
            "n".repeat(17 * 1024)
        );
        for profile in [FormProfile::Ordinary, FormProfile::Photo] {
            let chunks: Vec<_> = form
                .as_bytes()
                .chunks(256)
                .map(Bytes::copy_from_slice)
                .collect();
            let payload: actix_http::BoxedPayloadStream =
                Box::pin(stream::iter(chunks.into_iter().map(Ok)));
            let error =
                read_multipart(req.headers(), boundary, payload.into(), form.len(), profile)
                    .await
                    .unwrap_err();
            assert_eq!(error.to_string(), "There was an error parsing the body");
        }
    }

    #[actix_web::test]
    async fn multipart_accepts_a_short_delimiter_with_preamble_and_rejects_an_incomplete_form() {
        let boundary = "b";
        let request = TestRequest::post()
            .insert_header((
                CONTENT_TYPE,
                format!("multipart/form-data; boundary={boundary}"),
            ))
            .to_http_request();
        let part =
            b"Form preamble\r\n--b\r\nContent-Disposition: form-data; name=\"note\"\r\n\r\nvalue";
        for profile in [FormProfile::Ordinary, FormProfile::Photo] {
            for ending in [b"\r\n--b--".as_slice(), b"".as_slice()] {
                let raw = [part.as_slice(), ending].concat();
                let chunks: Vec<_> = raw.chunks(3).map(Bytes::copy_from_slice).collect();
                let payload: actix_http::BoxedPayloadStream =
                    Box::pin(stream::iter(chunks.into_iter().map(Ok)));
                let result = read_multipart(
                    request.headers(),
                    boundary,
                    payload.into(),
                    raw.len(),
                    profile,
                )
                .await;
                if ending.is_empty() {
                    assert_eq!(
                        result.unwrap_err().to_string(),
                        "There was an error parsing the body"
                    );
                } else {
                    let form = result.unwrap();
                    assert!(
                        matches!(&form.0[..], [(name, FormPart::Text(value))] if name == "note" && value == "value")
                    );
                }
            }
        }
    }

    #[actix_web::test]
    async fn multipart_final_drain_never_polls_a_payload_after_eof() {
        let boundary = "sample-form";
        let request = TestRequest::post()
            .insert_header((
                CONTENT_TYPE,
                format!("multipart/form-data; boundary={boundary}"),
            ))
            .to_http_request();
        let form = Bytes::from_static(
            b"--sample-form\r\nContent-Disposition: form-data; name=\"note\"\r\n\r\nok\r\n--sample-form--",
        );
        for profile in [FormProfile::Ordinary, FormProfile::Photo] {
            let mut chunk = Some(form.clone());
            let mut ended = false;
            let payload: actix_http::BoxedPayloadStream = Box::pin(stream::poll_fn(move |_| {
                assert!(!ended, "the shared drain read the raw stream past EOF");
                ended = chunk.is_none();
                Poll::Ready(chunk.take().map(Ok))
            }));
            let parts = read_multipart(
                request.headers(),
                boundary,
                payload.into(),
                form.len(),
                profile,
            )
            .await
            .unwrap();
            assert!(
                matches!(&parts.0[..], [(name, FormPart::Text(value))] if name == "note" && value == "ok")
            );
        }
    }

    #[actix_web::test]
    async fn urlencoded_and_ignored_media_share_the_wire_budget() {
        let chunks = [b"tag=one&na".as_slice(), b"me=%C3", b"%A9+\xe9"];
        let size = chunks.iter().map(|chunk| chunk.len()).sum::<usize>();
        let payload = || -> Payload {
            let stream: actix_http::BoxedPayloadStream = Box::pin(stream::iter(
                chunks.map(|chunk| Ok(Bytes::from_static(chunk))),
            ));
            stream.into()
        };
        let form = read_urlencoded(FormBody::new(payload(), size))
            .await
            .unwrap();
        assert!(matches!(
            &form.0[..],
            [(tag, FormPart::Text(first)), (name, FormPart::Text(second))]
                if tag == "tag" && first == "one" && name == "name" && second == "é é"
        ));
        let over = read_urlencoded(FormBody::new(payload(), size - 1))
            .await
            .unwrap_err();
        assert_eq!(over.to_string(), "The request body is too large");
        FormBody::new(payload(), size).discard().await.unwrap();
        let over = FormBody::new(payload(), size - 1)
            .discard()
            .await
            .unwrap_err();
        assert_eq!(over.to_string(), "The request body is too large");
    }

    #[actix_web::test]
    async fn photo_profile_keeps_shared_selection_and_tight_limits() {
        let photo = |form: String| async move {
            let (request, payload) = TestRequest::post()
                .insert_header((CONTENT_TYPE, "Multipart/Form-Data; boundary=b"))
                .set_payload(form.replace('|', "\r\n"))
                .to_http_parts();
            validate(Form::<Landing>::collect_photo(&request, payload).await?)
        };
        let invoice = "--b|Content-Disposition: form-data; name=invoice||INV-1|";
        let first = "--b|Content-Disposition: form-data; name=scan; filename=first.jpg||first|";
        let last = "--b|Content-Disposition: form-data; name=scan; filename=last.jpg||last|";
        let text = "--b|Content-Disposition: form-data; name=scan||text|";
        let flag = "--b|Content-Disposition: form-data; name=ignored||1|";
        let ordinary = format!("{invoice}{first}{last}");
        let mut files = photo(format!("{ordinary}{}--b--|", flag.repeat(13)))
            .await
            .unwrap()
            .1;
        assert_eq!(files.take("scan").unwrap().filename, "last.jpg");
        assert!(files.take("scan").is_none());
        let excess = photo(format!("{ordinary}{}--b--|", flag.repeat(14)))
            .await
            .err()
            .unwrap();
        assert_eq!(excess.to_string(), "The photo form has too many fields");
        let fault = issues(photo(format!("{ordinary}{text}--b--|")).await);
        assert_eq!(fault[0]["input"], "text");
        assert_eq!(fault[0]["type"], "value_error");
        let note = "--b|Content-Disposition: form-data; name=ignored||";
        let fits = "x".repeat(PHOTO_FORM_TEXT);
        assert!(
            photo(format!("{ordinary}{note}{fits}|--b--|"))
                .await
                .is_ok()
        );
        let excess = photo(format!("{ordinary}{note}{fits}x|--b--|"))
            .await
            .err()
            .unwrap();
        assert_eq!(excess.to_string(), "A photo form text field is too large");

        for (kind, limit) in [
            ("Multipart/Form-Data", PHOTO_MULTIPART_WIRE),
            ("application/x-www-form-urlencoded", PHOTO_FORM_TEXT),
        ] {
            let (request, payload) = TestRequest::post()
                .insert_header((CONTENT_TYPE, format!("{kind}; boundary=b")))
                .insert_header((CONTENT_LENGTH, (limit + 1).to_string()))
                .to_http_parts();
            let excess = Form::<Landing>::collect_photo(&request, payload)
                .await
                .err()
                .unwrap();
            assert_eq!(excess.to_string(), "The request body is too large");
        }
    }
}
