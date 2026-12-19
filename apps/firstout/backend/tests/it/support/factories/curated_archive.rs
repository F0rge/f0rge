//! The reviewed ZIP an owner uploads to `POST /skus/curated-catalogue`.

use actix_web::http::Method;
use serde_json::{Value, json};

use super::photos::sha256;
use crate::support::{Client, Response};

/// A ZIP without compression.
pub fn zip(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    let (mut file, mut directory) = (Vec::new(), Vec::new());
    for (name, data) in entries {
        let offset = file.len() as u32;
        let size = data.len() as u32;
        let mut common = Vec::new();
        // Version, flags, method, time and date (1 January 1980).
        for field in [20_u16, 0, 0, 0, 0x21] {
            common.extend(field.to_le_bytes());
        }
        for field in [crc32(data), size, size] {
            common.extend(field.to_le_bytes());
        }
        common.extend((name.len() as u16).to_le_bytes());
        common.extend([0, 0]);

        file.extend(b"PK\x03\x04");
        file.extend(&common);
        file.extend(name.as_bytes());
        file.extend(data);

        directory.extend(b"PK\x01\x02\x14\x00");
        directory.extend(&common);
        directory.extend([0; 10]);
        directory.extend(offset.to_le_bytes());
        directory.extend(name.as_bytes());
    }
    let count = (entries.len() as u16).to_le_bytes();
    let start = (file.len() as u32).to_le_bytes();
    let size = (directory.len() as u32).to_le_bytes();
    let end = [
        &b"PK\x05\x06\0\0\0\0"[..],
        &count,
        &count,
        &size,
        &start,
        &[0, 0],
    ]
    .concat();
    [file, directory, end].concat()
}

fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0, |crc, byte| {
        (0..8).fold(crc ^ u32::from(*byte), |crc, _| {
            (crc >> 1) ^ (0xEDB8_8320 * (crc & 1))
        })
    })
}

/// Python's `_bundle`: SKUs with three studio photos each, and one product group when there
/// are several.
pub struct Catalogue<'a> {
    edited: Vec<(&'a str, &'a str, [Vec<u8>; 3])>,
    retained: Option<(&'a str, &'a str)>,
    colours: Vec<(&'a str, &'a str)>,
    keeps_setting: bool,
}

/// The edited SKUs: ID, code, photos.
pub fn catalogue<'a>(edited: &[(&'a str, &'a str, &[Vec<u8>; 3])]) -> Catalogue<'a> {
    let edited = edited
        .iter()
        .map(|(id, code, photos)| (*id, *code, (*photos).clone()));
    Catalogue {
        edited: edited.collect(),
        retained: None,
        colours: Vec::new(),
        keeps_setting: false,
    }
}

impl<'a> Catalogue<'a> {
    /// A SKU that stays in the catalogue unchanged.
    pub fn retaining(mut self, sku_id: &'a str, our_ref: &'a str) -> Self {
        self.retained = Some((sku_id, our_ref));
        self
    }

    /// The colour option of a SKU; its code otherwise.
    pub fn colour(mut self, our_ref: &'a str, colour: &'a str) -> Self {
        self.colours.push((our_ref, colour));
        self
    }

    /// `retain_current_photo_as_setting` on every edited SKU.
    pub fn keeping_photo_as_setting(mut self) -> Self {
        self.keeps_setting = true;
        self
    }

    pub fn build(self) -> Vec<u8> {
        let (mut files, mut skus, mut variants) = (Vec::new(), Vec::new(), Vec::new());
        for (sku_id, code, photos) in self.edited {
            let mut gallery = Vec::new();
            for (slot, photo) in (1..).zip(photos) {
                let filename = format!("{code}-{slot}.jpg");
                gallery.push(json!({"filename": filename, "sha256": sha256(&photo)}));
                files.push((filename, photo));
            }
            let mut row = json!({
                "sku_id": sku_id,
                "our_ref": code,
                "name": "Arched Chair",
                "fabric": format!("Upholstery {code}"),
                "width_cm": 74.5,
                "depth_cm": 85,
                "notes": "Internal swatch reference",
                "piece_count": 2,
                "gallery": gallery,
            });
            if self.keeps_setting {
                row["retain_current_photo_as_setting"] = json!(true);
            }
            skus.push(row);
            let colour = self.colours.iter().find(|(known, _)| *known == code);
            let colour = colour.map_or(code, |(_, colour)| colour);
            variants.push(json!({"sku_id": sku_id, "options": {"Colour": colour}}));
        }
        if let Some((sku_id, our_ref)) = self.retained {
            skus.push(json!({"sku_id": sku_id, "our_ref": our_ref}));
        }
        let groups = match variants.len() {
            0 | 1 => json!([]),
            _ => json!([{"title": "Arched Chair", "variants": variants}]),
        };
        with_manifest(files, &skus, &groups)
    }
}

/// A SKU's ID, its code, and its photos by role: `setting`, `detail` or `second_detail`.
pub type ExtraPhotos<'a> = (&'a str, &'a str, &'a [(&'a str, &'a [u8])]);

/// Python's `_photo_bundle`.
pub fn extra_photos(items: &[ExtraPhotos<'_>]) -> Vec<u8> {
    let (mut files, mut skus) = (Vec::new(), Vec::new());
    for (sku_id, code, photos) in items {
        let mut row = json!({"sku_id": sku_id, "our_ref": code});
        for (role, photo) in *photos {
            let filename = format!("{code}-{role}.jpg");
            row[format!("{role}_photo")] = json!({"filename": filename, "sha256": sha256(photo)});
            files.push((filename, photo.to_vec()));
        }
        skus.push(row);
    }
    with_manifest(files, &skus, &json!([]))
}

fn with_manifest(mut files: Vec<(String, Vec<u8>)>, skus: &[Value], groups: &Value) -> Vec<u8> {
    let manifest = json!({"schema_version": 1, "skus": skus, "groups": groups});
    files.push(("manifest.json".into(), manifest.to_string().into_bytes()));
    zip(&files)
}

/// Uploads an archive. `scope` is `catalogue` when absent.
pub async fn upload_archive(
    client: &Client,
    archive: &[u8],
    apply: bool,
    scope: Option<&str>,
) -> Response {
    let dry_run = if apply { "false" } else { "true" };
    let mut fields = vec![("dry_run", dry_run)];
    fields.extend(scope.map(|scope| ("scope", scope)));
    let files = [("archive", "review.zip", "application/zip", archive)];
    client
        .request(Method::POST, "/api/v1/skus/curated-catalogue")
        .multipart(&fields, &files)
        .send()
        .await
}
