//! Small, cached product photos: sizes, versions, headers and storage traffic.
//!
//! Python counts the calls to a fake bucket. Here the fake storage keeps real files and lists
//! the calls the app made: a read is the bucket's `get`, a save or an overwrite its `put`.

use std::{cell::Cell, fs, os::unix::fs::PermissionsExt, path::PathBuf};

use actix_web::http::Method;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{
    Client, Response, TestApp,
    factories::{
        photos::{dimensions, jpeg, sha256},
        rows::column,
        skus::{id, sku, sku_path},
    },
    row,
};

const IMMUTABLE: &str = "private, max-age=31536000, immutable";
const REVALIDATE: &str = "private, no-cache";
/// For photos whose shade does not matter.
const GREY: u8 = 90;

/// Stored files and the traffic since the last look.
struct Bucket<'a> {
    app: &'a TestApp,
    seen: Cell<usize>,
}

impl<'a> Bucket<'a> {
    fn new(app: &'a TestApp) -> Self {
        Self {
            app,
            seen: Cell::new(0),
        }
    }

    /// Puts a file in storage under a name from before tenant folders. Returns its key.
    fn put(&self, name: &str, data: &[u8]) -> String {
        let path = self.app.fakes().storage.folder().join("skus").join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, data).unwrap();
        path.to_str().unwrap().to_owned()
    }

    /// (reads, writes) since the last call.
    fn taken(&self) -> (usize, usize) {
        let calls = self.app.fakes().storage.calls();
        let new = &calls[self.seen.replace(calls.len())..];
        let count = |methods: &[&str]| {
            let named = |call: &&String| methods.contains(&call.split(' ').next().unwrap());
            new.iter().filter(named).count()
        };
        (count(&["read"]), count(&["save", "overwrite"]))
    }

    /// Where this business's small copies are.
    fn copies_folder(&self) -> PathBuf {
        let tenant = format!("tenants/{}", self.app.team_id());
        self.app
            .fakes()
            .storage
            .folder()
            .join(tenant)
            .join("derived")
    }

    fn copies(&self) -> Vec<PathBuf> {
        let Ok(files) = fs::read_dir(self.copies_folder()) else {
            return Vec::new();
        };
        files.map(|file| file.unwrap().path()).collect()
    }

    /// The only small copy there is.
    #[track_caller]
    fn copy(&self) -> PathBuf {
        let mut copies = self.copies();
        assert_eq!(copies.len(), 1, "{copies:?}");
        copies.remove(0)
    }
}

/// The path of a new SKU, which has no photo.
async fn create_sku(client: &Client) -> String {
    let created = sku("PH-1").create(client).await;
    assert_eq!(created.get("photo_version"), Some(&Value::Null));
    sku_path(&created)
}

async fn upload(client: &Client, path: &str, data: &[u8]) -> Value {
    client
        .request(Method::POST, &format!("{path}/photo"))
        .multipart(&[], &[("photo", "photo.jpg", "image/jpeg", data)])
        .send()
        .await
        .expect(200)
}

/// Points the SKU at stored photos, as the curated import does, and returns the version.
async fn set_key(app: &TestApp, client: &Client, path: &str, column: &str, key: &str) -> String {
    let set = format!("UPDATE skus SET {column} = $2 WHERE id = $1::uuid");
    app.sql(&set, &[sku_id(path), key]);
    version(client, path).await
}

async fn set_gallery(app: &TestApp, client: &Client, path: &str, keys: [&str; 3]) -> String {
    app.sql(
        "UPDATE skus SET gallery_photo_keys = ARRAY[$2, $3, $4] WHERE id = $1::uuid",
        &[sku_id(path), keys[0], keys[1], keys[2]],
    );
    version(client, path).await
}

fn sku_id(path: &str) -> &str {
    path.rsplit('/').next().unwrap()
}

async fn version(client: &Client, path: &str) -> String {
    let sku = client.get(path).await.expect(200);
    sku["photo_version"].as_str().unwrap().to_owned()
}

async fn get_if_none_match(client: &Client, path: &str, tag: &str) -> Response {
    let request = client.request(Method::GET, path);
    request.header("If-None-Match", tag).send().await
}

#[track_caller]
fn assert_varies_by_caller(photo: &Response) {
    let vary = photo.header("vary").unwrap().to_lowercase();
    assert!(vary.contains("authorization"), "{vary}");
}

#[actix_web::test]
async fn test_small_copy_is_made_once_for_a_legacy_key_and_304_reads_nothing() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let bucket = Bucket::new(&app);
    let path = create_sku(&owner).await;
    let legacy = bucket.put("legacy.jpg", &jpeg(1000, 1000, GREY));
    let version = set_key(&app, &owner, &path, "photo_storage_key", &legacy).await;
    let url = format!("{path}/photo?size=thumb&v={version}");

    let first = owner.get(&url).await;
    assert_eq!(first.status(), 200, "{}", first.text());
    // A missed copy, the original, then one put of the new copy.
    assert_eq!(bucket.taken(), (2, 1));
    let copy = bucket.copy();

    let second = owner.get(&url).await;
    assert_eq!(second.bytes(), first.bytes());
    assert_eq!(first.bytes(), fs::read(&copy).unwrap());
    assert_eq!(bucket.taken(), (1, 0));

    let etag = first.header("etag").unwrap();
    let weak = format!("W/{etag}");
    let listed = format!("\"other\", {etag}");
    for sent in [etag, &weak, &listed, "*"] {
        let cached = get_if_none_match(&owner, &url, sent).await;
        assert_eq!(cached.status(), 304, "{sent}");
        assert_eq!(cached.bytes(), b"");
        assert_eq!(cached.header("etag"), Some(etag));
        assert_eq!(cached.header("cache-control"), Some(IMMUTABLE));
        assert_varies_by_caller(&cached);
    }
    assert_eq!(bucket.taken(), (0, 0));

    // Another size of the same photo is another image.
    let other = get_if_none_match(&owner, &format!("{path}/photo?size=card"), etag).await;
    assert_eq!(other.status(), 200);
    assert_ne!(other.header("etag"), Some(etag));
}

