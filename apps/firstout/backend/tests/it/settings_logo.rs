//! Company logo upload and PDF embedding.

use actix_web::http::Method;
use firstout_backend::{
    application::ports::{BoundedFile, Storage},
    domain::error::Result,
};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;
use uuid::Uuid;

use crate::support::{Client, TestApp, pdf};

/// 40 by 30 pixels of one colour.
const TINY_JPEG: &[u8] = include_bytes!("fixtures/logo.jpg");

struct LogoSaveGate {
    entered: tokio::sync::oneshot::Sender<String>,
    resume: mpsc::Receiver<()>,
    fail_write: bool,
}

struct PausedLogoSave {
    storage: Arc<dyn Storage>,
    gate: Mutex<Option<LogoSaveGate>>,
}

impl Storage for PausedLogoSave {
    fn save(&self, tenant: Uuid, path: &str, data: &[u8]) -> Result<String> {
        self.storage.save(tenant, path, data)
    }

    fn read(&self, tenant: Uuid, key: &str) -> Result<Option<Vec<u8>>> {
        self.storage.read(tenant, key)
    }

    fn read_bounded(&self, tenant: Uuid, key: &str, limit: usize) -> Result<BoundedFile> {
        self.storage.read_bounded(tenant, key, limit)
    }

    fn overwrite(&self, tenant: Uuid, key: &str, data: &[u8]) -> Result<()> {
        self.storage.overwrite(tenant, key, data)?;
        let gate = self.gate.lock().unwrap().take();
        if let Some(gate) = gate {
            gate.entered.send(key.to_owned()).unwrap();
            let _ = gate.resume.recv_timeout(Duration::from_secs(8));
            if gate.fail_write {
                return Err(firstout_backend::domain::error::Error::internal(
                    "test storage write failed",
                ));
            }
        }
        Ok(())
    }

    fn delete(&self, tenant: Uuid, key: &str) -> Result<()> {
        self.storage.delete(tenant, key)
    }

    fn reference(&self, tenant: Uuid, path: &str) -> Result<String> {
        self.storage.reference(tenant, path)
    }

    fn presigned_url(&self, tenant: Uuid, key: &str, seconds: u32) -> Result<Option<String>> {
        self.storage.presigned_url(tenant, key, seconds)
    }
}

#[actix_web::test]
async fn logo_save_releases_the_pool_and_team_and_discards_the_stage_after_revocation() {
    use firstout_backend::{app::InProcess, state::AppState};

    use crate::support::factories::{concurrency::RowLock, roles::create_role};

    let app = TestApp::new().await;
    let owner = app.owner().await;
    let path = "/api/v1/settings/logo";
    let form = [("logo", "logo.jpg", "image/jpeg", TINY_JPEG)];
    owner
        .request(Method::POST, path)
        .multipart(&[], &form)
        .send()
        .await
        .expect(200);
    let original = owner.get(path).await;
    assert_eq!(original.status(), 200);
    create_role(&owner, "Logo editor", &["settings.mutate"]).await;
    let _staff = app.staff("logo-editor@example.com", "logo-editor").await;

    let (entered, observed) = tokio::sync::oneshot::channel();
    let (release, resume) = mpsc::channel();
    let base = app.state_with_pool(1);
    let mut ports = base.ports().clone();
    let storage = ports.storage.clone();
    ports.storage = Arc::new(PausedLogoSave {
        storage: storage.clone(),
        gate: Mutex::new(Some(LogoSaveGate {
            entered,
            resume,
            fail_write: false,
        })),
    });
    let state = AppState::new(base.config().clone(), ports, base.db().clone());
    let service = InProcess::new(state.clone()).await;
    let staff_token = app.token_for("logo-editor@example.com").sign();
    let staff = Client::new(service.clone()).with_bearer(&staff_token);
    let owner_token = app.token_for("owner@example.com").sign();
    let same_pool = Client::new(service).with_bearer(&owner_token);
    let upload = staff
        .request(Method::POST, path)
        .multipart(&[], &form)
        .send();
    let revoke = async {
        let staged = tokio::time::timeout(Duration::from_secs(3), observed)
            .await
            .unwrap()
            .unwrap();
        let me =
            tokio::time::timeout(Duration::from_secs(1), same_pool.get("/api/v1/auth/me")).await;
        if me.is_ok() {
            assert!(
                state.ports().images.try_start().is_some(),
                "JPEG is already encoded"
            );
            let team = app.team_id().to_string();
            let mut team_lock = RowLock::hold_as_written(
                &app,
                "SELECT id FROM teams WHERE id = $1::uuid FOR UPDATE NOWAIT",
                &team,
            );
            team_lock.change(
                "DELETE FROM role_permissions WHERE key = 'settings.mutate'
                 AND role_id = (SELECT id FROM roles WHERE slug = 'logo-editor' AND team_id = $1::uuid)",
                &team,
            );
            team_lock.release();
        }
        release.send(()).unwrap();
        assert_eq!(
            me.expect("a pending logo save held the only database connection")
                .status(),
            200
        );
        staged
    };
    let (refused, staged) = futures_util::future::join(upload, revoke).await;
    assert_eq!(refused.status(), 403, "{}", refused.text());
    assert!(storage.read(app.team_id(), &staged).unwrap().is_none());
    let stored = same_pool.get(path).await;
    assert_eq!(stored.status(), 200);
    assert_eq!(stored.bytes(), original.bytes());
    assert_eq!(stored.header("etag"), original.header("etag"));
}

