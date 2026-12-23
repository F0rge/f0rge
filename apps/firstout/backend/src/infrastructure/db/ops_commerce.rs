use chrono::{DateTime, Utc};
use diesel::{PgConnection, prelude::*, sql_query, sql_types::*};
use rust_decimal::Decimal;
use serde_json::Value;
use uuid::Uuid;

use crate::domain::{
    ops_commerce::{OpsCatalogueDimensions, OpsMadeToOrderOfferResponse, PublishedProduct},
    time::UtcTimestamp,
};

use super::schema::{
    storefront_catalogue_events as events, storefront_stock_request_reports as reports, teams,
};

pub fn catalogue_event(conn: &mut PgConnection, company: Uuid) -> QueryResult<Option<Uuid>> {
    events::table
        .find(company)
        .select(events::event_id)
        .first(conn)
        .optional()
}

/// A newer event can commit while the shop reads the feed. Keep it for the next delivery.
pub fn acknowledge_catalogue_event(
    conn: &mut PgConnection,
    company: Uuid,
    event: Uuid,
) -> QueryResult<()> {
    diesel::delete(
        events::table
            .find(company)
            .filter(events::event_id.eq(event)),
    )
    .execute(conn)?;
    Ok(())
}

pub fn active_company(conn: &mut PgConnection, id: Uuid) -> QueryResult<bool> {
    diesel::select(diesel::dsl::exists(
        teams::table
            .filter(teams::id.eq(id))
            .filter(teams::status.eq("active")),
    ))
    .get_result(conn)
}

/// Keep the decision and the selected SKU rows on the same side of an activation.
pub fn curated(conn: &mut PgConnection, id: Uuid) -> QueryResult<bool> {
    teams::table
        .find(id)
        .select(teams::storefront_curated_catalogue)
        .for_share()
        .first(conn)
}

pub fn replace_stock_requests(
    conn: &mut PgConnection,
    id: Uuid,
    team: Uuid,
    received: UtcTimestamp,
    items: &Value,
) -> QueryResult<()> {
    diesel::insert_into(reports::table)
        .values((
            reports::id.eq(id),
            reports::team_id.eq(team),
            reports::received_at.eq(received),
            reports::items.eq(items),
        ))
        .on_conflict(reports::team_id)
        .do_update()
        .set((reports::received_at.eq(received), reports::items.eq(items)))
        .execute(conn)?;
    Ok(())
}

#[derive(QueryableByName)]
struct ProductRow {
    #[diesel(sql_type = diesel::sql_types::Uuid)]
    id: Uuid,
    #[diesel(sql_type = Text)]
    sku: String,
    #[diesel(sql_type = Text)]
    name: String,
    #[diesel(sql_type = Numeric)]
    retail_ex_vat: Decimal,
    #[diesel(sql_type = BigInt)]
    available_quantity: i64,
    #[diesel(sql_type = Timestamptz)]
    revision: DateTime<Utc>,
    #[diesel(sql_type = Timestamptz)]
    observed_at: DateTime<Utc>,
    #[diesel(sql_type = Nullable<diesel::sql_types::Uuid>)]
    product_group_id: Option<Uuid>,
    #[diesel(sql_type = Nullable<Text>)]
    product_title: Option<String>,
    #[diesel(sql_type = Jsonb)]
    options: Value,
    #[diesel(sql_type = Array<Text>)]
    acknowledged_commitment_ids: Vec<String>,
    #[diesel(sql_type = Nullable<diesel::sql_types::Uuid>)]
    made_to_order_offer_id: Option<Uuid>,
    #[diesel(sql_type = Nullable<Integer>)]
    made_to_order_capacity: Option<i32>,
    #[diesel(sql_type = Nullable<Integer>)]
    made_to_order_lead_time_min_days: Option<i32>,
    #[diesel(sql_type = Nullable<Integer>)]
    made_to_order_lead_time_max_days: Option<i32>,
    #[diesel(sql_type = Nullable<Timestamptz>)]
    made_to_order_expires_at: Option<DateTime<Utc>>,
    #[diesel(sql_type = Nullable<Text>)]
    photo_key: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    shop_category: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    shop_subcategory: Option<String>,
    #[diesel(sql_type = Array<Text>)]
    gallery_keys: Vec<String>,
    #[diesel(sql_type = Nullable<Double>)]
    width: Option<f64>,
    #[diesel(sql_type = Nullable<Double>)]
    depth: Option<f64>,
    #[diesel(sql_type = Nullable<Double>)]
    height: Option<f64>,
    #[diesel(sql_type = Nullable<Double>)]
    diameter: Option<f64>,
    #[diesel(sql_type = Nullable<Integer>)]
    piece_count: Option<i32>,
    #[diesel(sql_type = Nullable<Text>)]
    setting_key: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    detail_key: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    second_detail_key: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    swatch_hex: Option<String>,
    #[diesel(sql_type = Integer)]
    sell_multiple: i32,
    #[diesel(sql_type = Integer)]
    min_sell_qty: i32,
}