#[actix_web::test]
async fn test_browser_keeps_an_image_only_under_its_current_version() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let path = create_sku(&owner).await;
    let uploaded = upload(&owner, &path, &jpeg(300, 300, GREY)).await;
    let version = uploaded["photo_version"].as_str().unwrap();
    for (query, expected) in [
        (format!("?v={version}"), IMMUTABLE),
        (format!("?size=thumb&v={version}"), IMMUTABLE),
        (String::new(), REVALIDATE),
        ("?size=thumb".into(), REVALIDATE),
        ("?v=".into(), REVALIDATE),
        ("?v=stale".into(), REVALIDATE),
    ] {
        let photo = owner.get(&format!("{path}/photo{query}")).await;
        assert_eq!(photo.status(), 200, "{query}");
        assert_eq!(photo.header("cache-control"), Some(expected), "{query}");
        assert!(!photo.header("etag").unwrap().is_empty());
        assert_varies_by_caller(&photo);
    }
}

#[actix_web::test]
async fn test_every_photo_change_gives_a_new_version_and_new_small_copies() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let bucket = Bucket::new(&app);
    let path = create_sku(&owner).await;
    let uploaded = upload(&owner, &path, &jpeg(400, 200, GREY)).await;
    let first = uploaded["photo_version"].as_str().unwrap().to_owned();
    let old_thumb = format!("{path}/photo?size=thumb&v={first}");
    assert_eq!(dimensions(owner.get(&old_thumb).await.bytes()), (160, 80));

    let put = |name: &str, height: u16| bucket.put(name, &jpeg(400, height, GREY));
    let [a, b, c] = ["a.jpg", "b.jpg", "c.jpg"].map(|name| put(name, 400));
    let (setting, detail, second) = (put("s.jpg", 800), put("d.jpg", 100), put("e.jpg", 200));
    let set = async |column: &str, key: &str| set_key(&app, &owner, &path, column, key).await;
    let mut versions = vec![
        first,
        set("setting_photo_storage_key", &setting).await,
        set_gallery(&app, &owner, &path, [&a, &b, &c]).await,
        set_gallery(&app, &owner, &path, [&b, &a, &c]).await,
        set("detail_photo_storage_key", &detail).await,
        set("second_detail_photo_storage_key", &second).await,
    ];
    versions.sort();
    versions.dedup();
    assert_eq!(versions.len(), 6);

    let replaced = owner.get(&old_thumb).await;
    assert_eq!(dimensions(replaced.bytes()), (160, 160));
    assert_eq!(replaced.header("cache-control"), Some(REVALIDATE));

    // Slots 1 to 6: gallery, setting, detail, second detail.
    let mut heights = Vec::new();
    for slot in 1..=6 {
        let photo = format!("{path}/photo?slot={slot}&size=thumb");
        heights.push(dimensions(owner.get(&photo).await.bytes()).1);
    }
    assert_eq!(heights, [160, 160, 160, 160, 40, 80]);
}

#[actix_web::test]
async fn test_missing_photos_are_404_and_any_staff_member_may_look() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let bucket = Bucket::new(&app);
    let path = create_sku(&owner).await;
    let url = format!("{path}/photo");
    let thumb = format!("{url}?size=thumb");
    let unknown = format!("/api/v1/skus/{}/photo", Uuid::new_v4());
    for photo in [&url, &unknown] {
        for query in ["", "?size=thumb"] {
            let missing = owner.get(&format!("{photo}{query}")).await;
            assert_eq!(
                missing.expect(404),
                json!({"detail": "SKU photo not found"})
            );
            assert_eq!(missing.header("cache-control"), None);
        }
    }

    let gone = bucket.put("gone.jpg", b"");
    fs::remove_file(&gone).unwrap();
    set_key(&app, &owner, &path, "photo_storage_key", &gone).await;
    assert_eq!(owner.get(&thumb).await.status(), 404);
    assert_eq!(owner.get(&url).await.status(), 404);
    bucket.put("gone.jpg", &jpeg(400, 400, GREY));
    let no_slot = owner.get(&format!("{thumb}&slot=2")).await;
    assert_eq!(no_slot.status(), 404);
    let bad_slot = owner.get(&format!("{thumb}&slot=7")).await;
    assert_eq!(bad_slot.status(), 422);

    let found = owner.get(&thumb).await;
    let etag = found.header("etag").unwrap();
    let till = app.staff("photo-till@example.com", "till").await;
    assert_eq!(till.get(&thumb).await.status(), 200);
    let anonymous = app.anonymous();
    assert_eq!(anonymous.get(&thumb).await.status(), 401);
    let unsigned = get_if_none_match(&anonymous, &thumb, etag).await;
    assert_eq!(unsigned.status(), 401);
}

#[actix_web::test]
async fn test_copy_write_failure_returns_the_thumbnail_and_decode_failure_is_not_cached() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let bucket = Bucket::new(&app);
    let path = create_sku(&owner).await;
    let key = bucket.put("x.jpg", &jpeg(400, 400, GREY));
    set_key(&app, &owner, &path, "photo_storage_key", &key).await;
    let url = format!("{path}/photo?size=thumb");

    // Python's bucket refuses the put. Here nothing can be written to the copies' folder.
    let copies = bucket.copies_folder();
    let allow = |mode: u32| {
        fs::set_permissions(&copies, fs::Permissions::from_mode(mode)).unwrap();
    };
    fs::create_dir_all(&copies).unwrap();
    allow(0o555);
    let photo = owner.get(&url).await;
    allow(0o755);
    assert_eq!(photo.status(), 200, "{}", photo.text());
    assert_eq!(dimensions(photo.bytes()), (160, 160));
    assert!(bucket.copies().is_empty());

    bucket.put("x.jpg", b"not an image");
    let broken = owner.get(&url).await;
    assert_eq!(broken.status(), 500);
    assert_eq!(broken.header("cache-control"), Some("no-store"));
    assert!(bucket.copies().is_empty());
}

#[actix_web::test]
async fn test_bucket_repairs_an_incomplete_thumbnail() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let bucket = Bucket::new(&app);
    let path = create_sku(&owner).await;
    let key = bucket.put("synthetic.jpg", &jpeg(400, 400, GREY));
    set_key(&app, &owner, &path, "photo_storage_key", &key).await;
    let url = format!("{path}/photo?size=thumb");
    let first = owner.get(&url).await;
    assert_eq!(first.status(), 200, "{}", first.text());
    let whole = first.bytes();
    fs::write(bucket.copy(), &whole[..50]).unwrap();
    bucket.taken();

    assert_eq!(owner.get(&url).await.bytes(), whole);
    assert_eq!(bucket.taken(), (2, 1));
    assert_eq!(owner.get(&url).await.bytes(), whole);
    assert_eq!(bucket.taken(), (1, 0));
}