#[actix_web::test]
async fn logo_save_cleans_up_an_unacknowledged_storage_write() {
    use std::net::TcpListener;

    use actix_web::HttpServer;
    use firstout_backend::{app::create, application::settings, state::AppState};

    let app = TestApp::new().await;
    let owner = app.owner().await;
    let path = "/api/v1/settings/logo";
    let form = [("logo", "logo.jpg", "image/jpeg", TINY_JPEG)];
    owner
        .request(Method::POST, path)
        .multipart(&[], &form)
        .send()
        .await
        .expect(200);
    let old = owner.get(path).await;
    let old_key = app.tx(settings::logo_key).unwrap();
    let base = app.state();
    let mut ports = base.ports().clone();
    let storage = ports.storage.clone();
    let (entered, observed) = tokio::sync::oneshot::channel();
    let (release, resume) = mpsc::channel();
    release.send(()).unwrap();
    ports.storage = Arc::new(PausedLogoSave {
        storage: storage.clone(),
        gate: Mutex::new(Some(LogoSaveGate {
            entered,
            resume,
            fail_write: true,
        })),
    });
    let state = AppState::new(base.config().clone(), ports, base.db().clone());
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}{path}", listener.local_addr().unwrap());
    let server = HttpServer::new(move || create(state.clone()))
        .workers(1)
        .disable_signals()
        .listen(listener)
        .unwrap()
        .run();
    let handle = server.handle();
    let running = actix_web::rt::spawn(server);
    let token = app.token_for("owner@example.com").sign();
    let http = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();
    let body = [
        b"--logo-form\r\nContent-Disposition: form-data; name=\"logo\"; filename=\"logo.jpg\"\r\nContent-Type: image/jpeg\r\n\r\n".as_slice(),
        TINY_JPEG,
        b"\r\n--logo-form--\r\n",
    ]
    .concat();
    let post = || {
        http.post(&url)
            .header("host", "test")
            .header("content-type", "multipart/form-data; boundary=logo-form")
            .body(body.clone())
    };
    let denied = post().send().await.unwrap();
    assert_eq!(denied.status(), 401);
    let failed = post().bearer_auth(&token).send().await.unwrap();
    assert_eq!(failed.status(), 500);
    let staged = observed.await.unwrap();
    assert!(storage.read(app.team_id(), &staged).unwrap().is_none());
    let get = || http.get(&url).header("host", "test").bearer_auth(&token);
    let stored = get().send().await.unwrap();
    assert_eq!(stored.status(), 200);
    assert_eq!(stored.headers()["etag"].to_str().ok(), old.header("etag"));
    assert_eq!(stored.bytes().await.unwrap().as_ref(), old.bytes());

    // Keep the existing row while making its next attempted reference update fail.
    app.sql(
        "ALTER TABLE team_settings ADD CONSTRAINT test_logo_write_refusal
         CHECK (logo_storage_key IS NULL) NOT VALID",
        &[],
    );
    let before = app.fakes().storage.calls().len();
    let failed = post().bearer_auth(&token).send().await.unwrap();
    assert_eq!(failed.status(), 500);
    let calls = app.fakes().storage.calls();
    let staged = calls[before..]
        .iter()
        .find_map(|call| call.strip_prefix("overwrite "))
        .unwrap();
    assert!(storage.read(app.team_id(), staged).unwrap().is_none());
    assert_eq!(
        app.tx(settings::logo_key).as_deref(),
        Some(old_key.as_str())
    );
    app.sql(
        "ALTER TABLE team_settings DROP CONSTRAINT test_logo_write_refusal",
        &[],
    );

    let replaced = post().bearer_auth(&token).send().await.unwrap();
    assert_eq!(replaced.status(), 200);
    let stored = get().send().await.unwrap();
    assert_eq!(stored.status(), 200);
    assert_ne!(stored.headers()["etag"].to_str().ok(), old.header("etag"));
    assert!(storage.read(app.team_id(), &old_key).unwrap().is_none());
    handle.stop(false).await;
    running.await.unwrap().unwrap();
}

