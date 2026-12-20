//! Tenant files on the local disk or in an S3-compatible bucket.
//!
//! Python's `app/services/object_storage.py` over `libs/backend/storage`.

use std::{
    fs,
    io::{self, Read},
    path::{Component, Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use chrono::{DateTime, Utc};
use hmac::{Hmac, Mac};
use reqwest::{Method, StatusCode};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::http::{HTTP, percent_encode};
use crate::{
    application::ports::{BoundedFile, Storage},
    config::Config,
    domain::{
        error::{Error, Result},
        identity::hex,
    },
};

/// The bucket when all four settings are present, else the local disk.
pub fn from_config(config: &Config) -> Arc<dyn Storage> {
    let bucket = [
        &config.bucket_name,
        &config.aws_access_key_id,
        &config.aws_secret_access_key,
        &config.aws_endpoint_url_s3,
    ];
    if bucket.iter().all(|value| !value.is_empty()) {
        Arc::new(BucketStorage::new(config))
    } else {
        Arc::new(LocalStorage::new(&config.storage_dir))
    }
}

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("Invalid storage path")]
    InvalidPath,
    #[error("Storage reference belongs to another tenant")]
    OtherTenant,
    #[error("Storage reference outside storage root")]
    OutsideRoot,
    #[error("Refusing to overwrite an existing object")]
    Exists,
    #[error("Object storage answered {0}")]
    Refused(u16),
}

impl From<StorageError> for Error {
    fn from(cause: StorageError) -> Self {
        Self::internal(cause)
    }
}

/// Whether `save` refused because the name is taken, Python's `FileExistsError`.
pub fn already_exists(error: &Error) -> bool {
    matches!(error, Error::Internal(cause)
        if matches!(cause.downcast_ref(), Some(StorageError::Exists)))
}

fn tenant_prefix(tenant: Uuid) -> String {
    format!("tenants/{tenant}")
}

/// A clean relative path: no root, no `..`, no backslash.
fn relative(path: &str) -> Result<String, StorageError> {
    let mut parts = Vec::new();
    for part in Path::new(path).components() {
        match part {
            Component::Normal(name) => parts.push(name.to_string_lossy().into_owned()),
            Component::CurDir => {}
            _ => return Err(StorageError::InvalidPath),
        }
    }
    if parts.is_empty() || path.contains('\\') {
        return Err(StorageError::InvalidPath);
    }
    Ok(parts.join("/"))
}

/// References without a tenant prefix predate tenancy. They stay readable: the database row
/// that holds one has already passed row-level security.
fn check_tenant(tenant: Uuid, relative_path: &str) -> Result<(), StorageError> {
    let own = format!("{}/", tenant_prefix(tenant));
    if relative_path.starts_with("tenants/") && !relative_path.starts_with(&own) {
        return Err(StorageError::OtherTenant);
    }
    Ok(())
}

pub struct LocalStorage {
    root: PathBuf,
}

impl LocalStorage {
    pub fn new(root: impl AsRef<Path>) -> Self {
        let root = std::path::absolute(root.as_ref()).unwrap_or_else(|_| root.as_ref().to_owned());
        Self { root }
    }

    /// The file a reference names, after checking that it is this tenant's.
    fn locate(&self, tenant: Uuid, reference: &str) -> Result<PathBuf, StorageError> {
        let path = Path::new(reference);
        let inside = if path.is_absolute() {
            path.strip_prefix(&self.root)
                .ok()
                .and_then(Path::to_str)
                .ok_or(StorageError::OutsideRoot)?
        } else {
            reference
        };
        let inside = relative(inside)?;
        check_tenant(tenant, &inside)?;
        // Python opens a relative reference from the working directory, not the root.
        Ok(if path.is_absolute() {
            self.root.join(inside)
        } else {
            PathBuf::from(inside)
        })
    }
}