#[actix_web::test]
async fn test_every_sku_response_carries_the_same_version() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let path = create_sku(&owner).await;
    let uploaded = upload(&owner, &path, &jpeg(300, 300, GREY)).await;
    let version = uploaded["photo_version"].as_str().unwrap();
    assert!(!version.is_empty());
    // The old frontend still reads these.
    let key = uploaded["photo_storage_key"].as_str().unwrap();
    assert!(!key.is_empty());
    assert_eq!(uploaded["gallery_photo_count"], 0);

    let our_ref = uploaded["our_ref"].as_str().unwrap();
    let listed = owner.get(&format!("/api/v1/skus?q={our_ref}")).await.json();
    let overview = owner.get(&format!("{path}/overview")).await.json();
    let found = owner.get(&format!("/api/v1/search?q={our_ref}")).await;
    let found = found.json();
    assert_eq!(found["skus"].as_array().unwrap().len(), 1);
    let hit = row(&found["skus"], "id", id(&uploaded));
    let rows = owner
        .post(
            "/api/v1/record-workspaces/skus/query",
            json!({"q": our_ref}),
        )
        .await
        .expect(200);
    assert_eq!(hit["has_photo"], true);
    for carrier in [&listed[0], &overview["sku"], hit, &rows["items"][0]] {
        assert_eq!(carrier["photo_version"], version);
    }
    // Python's `photo_version` of the stored row: the digest of its only key.
    let stored = column(&app, "skus", "photo_storage_key", sku_id(&path));
    assert_eq!(sha256(stored.as_str().unwrap().as_bytes())[..16], *version);
}

#[actix_web::test]
async fn test_logo_is_revalidated_without_reading_storage() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let bucket = Bucket::new(&app);
    let url = "/api/v1/settings/logo";
    let put_logo = async |shade: u8| {
        let logo = jpeg(80, 40, shade);
        owner
            .request(Method::POST, url)
            .multipart(&[], &[("logo", "logo.jpg", "image/jpeg", &logo)])
            .send()
            .await
            .expect(200);
    };

    put_logo(200).await;
    let first = owner.get(url).await;
    assert_eq!(first.status(), 200, "{}", first.text());
    assert_eq!(first.header("cache-control"), Some(REVALIDATE));
    let etag = first.header("etag").unwrap();
    bucket.taken();
    let cached = get_if_none_match(&owner, url, etag).await;
    assert_eq!(cached.status(), 304);
    assert_eq!(bucket.taken(), (0, 0));

    put_logo(30).await;
    let replaced = get_if_none_match(&owner, url, etag).await;
    assert_eq!(replaced.status(), 200);
    assert_ne!(sha256(replaced.bytes()), sha256(first.bytes()));
}

/// iPhones send HEIC. Each file is 64 by 32 pixels, red on the left and blue on the right, and
/// says how to turn it: in HEIF's own property, which counts, or in EXIF only, which does not.
/// Made with pillow-heif.
#[actix_web::test]
async fn heic_photos_are_stored_upright_as_jpegs() {
    const RED: bool = true;
    const BLUE: bool = false;
    let app = TestApp::new().await;
    let owner = app.owner().await;
    type Photo = (&'static str, &'static [u8], (u16, u16), [bool; 2]);
    let files: [Photo; 5] = [
        (
            "plain",
            include_bytes!("fixtures/heic/plain.heic"),
            (64, 32),
            [RED, BLUE],
        ),
        (
            "turned right",
            include_bytes!("fixtures/heic/right.heic"),
            (32, 64),
            [RED, BLUE],
        ),
        (
            "turned left",
            include_bytes!("fixtures/heic/left.heic"),
            (32, 64),
            [BLUE, RED],
        ),
        (
            "EXIF only",
            include_bytes!("fixtures/heic/exif.heic"),
            (64, 32),
            [RED, BLUE],
        ),
        (
            "AVIF",
            include_bytes!("fixtures/heic/right.avif"),
            (32, 64),
            [RED, BLUE],
        ),
    ];
    for (name, file, size, ends) in files {
        let created = sku(name).create(&owner).await;
        let path = sku_path(&created);
        upload(&owner, &path, file).await;
        let stored = owner.get(&format!("{path}/photo")).await;
        assert_eq!(dimensions(stored.bytes()), size, "{name}");
        let photo = image::load_from_memory(stored.bytes()).unwrap().into_rgb8();
        let corners = [(4, 4), (u32::from(size.0) - 5, u32::from(size.1) - 5)];
        let is_red = corners.map(|(x, y)| {
            let [red, green, blue] = photo.get_pixel(x, y).0;
            assert!(
                red.abs_diff(blue) > 120 && green < 60,
                "{name} {red} {green} {blue}"
            );
            red > blue
        });
        assert_eq!(is_red, ends, "{name}");
    }
}

#[actix_web::test]
async fn test_monochrome_and_legacy_photos_are_stored_as_jpegs() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let files: [(&str, &[u8]); 5] = [
        ("bmp", include_bytes!("fixtures/legacy_photos/grey.bmp")),
        ("tiff", include_bytes!("fixtures/legacy_photos/grey.tiff")),
        (
            "bigtiff",
            include_bytes!("fixtures/legacy_photos/grey.bigtiff"),
        ),
        ("heif", include_bytes!("fixtures/legacy_photos/grey.heif")),
        ("avif", include_bytes!("fixtures/legacy_photos/grey.avif")),
    ];
    for (name, bytes) in files {
        let record = sku(&format!("PHOTO-{name}")).create(&owner).await;
        let path = sku_path(&record);
        let photo_path = format!("{path}/photo");
        owner
            .request(Method::POST, &photo_path)
            .multipart(&[], &[("photo", name, "application/octet-stream", bytes)])
            .send()
            .await
            .expect(200);
        let photo = owner.get(&photo_path).await;
        assert_eq!(photo.status(), 200, "{name}");
        assert_eq!(photo.bytes().get(..2), Some(&[0xFF, 0xD8][..]), "{name}");
        assert_eq!(dimensions(photo.bytes()), (32, 24), "{name}");
        let rgb = image::load_from_memory(photo.bytes()).unwrap().into_rgb8();
        let [red, green, blue] = rgb.get_pixel(8, 8).0;
        assert_eq!([red, red], [green, blue], "{name}");
        assert!(
            red.abs_diff(127) <= 1,
            "{name}: expected mid-grey, got {red}"
        );
    }
}