#[actix_web::test]
async fn logo_put_404_keeps_the_live_key_bytes_and_etag() {
    use std::{
        net::TcpListener,
        sync::atomic::{AtomicBool, Ordering},
    };

    use actix_web::{App, HttpRequest, HttpResponse, HttpServer, web};
    use firstout_backend::{
        app::InProcess, application::settings, infrastructure::storage::BucketStorage,
        state::AppState,
    };

    #[derive(Default)]
    struct Bucket {
        refuse_put: AtomicBool,
        object: Mutex<Option<(String, web::Bytes)>>,
        requests: Mutex<Vec<(Method, String)>>,
    }

    async fn object(req: HttpRequest, body: web::Bytes, bucket: web::Data<Bucket>) -> HttpResponse {
        let path = req.path().to_owned();
        bucket
            .requests
            .lock()
            .unwrap()
            .push((req.method().clone(), path.clone()));
        let mut object = bucket.object.lock().unwrap();
        let exists = object.as_ref().is_some_and(|(key, _)| *key == path);
        match *req.method() {
            Method::PUT if bucket.refuse_put.load(Ordering::SeqCst) => {
                HttpResponse::NotFound().finish()
            }
            Method::PUT => {
                *object = Some((path, body));
                HttpResponse::Ok().finish()
            }
            Method::GET if exists => HttpResponse::Ok().body(object.as_ref().unwrap().1.clone()),
            Method::DELETE if exists => {
                object.take();
                HttpResponse::NoContent().finish()
            }
            _ => HttpResponse::NotFound().finish(),
        }
    }

    let app = TestApp::new().await;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let bucket = web::Data::new(Bucket::default());
    let bucket_data = bucket.clone();
    let server = HttpServer::new(move || {
        App::new()
            .app_data(bucket_data.clone())
            .default_service(web::to(object))
    })
    .workers(1)
    .disable_signals()
    .listen(listener)
    .unwrap()
    .run();
    let handle = server.handle();
    let running = actix_web::rt::spawn(server);

    let base = app.state();
    let mut config = base.config().clone();
    config.bucket_name = "test-bucket".into();
    config.aws_endpoint_url_s3 = endpoint;
    config.aws_s3_url_style = Some("path".into());
    config.aws_access_key_id = "fixture-access".into();
    config.aws_secret_access_key = "fixture-secret".into();
    let mut ports = base.ports().clone();
    ports.storage = Arc::new(BucketStorage::new(&config));
    let state = AppState::new(config, ports, base.db().clone());
    let token = app.token_for("owner@example.com").sign();
    let client = Client::new(InProcess::new(state).await).with_bearer(&token);
    let path = "/api/v1/settings/logo";
    let file = [("logo", "logo.jpg", "image/jpeg", TINY_JPEG)];
    let upload = || {
        client
            .request(Method::POST, path)
            .multipart(&[], &file)
            .send()
    };
    upload().await.expect(200);
    let old_key = app.tx(settings::logo_key).unwrap();
    let old = client.get(path).await;
    assert_eq!(old.status(), 200);
    bucket.refuse_put.store(true, Ordering::SeqCst);
    let failed = upload().await;
    let key = app.tx(settings::logo_key);
    let stored = client.get(path).await;
    let requests = bucket.requests.lock().unwrap().clone();
    handle.stop(false).await;
    running.await.unwrap().unwrap();

    assert_eq!(failed.status(), 500, "{}", failed.text());
    assert_eq!(key.as_deref(), Some(old_key.as_str()));
    assert_eq!(stored.status(), 200);
    assert_eq!(stored.bytes(), old.bytes());
    assert_eq!(stored.header("etag"), old.header("etag"));
    let old_path = format!("/test-bucket/{old_key}");
    assert!(
        requests
            .iter()
            .any(|(method, key)| *method == Method::PUT && *key != old_path)
    );
    assert!(!requests.contains(&(Method::DELETE, old_path)));
}