impl Storage for LocalStorage {
    fn save(&self, tenant: Uuid, relative_path: &str, data: &[u8]) -> Result<String> {
        let reference = self.reference(tenant, relative_path)?;
        if Path::new(&reference).exists() {
            return Err(StorageError::Exists.into());
        }
        self.overwrite(tenant, &reference, data)?;
        Ok(reference)
    }

    fn read(&self, tenant: Uuid, reference: &str) -> Result<Option<Vec<u8>>> {
        missing_is_none(fs::read(self.locate(tenant, reference)?))
    }

    fn read_bounded(&self, tenant: Uuid, reference: &str, limit: usize) -> Result<BoundedFile> {
        let Some(file) = missing_is_none(fs::File::open(self.locate(tenant, reference)?))? else {
            return Ok(BoundedFile::Missing);
        };
        let length = file.metadata().map_err(Error::internal)?.len();
        if length > limit as u64 {
            return Ok(BoundedFile::TooLarge);
        }
        read_capped(file, limit)
    }

    fn overwrite(&self, tenant: Uuid, reference: &str, data: &[u8]) -> Result<()> {
        let path = self.locate(tenant, reference)?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(Error::internal)?;
        }
        // Readers see the previous file or the whole new one, also after a crash.
        let unfinished = path.with_extension(format!("{}.part", Uuid::new_v4()));
        let written = fs::write(&unfinished, data).and_then(|()| fs::rename(&unfinished, &path));
        if written.is_err() {
            let _ = fs::remove_file(&unfinished);
        }
        written.map_err(Error::internal)
    }

    fn delete(&self, tenant: Uuid, reference: &str) -> Result<()> {
        missing_is_none(fs::remove_file(self.locate(tenant, reference)?)).map(|_| ())
    }

    fn reference(&self, tenant: Uuid, relative_path: &str) -> Result<String> {
        let path = self
            .root
            .join(tenant_prefix(tenant))
            .join(relative(relative_path)?);
        Ok(path.to_string_lossy().into_owned())
    }

    fn presigned_url(
        &self,
        tenant: Uuid,
        reference: &str,
        _seconds: u32,
    ) -> Result<Option<String>> {
        self.locate(tenant, reference)?;
        Ok(None)
    }
}

fn missing_is_none<T>(result: io::Result<T>) -> Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(cause) if cause.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(cause) => Err(Error::internal(cause)),
    }
}

/// Works with short reads, unknown lengths and files that change while being read.
fn read_capped(mut reader: impl Read, limit: usize) -> Result<BoundedFile> {
    let mut bytes = Vec::new();
    let mut chunk = [0; 8192];
    loop {
        let remaining = limit.saturating_sub(bytes.len());
        let next = remaining.saturating_add(1).min(chunk.len());
        let count = match reader.read(&mut chunk[..next]) {
            Ok(0) => return Ok(BoundedFile::Bytes(bytes)),
            Ok(count) => count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(Error::internal("could not read stored file")),
        };
        if count > remaining {
            return Ok(BoundedFile::TooLarge);
        }
        let needed = bytes.len() + count;
        if needed > bytes.capacity() {
            let capacity = needed.next_power_of_two().min(limit);
            bytes
                .try_reserve_exact(capacity - bytes.len())
                .map_err(Error::internal)?;
        }
        bytes.extend_from_slice(&chunk[..count]);
    }
}

/// An S3-compatible bucket, signed with AWS Signature Version 4.
pub struct BucketStorage {
    scheme: String,
    host: String,
    /// Before the key: empty for virtual hosts, `/bucket` otherwise.
    path_prefix: String,
    region: String,
    access_key_id: String,
    secret_access_key: String,
}

const UNSIGNED: &str = "UNSIGNED-PAYLOAD";