#[actix_web::test]
async fn test_palette_tiff_and_ppm_upload_as_rgb_jpeg() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let images: [(&str, &[u8]); 3] = [
        (
            "palette.tiff",
            include_bytes!("fixtures/legacy_photos/palette.tiff"),
        ),
        (
            "palette-4bit.tiff",
            include_bytes!("fixtures/legacy_photos/palette-4bit.tiff"),
        ),
        (
            "palette.ppm",
            include_bytes!("fixtures/legacy_photos/palette.ppm"),
        ),
    ];
    for (name, bytes) in images {
        let item = sku(name).create(&owner).await;
        let path = sku_path(&item);
        upload(&owner, &path, bytes).await;
        let served = owner.get(&format!("{path}/photo")).await;
        assert_eq!(served.status(), 200, "{name}");
        assert!(served.bytes().starts_with(b"\xff\xd8"), "{name}");
        assert_eq!(dimensions(served.bytes()), (32, 24), "{name}");
        let rgb = image::load_from_memory(served.bytes()).unwrap().into_rgb8();
        // The reference pixels are from the same uploads to Python. JPEG encoders
        // can differ slightly when converting to and back from YCbCr.
        for (x, expected) in [(8, [210, 35, 18]), (24, [7, 25, 211])] {
            let actual = rgb.get_pixel(x, 8).0;
            assert!(
                actual
                    .into_iter()
                    .zip(expected)
                    .all(|(a, b)| a.abs_diff(b) <= 5),
                "{name} at x={x}: {actual:?} vs {expected:?}"
            );
        }
    }
}

const LEGACY_24MP: &[u8] = include_bytes!("fixtures/legacy_photos/legacy-24mp.jpg");

#[actix_web::test]
async fn test_upload_keeps_supported_24mp_jpeg() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let path = create_sku(&owner).await;
    upload(&owner, &path, LEGACY_24MP).await;
    let stored = owner.get(&format!("{path}/photo")).await;
    assert_eq!(stored.status(), 200);
    assert_eq!(dimensions(stored.bytes()), (2048, 1365));
}

#[actix_web::test]
async fn test_cold_derivative_keeps_supported_24mp_jpeg() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let bucket = Bucket::new(&app);
    let path = create_sku(&owner).await;
    let original = bucket.put("legacy-24mp.jpg", LEGACY_24MP);
    set_key(&app, &owner, &path, "photo_storage_key", &original).await;
    let address = format!("{path}/photo?size=thumb");
    let cold = owner.get(&address).await;
    assert_eq!(cold.status(), 200, "{}", cold.text());
    assert_eq!(dimensions(cold.bytes()), (160, 107));
    assert_eq!(bucket.taken(), (2, 1));
    let warm = owner.get(&address).await;
    assert_eq!(cold.bytes(), warm.bytes());
    assert_eq!(bucket.taken(), (1, 0));
    assert_eq!(fs::read(original).unwrap(), LEGACY_24MP);
}

#[actix_web::test]
async fn test_reversed_palette_and_plain_pnm_comments_match_pillow() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    type PhotoVector = (&'static str, &'static [u8], [[u8; 3]; 2]);
    let samples: [PhotoVector; 5] = [
        (
            "raw-fill-order",
            include_bytes!("fixtures/legacy_photos/palette-reversed.tiff"),
            [[210, 35, 18], [7, 25, 211]],
        ),
        (
            "lzw-fill-order",
            include_bytes!("fixtures/legacy_photos/palette-reversed-lzw.tiff"),
            [[210, 35, 18], [7, 25, 211]],
        ),
        (
            "plain-ppm",
            include_bytes!("fixtures/legacy_photos/plain-comment.ppm"),
            [[210, 35, 18], [7, 25, 211]],
        ),
        (
            "plain-pgm",
            include_bytes!("fixtures/legacy_photos/plain-comment.pgm"),
            [[0, 0, 0], [255, 255, 255]],
        ),
        (
            "plain-pbm",
            include_bytes!("fixtures/legacy_photos/plain-comment.pbm"),
            [[255, 255, 255], [0, 0, 0]],
        ),
    ];
    for (name, bytes, expected) in samples {
        let path = sku_path(&sku(name).create(&owner).await);
        upload(&owner, &path, bytes).await;
        let served = owner.get(&format!("{path}/photo")).await;
        assert_eq!(served.status(), 200, "{name}");
        let rgb = image::load_from_memory(served.bytes()).unwrap().into_rgb8();
        assert_eq!(rgb.dimensions(), (32, 24), "{name}");
        for (x, expected) in [8, 24].into_iter().zip(expected) {
            let actual = rgb.get_pixel(x, 8).0;
            assert!(
                actual
                    .into_iter()
                    .zip(expected)
                    .all(|(a, b)| a.abs_diff(b) <= 5),
                "{name} at x={x}: {actual:?} vs {expected:?}"
            );
        }
    }
}

#[actix_web::test]
async fn test_cold_copy_rejects_an_upload_before_collecting_its_form() {
    use std::time::Duration;

    let app = TestApp::new().await;
    let owner = app.owner().await;
    let bucket = Bucket::new(&app);
    let path = create_sku(&owner).await;
    let second = sku_path(&sku("PH-2").create(&owner).await);
    let original = bucket.put("paused.jpg", &jpeg(320, 160, GREY));
    set_key(&app, &owner, &path, "photo_storage_key", &original).await;
    let (observed, release) = app.fakes().storage.pause_read(&original);
    let cold_url = format!("{path}/photo?size=thumb");
    let uploading = format!("{second}/photo");
    let cold = owner.get(&cold_url);
    let contenders = async {
        tokio::time::timeout(Duration::from_secs(3), observed)
            .await
            .unwrap()
            .unwrap();
        app.take_statements();
        let busy = owner
            .request(Method::POST, &uploading)
            .bytes(
                "multipart/form-data",
                b"there is no multipart boundary".to_vec(),
            )
            .send()
            .await;
        let queued = app.take_statements();
        let ordinary = owner.get(&second).await;
        let _ = release.send(());
        (busy, queued, ordinary)
    };
    let (cold, (busy, queued, ordinary)) = futures_util::future::join(cold, contenders).await;
    assert_eq!(cold.status(), 200, "{}", cold.text());
    assert_eq!(busy.status(), 503, "{}", busy.text());
    assert_eq!(busy.header("cache-control"), Some("no-store"));
    assert!(
        queued.iter().any(|sql| sql.contains("memberships")),
        "{queued:#?}"
    );
    assert!(
        queued.iter().all(|sql| {
            ["FOR UPDATE", "FOR NO KEY UPDATE", "INSERT", "UPDATE"]
                .iter()
                .all(|word| !sql.contains(word))
        }),
        "{queued:#?}"
    );
    assert_eq!(ordinary.status(), 200);
    upload(&owner, &second, &jpeg(20, 20, GREY)).await;
}

