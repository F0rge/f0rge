//! Answers with stored photos and documents. Call these after `run` has returned: the database
//! connection is back in the pool while storage answers.

use std::{pin::Pin, time::Duration};

use actix_web::{
    HttpMessage, HttpRequest, HttpResponse,
    error::PayloadError,
    http::header::{CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_LENGTH, ETAG, IF_NONE_MATCH, VARY},
    web,
};
use futures_util::{Stream, StreamExt, future::ready};
use serde_json::json;
use tokio::sync::OwnedSemaphorePermit;
use uuid::Uuid;

use super::{
    extract::Form,
    reply::Reply,
    session::{app_state, blocking, header},
};
use crate::{
    application::{
        ports::ImageJob,
        stored_files::{Copy, existing_copy, make_copy},
    },
    domain::{
        error::{Error, Found, Result},
        stored_files::{ImageSize, MAX_PHOTO_INPUT_BYTES, keys_digest, media_type_for_storage_key},
        text::strip,
    },
};

const UPLOAD_TIME: Duration = Duration::from_secs(30);
const COLD_COPY_WAIT: Duration = Duration::from_secs(10);

fn photos_busy() -> Error {
    Error::unavailable("Photo processing is busy. Try again.")
        .with_header("cache-control", "no-store")
        .with_header("retry-after", "1")
}

pub(super) fn admit_photo_read(req: &HttpRequest) -> Result<OwnedSemaphorePermit> {
    app_state(req)?.try_photo_request().ok_or_else(photos_busy)
}

/// Reserve capacity before polling the upload stream or scheduling database work.
pub(super) async fn photo_form<T: 'static>(
    req: &HttpRequest,
    payload: web::Payload,
) -> Result<(Box<dyn ImageJob>, Form<T>)> {
    let decoder = app_state(req)?
        .ports()
        .images
        .try_start()
        .ok_or_else(photos_busy)?;
    // Preserve the file allowance and account separately for multipart boundaries and headers.
    let wire_limit = if req.content_type() == "multipart/form-data" {
        MAX_PHOTO_INPUT_BYTES + 64 * 1024
    } else {
        8 * 1024
    };
    if req
        .headers()
        .get(CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok()?.parse::<usize>().ok())
        .is_some_and(|length| length > wire_limit)
    {
        return Err(Error::validation("The request body is too large"));
    }
    let stream = payload.into_inner().scan(0, move |seen, chunk| {
        let part = chunk.and_then(|chunk| {
            *seen += chunk.len();
            if *seen <= wire_limit {
                Ok(chunk)
            } else {
                Err(PayloadError::Overflow)
            }
        });
        ready(Some(part))
    });
    let payload: Pin<Box<dyn Stream<Item = Result<web::Bytes, PayloadError>>>> = Box::pin(stream);
    let form = tokio::time::timeout(UPLOAD_TIME, Form::collect_photo(req, payload.into()))
        .await
        .map_err(|_| Error::validation("Photo upload timed out"))??;
    Ok((decoder, form))
}

pub struct StoredImage {
    /// From `tx.team_id()`: the business that owns the key.
    pub tenant: Uuid,
    pub storage_key: Option<String>,
    pub not_found: &'static str,
    /// `None` for the photo as stored.
    pub size: Option<ImageSize>,
    /// Only when the address changes with the photo.
    pub immutable: bool,
}

/// The stored JPEG or a small copy of it, cached by the browser.
pub async fn stored_image(req: &HttpRequest, image: StoredImage) -> Reply {
    let admitted = admit_photo_read(req)?;
    stored_image_admitted(req, image, admitted).await
}

pub(super) async fn stored_image_admitted(
    req: &HttpRequest,
    image: StoredImage,
    admitted: OwnedSemaphorePermit,
) -> Reply {
    let key = image.storage_key.filter(|key| !key.is_empty());
    let key = key.found(image.not_found)?;
    let digest = keys_digest(&[&key]);
    let suffix = image.size.map_or(String::new(), |size| format!("-{size}"));
    let etag = format!("\"{}{suffix}\"", &digest[..32]);
    let answer = |mut answer: actix_web::HttpResponseBuilder| {
        let cache = if image.immutable {
            "private, max-age=31536000, immutable"
        } else {
            "private, no-cache"
        };
        answer.insert_header((CACHE_CONTROL, cache));
        answer.insert_header((ETAG, etag.as_str()));
        // The cache is shared by everyone who signs in on this browser.
        answer.insert_header((VARY, "Authorization"));
        answer
    };
    let known = header(req, IF_NONE_MATCH.as_str()).unwrap_or_default();
    let is_known = known.split(',').map(strip).any(|tag| {
        let tag = tag.strip_prefix("W/").unwrap_or(tag);
        tag == etag || tag == "*"
    });
    if is_known {
        return Ok(answer(HttpResponse::NotModified()).finish());
    }
    let loaded = match image.size {
        None => {
            let state = app_state(req)?;
            let reading = state.photo_read().await.ok_or_else(photos_busy)?;
            blocking(move || {
                let (_request, _reading) = (admitted, reading);
                state.ports().storage.read(image.tenant, &key)
            })
            .await?
            .map_or(Copy::Missing, Copy::Made)
        }
        Some(size) => small_copy(req, image.tenant, key, size, admitted).await?,
    };
    match loaded {
        Copy::Made(data) => Ok(answer(HttpResponse::Ok())
            .content_type("image/jpeg")
            .body(data)),
        Copy::Missing => Err(Error::not_found(image.not_found)),
        Copy::Unreadable => Ok(HttpResponse::InternalServerError()
            .insert_header((CACHE_CONTROL, "no-store"))
            .json(json!({"detail": "Stored photo could not be resized"}))),
    }
}

