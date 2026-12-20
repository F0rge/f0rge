use std::{collections::BTreeSet, path::Path};

use chrono::{DateTime, SecondsFormat, Utc};
use rust_decimal::prelude::ToPrimitive;
use serde_json::json;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::{Tx, team_settings};
use crate::{
    config::Config,
    domain::{
        error::{Error, Found, Result},
        identity::{constant_time_eq, hex},
        ops_commerce::{OpsProductResponse, OpsProductsResponse, ProductOptions},
        vat::ex_to_inc,
    },
    infrastructure::db::{directory, ops_commerce as db},
    state::AppState,
};

pub struct MachineRequest {
    pub authorization: Option<String>,
    pub company_header: Option<String>,
    pub host: String,
}

pub fn configured_company(config: &Config) -> Result<Uuid> {
    if config.ops_commerce_token.is_empty()
        || config.ops_commerce_company_id.is_empty()
        || config.ops_commerce_allowed_host.is_empty()
    {
        return Err(Error::unavailable("Ops Commerce is not configured"));
    }
    config
        .ops_commerce_company_id
        .parse()
        .map_err(|_| Error::unavailable("Invalid Ops Commerce configuration"))
}

/// Authorize the raw service credential and the operational host before entering tenant scope.
pub fn machine<T>(
    state: &AppState,
    request: &MachineRequest,
    work: impl FnOnce(&mut Tx<'_>, Uuid) -> Result<T>,
) -> Result<T> {
    let config = state.config();
    let company = configured_company(config)?;
    let expected = format!("Bearer {}", config.ops_commerce_token);
    if !request
        .authorization
        .as_deref()
        .is_some_and(|value| constant_time_eq(value, &expected))
    {
        return Err(Error::unauthorized("Invalid service credential"));
    }
    if request.host != config.ops_commerce_allowed_host {
        return Err(Error::forbidden("Wrong operational host"));
    }
    if request.company_header.as_deref() != Some(company.to_string().as_str()) {
        return Err(Error::forbidden("Wrong operational company"));
    }
    state.tx(Some(company), |tx| {
        if !db::active_company(tx, company)? {
            return Err(Error::unavailable("Operational company is unavailable"));
        }
        work(tx, company)
    })
}

/// Run on a blocking thread. Never hold a connection during the round trip:
/// the receiver calls this same API to read the newest committed products.
pub fn deliver_catalogue_event(
    state: &AppState,
    notify: impl FnOnce(Uuid, Uuid) -> Result<()>,
) -> Result<bool> {
    let company = configured_company(state.config())?;
    let pending = state.tx(Some(company), |tx| {
        let event = db::catalogue_event(tx, company)?;
        if event.is_some() && !db::active_company(tx, company)? {
            return Err(Error::unavailable("Operational company is unavailable"));
        }
        Ok(event)
    })?;
    let Some(event) = pending else {
        return Ok(false);
    };
    notify(company, event)?;
    state.tx(Some(company), |tx| {
        db::acknowledge_catalogue_event(tx, company, event)?;
        Ok(())
    })?;
    Ok(true)
}

pub fn require_company_staff(tx: &mut Tx<'_>) -> Result<Uuid> {
    let company = configured_company(tx.config())?;
    company_staff_id(tx, company)?
        .ok_or_else(|| Error::forbidden("Storefront orders are not available to this user"))?;
    Ok(company)
}

/// Storefront staff operations require the person's home record in the operational company.
pub fn company_staff_id(tx: &mut Tx<'_>, company: Uuid) -> Result<Option<Uuid>> {
    let staff = tx.staff()?;
    if staff.team_id != company {
        return Ok(None);
    }
    let id = staff.user_id;
    Ok(directory::user_by_id(tx, id)?
        .filter(|user| user.team_id == company && !user.is_disabled && !user.is_system())
        .map(|user| user.id))
}

fn stem(key: &str) -> String {
    Path::new(key)
        .file_stem()
        .and_then(|part| part.to_str())
        .unwrap_or(key)
        .to_owned()
}

pub fn products(
    tx: &mut Tx<'_>,
    company: Uuid,
    options: ProductOptions,
) -> Result<OpsProductsResponse> {
    let config = tx.config();
    let auto_publish = config.ops_commerce_auto_publish_enabled;
    let photo_tokens = config.ops_commerce_photo_tokens_enabled;
    let curated = db::curated(tx, company)?;
    let now = tx.now().and_utc();
    let rows = db::published_products(tx, company, auto_publish, curated, None, now)?;
    let rate = team_settings::current_vat_rate(tx)?;
    let v2 = options.catalogue_version == 2;
    let labelled = auto_publish || curated;
    let products = rows
        .into_iter()
        .map(|sku| {
            let price_minor_zar = (ex_to_inc(sku.retail_ex_vat, rate)
                * rust_decimal::Decimal::ONE_HUNDRED)
                .to_i64()
                .ok_or_else(|| Error::internal("Storefront price exceeds supported precision"))?;
            let gallery = !sku.gallery_keys.is_empty();
            let setting = sku.photo(4).map(stem);
            let detail = sku.photo(5).map(stem);
            let second = sku.photo(6).map(stem);
            Ok(OpsProductResponse {
                source_sku_id: sku.id,
                sku: sku.sku,
                name: sku.name,
                price_minor_zar,
                available_quantity: sku.available_quantity,
                revision: sku.revision.0.to_rfc3339_opts(SecondsFormat::Micros, true),
                observed_at: sku.observed_at,
                product_group_id: sku.product_group_id,
                product_title: sku.product_title,
                options: sku.options,
                acknowledged_commitment_ids: sku.acknowledged_commitment_ids,
                made_to_order_offer: sku.made_to_order_offer,
                photo_token: (photo_tokens || labelled).then(|| {
                    sku.photo_key
                        .filter(|key| !key.is_empty())
                        .map(|key| hex(&Sha256::digest(key.as_bytes())))
                }),
                shop_category: labelled.then_some(sku.shop_category),
                shop_subcategory: (labelled && options.include_shop_subcategory)
                    .then_some(sku.shop_subcategory),
                dimensions_cm: v2
                    .then(|| (gallery || !sku.dimensions.is_empty()).then_some(sku.dimensions)),
                piece_count: v2.then_some(sku.piece_count),
                gallery_photo_tokens: (v2 && gallery)
                    .then(|| sku.gallery_keys.iter().map(|key| stem(key)).collect()),
                setting_photo_token: (v2 && options.include_setting_photo).then_some(setting),
                detail_photo_token: (v2
                    && (options.include_detail_photo || options.include_second_detail_photo))
                    .then_some(detail),
                second_detail_photo_token: (v2 && options.include_second_detail_photo)
                    .then_some(second),
                swatch_hex: options.include_swatch.then_some(sku.swatch_hex),
                sell_multiple: options.include_sell_rules.then_some(sku.sell_multiple),
                min_quantity: options.include_sell_rules.then_some(sku.min_sell_qty),
            })
        })
        .collect::<Result<_>>()?;
    Ok(OpsProductsResponse {
        company_id: company,
        products,
        curated_catalogue: v2.then_some(curated),
    })
}

pub fn product_photo(tx: &mut Tx<'_>, company: Uuid, sku: Uuid, slot: i64) -> Result<Vec<u8>> {
    let curated = db::curated(tx, company)?;
    let auto_publish = tx.config().ops_commerce_auto_publish_enabled;
    let now = tx.now().and_utc();
    let rows = db::published_products(tx, company, auto_publish, curated, Some(sku), now)?;
    let key = rows
        .first()
        .and_then(|product| product.photo(slot))
        .found("SKU photo not found")?;
    tx.ports()
        .storage
        .read(company, key)?
        .found("SKU photo not found")
}

pub struct StockRequest {
    pub sku: Uuid,
    pub waiting: i64,
    pub oldest: DateTime<Utc>,
}

pub fn distinct_skus(ids: impl IntoIterator<Item = Uuid>) -> bool {
    let mut seen = BTreeSet::new();
    ids.into_iter().all(|id| seen.insert(id))
}

pub fn replace_stock_requests(
    state: &AppState,
    request: &MachineRequest,
    items: &[StockRequest],
) -> Result<usize> {
    let report: Vec<_> = items
        .iter()
        .map(|item| {
            let seconds = if item.oldest.timestamp_subsec_micros() == 0 {
                SecondsFormat::Secs
            } else {
                SecondsFormat::Micros
            };
            json!({
                "sku_id": item.sku,
                "waiting": item.waiting,
                "oldest_at": item.oldest.to_rfc3339_opts(seconds, false),
            })
        })
        .collect();
    machine(state, request, |tx, company| {
        let now = tx.now().and_utc();
        db::replace_stock_requests(
            tx,
            Uuid::new_v4(),
            company,
            crate::domain::time::UtcTimestamp(now),
            &json!(report),
        )?;
        Ok(items.len())
    })
}