#[actix_web::test]
async fn test_upload_releases_database_and_rechecks_gallery_after_decode() {
    use firstout_backend::{
        app::InProcess,
        application::ports::{ImageFailure, ImageJob, ImageProcessor, Ports},
        infrastructure::images::JpegImageProcessor,
        state::AppState,
    };
    use std::{
        sync::{Arc, Mutex, mpsc},
        time::Duration,
    };

    struct Gate {
        entered: tokio::sync::oneshot::Sender<()>,
        resume: mpsc::Receiver<()>,
    }

    struct PausedProcessor {
        real: JpegImageProcessor,
        gate: Arc<Mutex<Option<Gate>>>,
    }

    struct PausedJob {
        real: Box<dyn ImageJob>,
        gate: Arc<Mutex<Option<Gate>>>,
    }

    impl ImageProcessor for PausedProcessor {
        fn try_start(&self) -> Option<Box<dyn ImageJob>> {
            Some(Box::new(PausedJob {
                real: self.real.try_start()?,
                gate: self.gate.clone(),
            }))
        }

        fn start(&self) -> futures_util::future::BoxFuture<'_, Option<Box<dyn ImageJob>>> {
            self.real.start()
        }
    }

    impl ImageJob for PausedJob {
        fn resize_with_reserve(
            &self,
            image: &[u8],
            edge: u32,
            reserved: usize,
        ) -> Result<Vec<u8>, ImageFailure> {
            let gate = self.gate.lock().unwrap().take();
            if let Some(gate) = gate {
                let _ = gate.entered.send(());
                let _ = gate.resume.recv_timeout(Duration::from_secs(8));
            }
            self.real.resize_with_reserve(image, edge, reserved)
        }
    }

    let app = TestApp::new().await;
    let owner = app.owner().await;
    let path = create_sku(&owner).await;
    let (entered, observed) = tokio::sync::oneshot::channel();
    let (release, resume) = mpsc::channel();
    let small_pool = app.state_with_pool(1);
    let ports = Ports {
        images: Arc::new(PausedProcessor {
            real: JpegImageProcessor::default(),
            gate: Arc::new(Mutex::new(Some(Gate { entered, resume }))),
        }),
        ..small_pool.ports().clone()
    };
    let state = AppState::new(small_pool.config().clone(), ports, small_pool.db().clone());
    let client = Client::new(InProcess::new(state).await)
        .with_bearer(&app.token_for("owner@example.com").sign());
    let mut admin = app.admin();
    let data = jpeg(320, 160, GREY);
    let pending = client
        .request(Method::POST, &format!("{path}/photo"))
        .multipart(&[], &[("photo", "front.jpg", "image/jpeg", &data)])
        .send();
    let change = async {
        use diesel::{RunQueryDsl, connection::SimpleConnection, sql_types::Text};
        tokio::time::timeout(Duration::from_secs(3), observed)
            .await
            .unwrap()
            .unwrap();
        let other =
            tokio::time::timeout(Duration::from_secs(2), client.get("/api/v1/auth/me")).await;
        admin.batch_execute("SET lock_timeout = '1s'").unwrap();
        let updated = diesel::sql_query(
            "UPDATE skus SET gallery_photo_keys = ARRAY['curated-front.jpg', 'curated-room.jpg', 'curated-detail.jpg'] WHERE id = $1::uuid",
        )
        .bind::<Text, _>(sku_id(&path))
        .execute(&mut admin);
        let _ = release.send(());
        (other, updated)
    };
    let (response, (other, updated)) = futures_util::future::join(pending, change).await;
    assert_eq!(other.unwrap().status(), 200);
    assert_eq!(updated.unwrap(), 1);
    assert_eq!(response.status(), 409, "{}", response.text());
    assert_eq!(
        response.json()["detail"],
        "Replace the gallery through the curated catalogue import"
    );
    assert_eq!(Bucket::new(&app).taken(), (0, 0));
}