impl BucketStorage {
    pub fn new(config: &Config) -> Self {
        let endpoint = config.aws_endpoint_url_s3.trim_end_matches('/');
        let (scheme, host) = endpoint.split_once("://").unwrap_or(("https", endpoint));
        let virtual_host = config.aws_s3_url_style.as_deref() == Some("virtual");
        let bucket = &config.bucket_name;
        Self {
            scheme: scheme.to_owned(),
            host: if virtual_host {
                format!("{bucket}.{host}")
            } else {
                host.to_owned()
            },
            path_prefix: if virtual_host {
                String::new()
            } else {
                format!("/{bucket}")
            },
            region: match config.aws_region.as_str() {
                "" => "auto".to_owned(),
                region => region.to_owned(),
            },
            access_key_id: config.aws_access_key_id.clone(),
            secret_access_key: config.aws_secret_access_key.clone(),
        }
    }

    /// A bucket holds no absolute references, so one that names a local file is refused.
    fn key(tenant: Uuid, reference: &str) -> Result<String, StorageError> {
        let key = relative(reference)?;
        check_tenant(tenant, &key)?;
        Ok(key)
    }

    fn signed_url(&self, method: &Method, key: &str, seconds: u32, now: DateTime<Utc>) -> String {
        let stamp = now.format("%Y%m%dT%H%M%SZ").to_string();
        let day = now.format("%Y%m%d").to_string();
        let scope = format!("{day}/{}/s3/aws4_request", self.region);
        let path = format!("{}/{}", self.path_prefix, percent_encode(key, "/"));
        let query = format!(
            "X-Amz-Algorithm=AWS4-HMAC-SHA256&X-Amz-Credential={}&X-Amz-Date={stamp}\
             &X-Amz-Expires={seconds}&X-Amz-SignedHeaders=host",
            percent_encode(&format!("{}/{scope}", self.access_key_id), ""),
        );
        let request = format!(
            "{method}\n{path}\n{query}\nhost:{}\n\nhost\n{UNSIGNED}",
            self.host
        );
        let to_sign = format!(
            "AWS4-HMAC-SHA256\n{stamp}\n{scope}\n{}",
            hex(&Sha256::digest(&request))
        );
        let secret = format!("AWS4{}", self.secret_access_key);
        let key = [day.as_str(), &self.region, "s3", "aws4_request"]
            .iter()
            .fold(secret.into_bytes(), |key, part| sign(&key, part));
        let signature = hex(&sign(&key, &to_sign));
        format!(
            "{}://{}{path}?{query}&X-Amz-Signature={signature}",
            self.scheme, self.host
        )
    }

    /// A missing object is expected on lookup or delete. A write requires a successful response.
    fn response(
        &self,
        method: Method,
        key: &str,
        body: Option<&[u8]>,
    ) -> Result<Option<reqwest::blocking::Response>> {
        let url = self.signed_url(&method, key, 300, Utc::now());
        let allow_missing = matches!(method, Method::GET | Method::HEAD | Method::DELETE);
        let mut request = HTTP.request(method, url).timeout(Duration::from_secs(60));
        if let Some(body) = body {
            request = request.body(body.to_vec());
        }
        // The address holds a signature, so it never reaches the error text.
        let response = request
            .send()
            .map_err(|cause| Error::internal(cause.without_url()))?;
        match response.status() {
            StatusCode::NOT_FOUND if allow_missing => Ok(None),
            status if status.is_success() => Ok(Some(response)),
            status => Err(StorageError::Refused(status.as_u16()).into()),
        }
    }

    fn send(&self, method: Method, key: &str, body: Option<&[u8]>) -> Result<Option<Vec<u8>>> {
        self.response(method, key, body)?
            .map(|response| {
                response
                    .bytes()
                    .map(|bytes| bytes.to_vec())
                    .map_err(|cause| Error::internal(cause.without_url()))
            })
            .transpose()
    }
}

impl Storage for BucketStorage {
    fn save(&self, tenant: Uuid, relative_path: &str, data: &[u8]) -> Result<String> {
        let key = self.reference(tenant, relative_path)?;
        if self.send(Method::HEAD, &key, None)?.is_some() {
            return Err(StorageError::Exists.into());
        }
        self.send(Method::PUT, &key, Some(data))?;
        Ok(key)
    }