async fn small_copy(
    req: &HttpRequest,
    tenant: Uuid,
    key: String,
    size: ImageSize,
    admitted: OwnedSemaphorePermit,
) -> Result<Copy> {
    let state = app_state(req)?;
    let reading = state.photo_read().await.ok_or_else(photos_busy)?;
    let (storage, name) = (state.ports().storage.clone(), key.clone());
    let (existing, admitted) = blocking(move || {
        let _reading = reading;
        Ok((existing_copy(&*storage, tenant, &name, size)?, admitted))
    })
    .await?;
    if let Some(copy) = existing {
        return Ok(Copy::Made(copy));
    }
    let cold = state.try_cold_photo().ok_or_else(photos_busy)?;
    let decoder = tokio::time::timeout(COLD_COPY_WAIT, state.ports().images.start())
        .await
        .ok()
        .flatten()
        .ok_or_else(photos_busy)?;
    let storage = state.ports().storage.clone();
    blocking(move || {
        let (_request, _cold) = (admitted, cold);
        make_copy(&*storage, decoder, tenant, &key, size)
    })
    .await
}

/// A stored document as a download called `filename`.
pub async fn stored_document(
    req: &HttpRequest,
    tenant: Uuid,
    storage_key: Option<String>,
    filename: &str,
    not_found: &str,
) -> Reply {
    let key = storage_key.filter(|key| !key.is_empty()).found(not_found)?;
    let media_type = media_type_for_storage_key(&key);
    let storage = app_state(req)?.ports().storage.clone();
    let data = blocking(move || storage.read(tenant, &key)).await?;
    Ok(HttpResponse::Ok()
        .content_type(media_type)
        .insert_header((CONTENT_DISPOSITION, content_disposition(filename)))
        .body(data.found(not_found)?))
}

/// An ASCII `filename` for old clients and an RFC 5987 `filename*` with the real name.
pub fn content_disposition(filename: &str) -> String {
    let printable: String = filename.chars().filter(|ch| is_printable(*ch)).collect();
    let name = match strip(&printable) {
        "" => "download",
        name => name,
    };
    let plain = |ch: char| {
        if ch.is_ascii() && !"\"\\".contains(ch) {
            ch
        } else {
            '_'
        }
    };
    let fallback: String = name.chars().map(plain).collect();
    let encoded: String = name
        .bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
                char::from(byte).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect();
    format!("attachment; filename=\"{fallback}\"; filename*=UTF-8''{encoded}")
}

/// Python's `str.isprintable`, without unassigned code points.
fn is_printable(ch: char) -> bool {
    let is_blank = ch.is_whitespace() && ch != ' ';
    let is_format = matches!(ch,
        '\u{ad}' | '\u{600}'..='\u{605}' | '\u{61c}' | '\u{6dd}' | '\u{70f}' | '\u{890}'..='\u{891}'
        | '\u{8e2}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}'
        | '\u{e0000}'..='\u{e007f}');
    let is_private = matches!(ch, '\u{e000}'..='\u{f8ff}' | '\u{f0000}'..);
    !(ch.is_control() || is_blank || is_format || is_private)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downloads_keep_their_name_and_nothing_else() {
        assert_eq!(
            content_disposition("Invoice – März.pdf"),
            "attachment; filename=\"Invoice _ M_rz.pdf\"; \
             filename*=UTF-8''Invoice%20%E2%80%93%20M%C3%A4rz.pdf"
        );
        assert_eq!(
            content_disposition("a\r\n\"b\0\\.pdf"),
            "attachment; filename=\"a_b_.pdf\"; filename*=UTF-8''a%22b%5C.pdf"
        );
        let nameless = "attachment; filename=\"download\"; filename*=UTF-8''download";
        assert_eq!(content_disposition("\u{200b} \n"), nameless);
    }
}