#[actix_web::test]
async fn test_logo_decode_error_logs_only_the_codec_category() {
    use std::{
        io,
        sync::{Arc, Mutex},
    };
    use tracing::instrument::WithSubscriber;

    #[derive(Clone)]
    struct Capture(Arc<Mutex<Vec<u8>>>);
    impl io::Write for Capture {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(data);
            Ok(data.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    // With one subscriber in the process, `tracing` asks the thread that reaches a log line first
    // whether anyone listens, and keeps the answer. Another test's thread would say no.
    let _ = tracing::subscriber::set_global_default(tracing_subscriber::registry());
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let trace = Capture(Arc::default());
    let writer = trace.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(move || writer.clone())
        .without_time()
        .with_ansi(false)
        .finish();

    let marker = "SYNTHETIC_PHOTO_FIELD_".repeat(12);
    let input =
        format!("P7\nWIDTH 32\nHEIGHT 24\nDEPTH 3\nMAXVAL 255\nTUPLTYPE RGB\n{marker} 1\nENDHDR\n");
    let refusal = owner
        .request(Method::POST, "/api/v1/settings/logo")
        .multipart(&[], &[("logo", "bad.jpg", "image/jpeg", input.as_bytes())])
        .send()
        .with_subscriber(subscriber)
        .await;
    assert_eq!(refusal.status(), 500, "{}", refusal.text());
    assert!(!refusal.text().contains("SYNTHETIC_PHOTO_FIELD_"));
    let log = trace.0.lock().unwrap();
    let log = String::from_utf8_lossy(&log);
    assert!(log.contains("image format=pnm category=decode"), "{log}");
    assert!(!log.contains("SYNTHETIC_PHOTO_FIELD_"), "{log}");
    assert!(log.len() < 512);
}

#[actix_web::test]
async fn test_cold_derivative_refuses_an_oversized_storage_object() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let bucket = Bucket::new(&app);
    let path = create_sku(&owner).await;
    let reference = bucket.put("oversized.jpg", b"");
    // Make a sparse file. No large image or large allocation is needed in this test.
    fs::OpenOptions::new()
        .write(true)
        .open(&reference)
        .unwrap()
        .set_len(64 * 1024 * 1024 + 1)
        .unwrap();
    set_key(&app, &owner, &path, "photo_storage_key", &reference).await;
    let refused = owner.get(&format!("{path}/photo?size=thumb")).await;
    assert_eq!(refused.status(), 500, "{}", refused.text());
    assert_eq!(refused.header("cache-control"), Some("no-store"));
    assert_eq!(bucket.taken(), (2, 0));
    assert!(bucket.copies().is_empty());
}

#[actix_web::test]
async fn test_photo_authorization_precedes_admission_and_multipart_parsing() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let till = app.staff("denied-photo@example.com", "till").await;
    let path = format!("{}/photo", create_sku(&owner).await);
    for busy in [false, true] {
        let permit = busy.then(|| app.state().ports().images.try_start().unwrap());
        for url in [&path, "/api/v1/settings/logo"] {
            for (client, expected) in [(app.anonymous(), 401), (till.clone(), 403)] {
                let refused = client
                    .request(Method::POST, url)
                    .bytes("multipart/form-data", b"no multipart boundary".to_vec())
                    .send()
                    .await;
                assert_eq!(
                    refused.status(),
                    expected,
                    "{url}, busy={busy}: {}",
                    refused.text()
                );
            }
        }
        drop(permit);
    }
    assert!(app.fakes().storage.calls().is_empty());
}

#[actix_web::test]
async fn test_first_logo_decode_failure_keeps_defaults_only() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    app.sql(
        "DELETE FROM document_sequences WHERE team_id = $1::uuid",
        &[&app.team_id().to_string()],
    );
    app.sql(
        "DELETE FROM team_settings WHERE team_id = $1::uuid",
        &[&app.team_id().to_string()],
    );
    for (mime, expected) in [("text/plain", 400), ("image/png", 500)] {
        let refused = owner
            .request(Method::POST, "/api/v1/settings/logo")
            .multipart(&[], &[("logo", "image.png", mime, b"unreadable image")])
            .send()
            .await;
        assert_eq!(refused.status(), expected, "{}", refused.text());
        let tenant = app.team_id().to_string();
        assert_eq!(app.value("SELECT to_jsonb(count(*)) AS value FROM team_settings WHERE team_id = $1::uuid AND logo_storage_key IS NULL", &[&tenant]), 1);
        assert_eq!(app.value("SELECT to_jsonb(count(*)) AS value FROM document_sequences WHERE team_id = $1::uuid", &[&tenant]), 0);
    }
    assert!(app.fakes().storage.calls().is_empty());
}

#[actix_web::test]
async fn test_storefront_legacy_png_becomes_a_black_jpeg() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let path = create_sku(&owner).await;
    let url = format!("{path}/photo");
    let result = owner
        .request(Method::POST, &url)
        .multipart(
            &[],
            &[(
                "photo",
                "sku.png",
                "image/png",
                crate::ops_commerce_catalogue::TINY_PNG,
            )],
        )
        .send()
        .await;
    result.expect(200);
    let response = owner.get(&url).await;
    assert_eq!(response.status(), 200);
    assert_eq!(response.header("content-type"), Some("image/jpeg"));
    let jpeg = image::load_from_memory(response.bytes())
        .unwrap()
        .into_rgb8();
    assert_eq!(jpeg.dimensions(), (1, 1));
    assert_eq!(jpeg.get_pixel(0, 0).0, [0, 0, 0]);
}

/// Pillow skips the CRC of the image data and relies on the checksum inside it. A photo whose
/// pixels are intact is stored; one that fails both is refused.
#[actix_web::test]
async fn a_png_with_a_wrong_data_crc_is_stored_and_a_corrupt_one_refused() {
    let app = TestApp::new().await;
    let owner = app.owner().await;
    let files: [(&str, &[u8], u16); 3] = [
        ("PNG-1", include_bytes!("fixtures/png/valid.png"), 200),
        (
            "PNG-2",
            include_bytes!("fixtures/png/wrong_data_crc.png"),
            200,
        ),
        (
            "PNG-3",
            include_bytes!("fixtures/png/corrupt_data.png"),
            400,
        ),
    ];
    for (name, file, status) in files {
        let path = sku_path(&sku(name).create(&owner).await);
        let request = owner.request(Method::POST, &format!("{path}/photo"));
        let photo = ("photo", "photo.png", "image/png", file);
        let answer = request.multipart(&[], &[photo]).send().await;
        assert_eq!(answer.status(), status, "{name}: {}", answer.text());
        let stored = owner.get(&format!("{path}/photo")).await;
        if status == 200 {
            let pixels = image::load_from_memory(stored.bytes()).unwrap().into_rgb8();
            assert_eq!(pixels.dimensions(), (4, 4), "{name}");
            assert_eq!(pixels.get_pixel(0, 0).0, [200, 30, 30], "{name}");
        } else {
            assert_eq!(stored.status(), 404, "{name}");
        }
    }
}

#[actix_web::test]
async fn test_photo_and_stock_adjustment_from_the_same_staff_member_both_commit() {
    use std::time::Duration;

    use crate::support::factories::concurrency::RowLock;

    let app = TestApp::new().await;
    let owner = app.owner().await;
    let path = create_sku(&owner).await;
    let location_id = app.location_id(&owner, "Kramerville").await;
    let mut row = RowLock::hold(
        &app,
        "SELECT id FROM skus WHERE id = $1::uuid",
        sku_id(&path),
    );
    let url = format!("{path}/photo");
    let image = jpeg(20, 20, GREY);
    let send_photo = owner
        .request(Method::POST, &url)
        .multipart(&[], &[("photo", "photo.jpg", "image/jpeg", &image)])
        .send();
    let send_adjustment = async {
        tokio::time::timeout(Duration::from_secs(10), row.wait_for_waiting(1))
            .await
            .expect("photo write should wait for the SKU");
        let adjust = owner.post(
            "/api/v1/adjustments",
            json!({"location_id": location_id, "reason": "opening"}),
        );
        let release = async {
            let waited =
                tokio::time::timeout(Duration::from_secs(10), row.wait_for_waiting(2)).await;
            row.release();
            waited.expect("adjustment should wait behind the photo write");
        };
        let (adjustment, ()) = futures_util::future::join(adjust, release).await;
        adjustment
    };
    let (photo, adjustment) = futures_util::future::join(send_photo, send_adjustment).await;
    assert_eq!(
        (photo.status(), adjustment.status()),
        (200, 201),
        "photo: {}; adjustment: {}",
        photo.text(),
        adjustment.text()
    );
}