    fn read(&self, tenant: Uuid, reference: &str) -> Result<Option<Vec<u8>>> {
        self.send(Method::GET, &Self::key(tenant, reference)?, None)
    }

    fn read_bounded(&self, tenant: Uuid, reference: &str, limit: usize) -> Result<BoundedFile> {
        let Some(response) = self.response(Method::GET, &Self::key(tenant, reference)?, None)?
        else {
            return Ok(BoundedFile::Missing);
        };
        if response
            .content_length()
            .is_some_and(|length| length > limit as u64)
        {
            return Ok(BoundedFile::TooLarge);
        }
        read_capped(response, limit)
    }

    fn overwrite(&self, tenant: Uuid, reference: &str, data: &[u8]) -> Result<()> {
        self.send(Method::PUT, &Self::key(tenant, reference)?, Some(data))
            .map(|_| ())
    }

    fn delete(&self, tenant: Uuid, reference: &str) -> Result<()> {
        self.send(Method::DELETE, &Self::key(tenant, reference)?, None)
            .map(|_| ())
    }

    fn reference(&self, tenant: Uuid, relative_path: &str) -> Result<String> {
        Ok(format!(
            "{}/{}",
            tenant_prefix(tenant),
            relative(relative_path)?
        ))
    }

    fn presigned_url(&self, tenant: Uuid, reference: &str, seconds: u32) -> Result<Option<String>> {
        let key = Self::key(tenant, reference)?;
        Ok(Some(self.signed_url(
            &Method::GET,
            &key,
            seconds,
            Utc::now(),
        )))
    }
}