impl ProductRow {
    fn offer(&self) -> Option<OpsMadeToOrderOfferResponse> {
        Some(OpsMadeToOrderOfferResponse {
            id: self.made_to_order_offer_id?,
            capacity: self.made_to_order_capacity?,
            min_lead_time_days: self.made_to_order_lead_time_min_days?,
            max_lead_time_days: self.made_to_order_lead_time_max_days?,
            expires_at: UtcTimestamp(self.made_to_order_expires_at?),
        })
    }

    fn into_product(self) -> PublishedProduct {
        let made_to_order_offer = self.offer();
        PublishedProduct {
            id: self.id,
            sku: self.sku,
            name: self.name,
            retail_ex_vat: self.retail_ex_vat,
            available_quantity: self.available_quantity,
            revision: UtcTimestamp(self.revision),
            observed_at: UtcTimestamp(self.observed_at),
            product_group_id: self.product_group_id,
            product_title: self.product_title,
            options: serde_json::from_value(self.options).unwrap_or_default(),
            acknowledged_commitment_ids: self.acknowledged_commitment_ids,
            made_to_order_offer,
            photo_key: self.photo_key,
            shop_category: self.shop_category,
            shop_subcategory: self.shop_subcategory,
            gallery_keys: self.gallery_keys,
            dimensions: OpsCatalogueDimensions {
                width: self.width,
                depth: self.depth,
                height: self.height,
                diameter: self.diameter,
            },
            piece_count: self.piece_count,
            setting_key: self.setting_key,
            detail_key: self.detail_key,
            second_detail_key: self.second_detail_key,
            swatch_hex: self.swatch_hex,
            sell_multiple: self.sell_multiple,
            min_sell_qty: self.min_sell_qty,
        }
    }
}