#[actix_web::test]
async fn test_photo_writes_recheck_authority_after_the_team_lock() {
    use std::time::Duration;

    use crate::support::factories::{concurrency::RowLock, roles::create_role};

    // What a colleague can lose while their photo is being decoded.
    const DISABLE: &str = "UPDATE memberships SET is_disabled = true WHERE team_id = $1::uuid
         AND user_id = (SELECT id FROM users WHERE email = 'photographer@example.com')";
    // A membership from before organisations takes its role from the person.
    const DEMOTE: &str = "UPDATE users SET role = 'till'
         WHERE email = 'photographer@example.com' AND team_id = $1::uuid";
    let other_tab = "UPDATE users SET staff_tab_session_id = 'other', staff_tab_digest = 'other'
                     WHERE email = 'photographer@example.com' AND $1::uuid IS NOT NULL";
    const REVOKE: &str = "DELETE FROM role_permissions WHERE key = '{key}'
         AND role_id = (SELECT id FROM roles WHERE slug = 'photographer' AND team_id = $1::uuid)";
    let image = jpeg(20, 20, GREY);
    for logo in [false, true] {
        let key = if logo {
            "settings.mutate"
        } else {
            "catalogue.mutate"
        };
        let revoke = REVOKE.replace("{key}", key);
        for (change, status) in [
            (DISABLE, 401),
            (DEMOTE, 403),
            (&revoke, 403),
            (other_tab, 428),
        ] {
            let app = TestApp::new().await;
            let owner = app.owner().await;
            let sku = create_sku(&owner).await;
            let (url, field) = if logo {
                ("/api/v1/settings/logo".to_owned(), "logo")
            } else {
                (format!("{sku}/photo"), "photo")
            };
            let send = async |client: &Client| {
                let request = client.request(Method::POST, &url);
                let file = (field, "new.jpg", "image/jpeg", &image[..]);
                request.multipart(&[], &[file]).send().await
            };
            // Not an owner: they hold every permission whatever the role's grants say.
            let keys = ["catalogue.mutate", "settings.mutate"];
            create_role(&owner, "Photographer", &keys).await;
            let photographer = app.staff("photographer@example.com", "photographer").await;
            let bucket = Bucket::new(&app);
            let before = if logo {
                send(&owner).await.expect(200);
                {
                    let stored = owner.get(&url).await;
                    assert_eq!(stored.status(), 200);
                    stored.bytes().to_vec()
                }
            } else {
                Vec::new()
            };
            bucket.taken();
            let team_id = app.team_id().to_string();
            let team = "SELECT id FROM teams WHERE id = $1::uuid";
            let mut team = RowLock::hold(&app, team, &team_id);
            let lose = async {
                let wait = tokio::time::timeout(Duration::from_secs(3), team.wait_for_waiting(1));
                let waited = wait.await.is_ok();
                team.change(change, &team_id);
                team.release();
                waited
            };
            let (response, waited) = futures_util::future::join(send(&photographer), lose).await;
            assert_eq!(
                response.status(),
                status,
                "{url} {change}: {}",
                response.text()
            );
            assert!(waited, "write never waited for the team lock at {url}");
            assert_eq!(bucket.taken(), (0, 0), "{url} {change}");
            let after = owner.get(&url).await;
            if logo {
                assert_eq!(after.status(), 200);
                assert_eq!(after.bytes(), before);
            } else {
                assert_eq!(after.status(), 404);
            }
        }
    }
}

#[actix_web::test]
async fn refused_upload_does_not_reduce_the_cold_thumbnail_budget() {
    use std::{
        sync::{Arc, Mutex, mpsc},
        time::Duration,
    };

    use actix_web::test::TestRequest;
    use firstout_backend::{
        app::InProcess,
        application::ports::{ImageJob, ImageProcessor},
        infrastructure::images::JpegImageProcessor,
        state::AppState,
    };
    use tokio::sync::oneshot;

    struct AdmissionGate {
        entered: oneshot::Sender<()>,
        release: mpsc::Receiver<()>,
    }

    type ColdGate = (oneshot::Sender<()>, oneshot::Receiver<()>);

    struct GatedProcessor {
        real: JpegImageProcessor,
        cold: Mutex<Option<ColdGate>>,
        upload: Mutex<Option<AdmissionGate>>,
    }

    impl ImageProcessor for GatedProcessor {
        fn try_start(&self) -> Option<Box<dyn ImageJob>> {
            let decoder = self.real.try_start();
            let gate = self.upload.lock().unwrap().take().unwrap();
            gate.entered.send(()).unwrap();
            gate.release.recv_timeout(Duration::from_secs(8)).unwrap();
            decoder
        }

        fn start(&self) -> futures_util::future::BoxFuture<'_, Option<Box<dyn ImageJob>>> {
            Box::pin(async {
                let decoder = self.real.start().await?;
                let (entered, release) = self.cold.lock().unwrap().take().unwrap();
                entered.send(()).unwrap();
                release.await.unwrap();
                Some(decoder)
            })
        }
    }

    let app = TestApp::new().await;
    let owner = app.owner().await;
    let path = create_sku(&owner).await;
    let original = Bucket::new(&app).put("cold-admission-legacy.jpg", LEGACY_24MP);
    set_key(&app, &owner, &path, "photo_storage_key", &original).await;
    let (cold_entered, cold_observed) = oneshot::channel();
    let (release_cold, cold_release) = oneshot::channel();
    let (upload_entered, upload_observed) = oneshot::channel();
    let (release_upload, upload_release) = mpsc::channel();
    let base = app.state();
    let mut ports = base.ports().clone();
    ports.images = Arc::new(GatedProcessor {
        real: JpegImageProcessor::default(),
        cold: Mutex::new(Some((cold_entered, cold_release))),
        upload: Mutex::new(Some(AdmissionGate {
            entered: upload_entered,
            release: upload_release,
        })),
    });
    let state = AppState::new(base.config().clone(), ports, base.db().clone());
    let token = app.token_for("owner@example.com").sign();
    let client = Client::new(InProcess::new(state.clone()).await).with_bearer(&token);
    let photo = format!("{path}/photo");
    let thumb = format!("{photo}?size=thumb");
    let read = client.get(&thumb);
    let contend = async {
        tokio::time::timeout(Duration::from_secs(3), cold_observed)
            .await
            .unwrap()
            .unwrap();
        let (completed, outcome) = oneshot::channel();
        let upload = std::thread::spawn(move || {
            let result = actix_web::rt::System::new().block_on(async {
                let server = InProcess::new(state).await;
                let raw: actix_http::BoxedPayloadStream =
                    Box::pin(futures_util::stream::poll_fn(|_| {
                        panic!("the competing upload body was read");
                    }));
                let (request, _) = TestRequest::post()
                    .uri(&photo)
                    .insert_header(("host", "test"))
                    .insert_header(("authorization", format!("Bearer {token}")))
                    .insert_header(("content-type", "multipart/form-data; boundary=photo-form"))
                    .to_request()
                    .replace_payload(raw.into());
                let answer = server.call(request).await.unwrap();
                (
                    answer.status().as_u16(),
                    answer
                        .headers()
                        .get("cache-control")
                        .unwrap()
                        .to_str()
                        .unwrap()
                        .to_owned(),
                )
            });
            completed.send(result).unwrap();
        });
        tokio::time::timeout(Duration::from_secs(3), upload_observed)
            .await
            .unwrap()
            .unwrap();
        // The outer join lets the cold response finish while upload admission is parked.
        release_cold.send(()).unwrap();
        let result = outcome.await.unwrap();
        upload.join().unwrap();
        result
    };
    let (cold, upload) = futures_util::future::join(
        async {
            let answer = read.await;
            release_upload.send(()).unwrap();
            answer
        },
        contend,
    )
    .await;
    assert_eq!(upload, (503, "no-store".to_owned()));
    assert_eq!(cold.status(), 200, "{}", cold.text());
    assert_eq!(dimensions(cold.bytes()), (160, 107));
}