fn sign(key: &[u8], message: &str) -> Vec<u8> {
    // HMAC accepts a key of any length.
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(key) else {
        return Vec::new();
    };
    mac.update(message.as_bytes());
    mac.finalize().into_bytes().to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Self {
            Self(std::env::temp_dir().join(format!("firstout-storage-{}", Uuid::new_v4())))
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn bounded_storage_read_detects_overflow_without_consuming_the_file() {
        let mut unknown_length = io::Cursor::new(b"full photo data".as_slice());
        assert!(matches!(
            read_capped(&mut unknown_length, 4).unwrap(),
            BoundedFile::TooLarge
        ));
        assert_eq!(unknown_length.position(), 5);
        let exact = read_capped(b"foto".as_slice(), 4).unwrap();
        assert!(matches!(exact, BoundedFile::Bytes(bytes) if bytes == b"foto"));
    }

    #[test]
    fn storage_namespaces_and_rejects_foreign_reference() {
        let folder = Folder::new();
        let storage = LocalStorage::new(&folder.0);
        let (first, second) = (Uuid::new_v4(), Uuid::new_v4());
        let reference = storage.save(first, "branding/logo.png", b"first").unwrap();
        assert!(reference.contains(&format!("tenants/{first}/branding/logo.png")));
        assert_eq!(storage.read(first, &reference).unwrap().unwrap(), b"first");
        let other = storage
            .save(second, "branding/logo.png", b"second")
            .unwrap();
        assert_eq!(storage.read(second, &other).unwrap().unwrap(), b"second");
        assert!(storage.read(second, &reference).is_err());
        assert!(storage.delete(second, &reference).is_err());
        assert!(storage.presigned_url(second, &reference, 300).is_err());
        assert!(storage.overwrite(second, &reference, b"overwrite").is_err());
        assert!(storage.save(first, "branding/logo.png", b"again").is_err());
        storage.delete(first, &reference).unwrap();
        assert_eq!(storage.read(first, &reference).unwrap(), None);
    }

    #[test]
    fn storage_rejects_traversal() {
        let storage = LocalStorage::new("/nonexistent/firstout");
        for path in ["../logo", "/tmp/logo", "a/../../logo", "a\\logo"] {
            assert!(
                storage.save(Uuid::new_v4(), path, b"synthetic").is_err(),
                "{path}"
            );
        }
    }

    fn bucket(style: Option<&str>) -> BucketStorage {
        BucketStorage::new(&Config {
            bucket_name: "bucket".into(),
            aws_access_key_id: "synthetic".into(),
            aws_secret_access_key: "synthetic".into(),
            aws_endpoint_url_s3: "https://storage.invalid".into(),
            aws_s3_url_style: style.map(str::to_owned),
            ..Config::default()
        })
    }

    #[test]
    fn bucket_requires_success_for_put_even_when_the_object_is_missing() {
        use std::{
            io::{BufRead, BufReader, Write},
            net::TcpListener,
        };

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut storage = bucket(None);
        storage.scheme = "http".into();
        storage.host = listener.local_addr().unwrap().to_string();
        let server = std::thread::spawn(move || {
            for method in ["HEAD", "PUT", "PUT", "GET", "DELETE"] {
                let (mut socket, _) = listener.accept().unwrap();
                socket
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut request = BufReader::new(&socket);
                let mut line = String::new();
                request.read_line(&mut line).unwrap();
                assert_eq!(line.split_whitespace().next(), Some(method));
                loop {
                    line.clear();
                    assert_ne!(request.read_line(&mut line).unwrap(), 0);
                    if line == "\r\n" {
                        break;
                    }
                }
                if method == "PUT" {
                    let mut body = [0; 4];
                    request.read_exact(&mut body).unwrap();
                    assert_eq!(&body, b"logo");
                }
                socket
                    .write_all(
                        b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    )
                    .unwrap();
            }
        });

        let tenant = Uuid::new_v4();
        let key = storage.reference(tenant, "logo.jpg").unwrap();
        let created = storage.save(tenant, "logo.jpg", b"logo");
        let replaced = storage.overwrite(tenant, &key, b"logo");
        assert!(storage.read(tenant, &key).unwrap().is_none());
        storage.delete(tenant, &key).unwrap();
        server.join().unwrap();
        for error in [created.unwrap_err(), replaced.unwrap_err()] {
            assert!(matches!(error, Error::Internal(cause)
                if matches!(cause.downcast_ref(), Some(StorageError::Refused(404)))));
        }
    }

    #[test]
    fn s3_url_style_from_environment() {
        let tenant = Uuid::new_v4();
        for (style, address) in [
            (None, "https://storage.invalid/bucket/tenants/"),
            (Some("auto"), "https://storage.invalid/bucket/tenants/"),
            (Some("path"), "https://storage.invalid/bucket/tenants/"),
            (Some("virtual"), "https://bucket.storage.invalid/tenants/"),
        ] {
            let storage = bucket(style);
            let reference = storage.reference(tenant, "photo.jpg").unwrap();
            let url = storage
                .presigned_url(tenant, &reference, 300)
                .unwrap()
                .unwrap();
            assert!(url.starts_with(address), "{url}");
            assert!(url.contains("&X-Amz-Signature="));
        }
    }

    /// The worked example in AWS's "Authenticating Requests: Using Query Parameters".
    #[test]
    fn signatures_match_the_aws_example() {
        let storage = BucketStorage {
            scheme: "https".into(),
            host: "examplebucket.s3.amazonaws.com".into(),
            path_prefix: String::new(),
            region: "us-east-1".into(),
            access_key_id: "AKIAIOSFODNN7EXAMPLE".into(),
            secret_access_key: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY".into(),
        };
        let now = "2013-05-24T00:00:00Z".parse().unwrap();
        let url = storage.signed_url(&Method::GET, "test.txt", 86400, now);
        assert!(
            url.ends_with(
                "X-Amz-Signature=aeeed9bbccd4d02ee5c0109b86d86835f995330da4c265957d157751f604d404"
            ),
            "{url}"
        );
    }
}