/// Inventory, feed revisions and visibility come from the same statement. Each stock location
/// contributes only whole, nonnegative units. A lazily expired hold still advances the revision.
pub fn published_products(
    conn: &mut PgConnection,
    team: Uuid,
    auto_publish: bool,
    curated: bool,
    source_sku_id: Option<Uuid>,
    now: DateTime<Utc>,
) -> QueryResult<Vec<PublishedProduct>> {
    sql_query(
        "WITH eligible AS (
            SELECT s.*, g.id AS product_group_id, g.title AS product_title,
              g.updated_at AS group_updated_at, v.updated_at AS variant_updated_at,
              coalesce(v.options, '{}'::jsonb) AS options,
              c.shop_category, coalesce(nullif(btrim(sub.name), ''), nullif(btrim(c.name), '')) AS shop_subcategory
            FROM skus s
            LEFT JOIN sku_categories c ON c.id = s.category_id AND c.team_id = s.team_id
            LEFT JOIN sku_categories sub ON sub.id = s.subcategory_id AND sub.team_id = s.team_id
                AND NOT sub.is_archived
            LEFT JOIN product_group_variants v ON v.source_sku_id = s.id
            LEFT JOIN product_groups g ON g.id = v.product_group_id
            WHERE s.team_id = $1 AND NOT s.is_archived AND s.is_sellable AND s.retail_ex_vat > 0
                AND ($4 IS NULL OR s.id = $4)
                AND CASE WHEN $3 THEN s.storefront_catalogue_selected AND NOT s.storefront_hidden
                        AND c.shop_category IS NOT NULL
                    WHEN $2 THEN c.shop_category IS NOT NULL AND s.photo_storage_key IS NOT NULL
                        AND NOT s.storefront_hidden
                    ELSE s.storefront_published END
                AND (v.id IS NULL OR (($2 OR $3 OR g.storefront_published) AND NOT EXISTS (
                    SELECT 1 FROM product_group_variants mv JOIN skus m ON m.id = mv.source_sku_id
                    WHERE mv.product_group_id = g.id AND (NOT $3 OR m.storefront_catalogue_selected)
                        AND (m.is_archived OR NOT m.is_sellable OR m.retail_ex_vat IS NULL
                            OR m.retail_ex_vat <= 0 OR (NOT $2 AND NOT $3 AND NOT m.storefront_published))
                )))
        )
        SELECT e.id, e.our_ref AS sku, e.name, e.retail_ex_vat,
          greatest(0, coalesce(stock.qty, 0) - coalesce(holds.qty, 0))::bigint AS available_quantity,
          greatest(e.updated_at AT TIME ZONE 'UTC', stock.updated_at AT TIME ZONE 'UTC',
            e.group_updated_at AT TIME ZONE 'UTC', e.variant_updated_at AT TIME ZONE 'UTC',
            ack.updated_at AT TIME ZONE 'UTC', change.changed_at, holds.expired_at) AS revision,
          clock_timestamp() AS observed_at, e.product_group_id, e.product_title, e.options,
          coalesce(ack.ids, ARRAY[]::text[]) AS acknowledged_commitment_ids,
          e.made_to_order_offer_id, e.made_to_order_capacity, e.made_to_order_lead_time_min_days,
          e.made_to_order_lead_time_max_days, e.made_to_order_expires_at,
          coalesce(e.gallery_photo_keys[1], e.photo_storage_key) AS photo_key,
          CASE WHEN e.product_group_id IS NULL THEN e.shop_category ELSE first_value(e.shop_category)
            OVER (PARTITION BY e.product_group_id ORDER BY e.our_ref) END AS shop_category,
          CASE WHEN e.product_group_id IS NULL THEN e.shop_subcategory ELSE first_value(e.shop_subcategory)
            OVER (PARTITION BY e.product_group_id ORDER BY e.our_ref) END AS shop_subcategory,
          coalesce(e.gallery_photo_keys, ARRAY[]::text[]) AS gallery_keys,
          e.width_cm::double precision AS width, e.depth_cm::double precision AS depth,
          e.height_cm::double precision AS height, e.diameter_cm::double precision AS diameter,
          e.piece_count, e.setting_photo_storage_key AS setting_key, e.detail_photo_storage_key AS detail_key,
          e.second_detail_photo_storage_key AS second_detail_key, e.swatch_hex, e.sell_multiple, e.min_sell_qty
        FROM eligible e
        LEFT JOIN LATERAL (
          SELECT sum(floor(greatest(on_hand, 0))) AS qty, max(updated_at) AS updated_at
          FROM location_stock WHERE sku_id = e.id AND team_id = $1
        ) stock ON true
        LEFT JOIN LATERAL (
          SELECT array_agg(commitment_id::text ORDER BY commitment_id) AS ids, max(updated_at) AS updated_at
          FROM ops_commerce_acknowledgements WHERE source_sku_id = e.id AND team_id = $1
        ) ack ON true
        LEFT JOIN LATERAL (
          SELECT sum(qty) FILTER (WHERE expires_at IS NULL OR expires_at > $5) AS qty,
            max(expires_at) FILTER (WHERE expires_at <= $5) AS expired_at
          FROM stock_reservations WHERE sku_id = e.id AND team_id = $1
        ) holds ON true
        LEFT JOIN stock_reservation_changes change ON change.sku_id = e.id AND change.team_id = $1
        ORDER BY e.our_ref",
    )
    .bind::<diesel::sql_types::Uuid, _>(team)
    .bind::<Bool, _>(auto_publish)
    .bind::<Bool, _>(curated)
    .bind::<Nullable<diesel::sql_types::Uuid>, _>(source_sku_id)
    .bind::<Timestamptz, _>(now)
    .load::<ProductRow>(conn)
    .map(|rows| rows.into_iter().map(ProductRow::into_product).collect())
}