#[actix_web::test]
async fn multipart_logo_uses_the_last_scalar_part() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let path = "/api/v1/settings/logo";
    let jpeg = ("logo", "correct.jpg", "image/jpeg", TINY_JPEG);
    let invalid = (
        "logo",
        "invalid.txt",
        "text/plain",
        b"not an image".as_slice(),
    );
    owner
        .request(Method::POST, path)
        .multipart(&[("extra", "ignored")], &[invalid, jpeg])
        .send()
        .await
        .expect(200);
    assert_eq!(
        owner.get(path).await.header("content-type"),
        Some("image/jpeg")
    );
    let invalid_last = owner
        .request(Method::POST, path)
        .multipart(&[], &[jpeg, invalid])
        .send()
        .await;
    assert_eq!(
        invalid_last.expect(400)["detail"],
        "Logo must be JPEG or PNG"
    );
}

async fn printed(owner: &Client, customer: &Value, date: &str, item: &str, price: &str) -> Vec<u8> {
    let body = json!({
        "customer_id": customer["id"],
        "issue_date": date,
        "lines": [{"description": item, "qty": 1, "unit_ex_vat": price}],
    });
    let invoice = owner.post("/api/v1/invoices", body).await.expect(201);
    let path = format!("/api/v1/invoices/{}/pdf", invoice["id"].as_str().unwrap());
    let pdf = owner.get(&path).await;
    assert_eq!(pdf.status(), 200, "{}", pdf.text());
    pdf.bytes().to_vec()
}

#[actix_web::test]
async fn test_invoice_pdf_ok_with_and_without_logo() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let customer = owner
        .post("/api/v1/customers", json!({"name": "Invoice Customer"}))
        .await
        .expect(201);
    let without = printed(&owner, &customer, "2026-09-01", "Table", "1000.00").await;
    assert!(!pdf::text(&without).is_empty());

    let upload = owner
        .request(Method::POST, "/api/v1/settings/logo")
        .multipart(&[], &[("logo", "logo.jpg", "image/jpeg", TINY_JPEG)])
        .send()
        .await;
    assert_eq!(upload.status(), 200, "{}", upload.text());

    let with_logo = printed(&owner, &customer, "2026-09-02", "Chair", "500.00").await;
    assert!(!pdf::pages(&with_logo).is_empty());
}