#[actix_web::test]
async fn test_slow_photo_body_leaves_the_only_database_connection_free() {
    use std::time::Duration;

    use actix_web::{test::TestRequest, web::Bytes};
    use firstout_backend::app::InProcess;
    use futures_util::stream;
    use tokio::sync::oneshot;

    let app = TestApp::new().await;
    let state = app.state_with_pool(1);
    let server = InProcess::new(state.clone()).await;
    let token = app.token_for("owner@example.com").sign();
    let client = Client::new(server.clone()).with_bearer(&token);
    let url = format!("{}/photo", create_sku(&client).await);
    let other_sku = sku_path(&sku("PH-SLOW").create(&client).await);
    let original = Bucket::new(&app).put("during-upload.jpg", &jpeg(320, 160, GREY));
    set_key(&app, &client, &other_sku, "photo_storage_key", &original).await;
    let legacy_sku = sku_path(&sku("PH-LEGACY").create(&client).await);
    let legacy = Bucket::new(&app).put("legacy-during-upload.jpg", LEGACY_24MP);
    set_key(&app, &client, &legacy_sku, "photo_storage_key", &legacy).await;
    let legacy_thumb = format!("{legacy_sku}/photo?size=thumb");
    let request = || {
        TestRequest::post()
            .uri(&url)
            .insert_header(("host", "test"))
            .insert_header(("content-type", "multipart/form-data; boundary=b"))
    };

    let denied_body: actix_http::BoxedPayloadStream = Box::pin(stream::poll_fn(|_| {
        panic!("the anonymous request's body was polled")
    }));
    let (denied, _) = request().to_request().replace_payload(denied_body.into());
    assert_eq!(server.call(denied).await.unwrap().status(), 401);

    let (entered, observed) = oneshot::channel();
    let (release, resume) = oneshot::channel();
    let slow_body: actix_http::BoxedPayloadStream = Box::pin(stream::once(async move {
        entered.send(()).unwrap();
        resume.await.unwrap();
        Ok(Bytes::from_static(b"--b--\r\n"))
    }));
    let (pending, _) = request()
        .insert_header(("authorization", format!("Bearer {token}")))
        .to_request()
        .replace_payload(slow_body.into());
    let other_request = async {
        tokio::time::timeout(Duration::from_secs(3), observed)
            .await
            .unwrap()
            .unwrap();
        let cold = tokio::time::timeout(
            Duration::from_secs(2),
            client.get(&format!("{other_sku}/photo?size=thumb")),
        )
        .await;
        let overlap = client.get(&legacy_thumb).await;
        let image = jpeg(20, 20, GREY);
        let second = client
            .request(Method::POST, &format!("{other_sku}/photo"))
            .multipart(&[], &[("photo", "other.jpg", "image/jpeg", &image)])
            .send()
            .await;
        let ordinary =
            tokio::time::timeout(Duration::from_secs(2), client.get("/api/v1/auth/me")).await;
        release.send(()).unwrap();
        let cold = cold.expect("cold thumbnail must finish before the body is released");
        assert_eq!(cold.status(), 200, "{}", cold.text());
        assert_eq!(dimensions(cold.bytes()), (160, 80));
        assert_eq!(overlap.status(), 503, "{}", overlap.text());
        assert_eq!(overlap.header("cache-control"), Some("no-store"));
        assert_eq!(overlap.header("retry-after"), Some("1"));
        assert_eq!(second.status(), 503, "{}", second.text());
        assert_eq!(second.header("cache-control"), Some("no-store"));
        ordinary
    };
    let (uploaded, ordinary) =
        futures_util::future::join(server.call(pending), other_request).await;
    assert_eq!(ordinary.unwrap().status(), 200);
    assert_eq!(uploaded.unwrap().status(), 422);
    assert!(state.ports().images.try_start().is_some());
    let legacy = client.get(&legacy_thumb).await;
    assert_eq!(legacy.status(), 200, "{}", legacy.text());
    assert_eq!(dimensions(legacy.bytes()), (160, 107));
    upload(&client, url.trim_end_matches("/photo"), &jpeg(20, 20, GREY)).await;
}
