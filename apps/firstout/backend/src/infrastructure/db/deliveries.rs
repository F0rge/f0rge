use crate::domain::text_enum::TextEnum;
use std::collections::HashMap;

use chrono::NaiveDate;
use diesel::{PgConnection, prelude::*, sql_types};
use uuid::Uuid;

use crate::domain::{
    deliveries::{
        DeliveryDraft, DeliveryFilter, DeliveryLineResponse, DeliveryListItem, DeliveryResponse,
        DeliverySource, DeliverySourceType, DeliveryStatus, NewDeliveryLine,
    },
    page::{Page, PageParams},
    time::Timestamp,
};

use super::schema::{
    deliveries, delivery_lines, laybys, sales_orders, stock_return_lines, stock_returns,
};

#[derive(QueryableByName)]
#[diesel(table_name = deliveries)]
struct Header {
    id: Uuid,
    delivery_number: String,
    source_type: DeliverySourceType,
    invoice_id: Option<Uuid>,
    #[diesel(sql_type = sql_types::Nullable<sql_types::Text>)]
    invoice_number: Option<String>,
    layby_id: Option<Uuid>,
    #[diesel(sql_type = sql_types::Nullable<sql_types::Text>)]
    layby_number: Option<String>,
    sales_order_id: Option<Uuid>,
    #[diesel(sql_type = sql_types::Nullable<sql_types::Text>)]
    so_number: Option<String>,
    #[diesel(sql_type = sql_types::Text)]
    customer_name: String,
    location_id: Uuid,
    #[diesel(sql_type = sql_types::Text)]
    location_name: String,
    status: DeliveryStatus,
    delivery_date: Option<NaiveDate>,
    carton_count: Option<i32>,
    loaded_at: Option<Timestamp>,
    tracking_number: Option<String>,
    carrier: Option<String>,
    notes: Option<String>,
    created_at: Timestamp,
    updated_at: Timestamp,
}

macro_rules! project {
    ($header:ident, $target:ident, $field:ident: $value:expr) => {
        $target {
            id: $header.id,
            delivery_number: $header.delivery_number,
            source_type: $header.source_type,
            invoice_id: $header.invoice_id,
            invoice_number: $header.invoice_number,
            layby_id: $header.layby_id,
            layby_number: $header.layby_number,
            sales_order_id: $header.sales_order_id,
            so_number: $header.so_number,
            customer_name: $header.customer_name,
            location_id: $header.location_id,
            location_name: $header.location_name,
            status: $header.status,
            delivery_date: $header.delivery_date,
            carton_count: $header.carton_count,
            loaded_at: $header.loaded_at,
            tracking_number: $header.tracking_number,
            carrier: $header.carrier,
            notes: $header.notes,
            created_at: $header.created_at,
            updated_at: $header.updated_at,
            $field: $value,
        }
    };
}

fn headers(conn: &mut PgConnection, ids: &[Uuid]) -> QueryResult<Vec<Header>> {
    diesel::sql_query(
        "SELECT d.*, l.name AS location_name,
                CASE WHEN d.source_type = 'invoice' THEN i.invoice_number END AS invoice_number,
                CASE WHEN d.source_type = 'layby' THEN y.layby_number END AS layby_number,
                CASE WHEN d.source_type = 'sales_order' THEN s.so_number END AS so_number,
                COALESCE(c.name, '') AS customer_name
         FROM deliveries d JOIN locations l ON l.id = d.location_id
         LEFT JOIN tax_invoices i ON i.id = d.invoice_id
         LEFT JOIN laybys y ON y.id = d.layby_id
         LEFT JOIN sales_orders s ON s.id = d.sales_order_id
         LEFT JOIN customers c ON c.id = CASE d.source_type
           WHEN 'invoice' THEN i.customer_id WHEN 'layby' THEN y.customer_id
           WHEN 'sales_order' THEN s.customer_id END
         WHERE d.id = ANY($1)",
    )
    .bind::<sql_types::Array<sql_types::Uuid>, _>(ids)
    .load(conn)
}

pub fn by_id(
    conn: &mut PgConnection,
    id: Uuid,
    lock: bool,
) -> QueryResult<Option<DeliveryResponse>> {
    if lock
        && deliveries::table
            .find(id)
            .select(deliveries::id)
            .for_update()
            .first::<Uuid>(conn)
            .optional()?
            .is_none()
    {
        return Ok(None);
    }
    let Some(header) = headers(conn, &[id])?.pop() else {
        return Ok(None);
    };
    let lines = delivery_lines::table
        .filter(delivery_lines::delivery_id.eq(id))
        .order(delivery_lines::sort_order)
        .select((
            delivery_lines::id,
            delivery_lines::sku_id,
            delivery_lines::description,
            delivery_lines::qty,
        ))
        .load::<(Uuid, Option<Uuid>, String, i32)>(conn)?
        .into_iter()
        .map(|(id, sku_id, description, qty)| DeliveryLineResponse {
            id,
            sku_id,
            description,
            qty,
        })
        .collect();
    Ok(Some(project!(header, DeliveryResponse, lines: lines)))
}

fn list_items(
    conn: &mut PgConnection,
    ids: &[Uuid],
) -> QueryResult<HashMap<Uuid, DeliveryListItem>> {
    let rows = headers(conn, ids)?;
    let counts = delivery_lines::table
        .filter(delivery_lines::delivery_id.eq_any(ids))
        .group_by(delivery_lines::delivery_id)
        .select((delivery_lines::delivery_id, diesel::dsl::count_star()))
        .load::<(Uuid, i64)>(conn)?
        .into_iter()
        .collect::<HashMap<_, _>>();
    Ok(rows.into_iter().map(|header| (header.id, project!(header, DeliveryListItem, line_count: counts.get(&header.id).copied().unwrap_or_default()))).collect())
}

pub fn by_ids(conn: &mut PgConnection, ids: &[Uuid]) -> QueryResult<Vec<DeliveryListItem>> {
    let mut rows = list_items(conn, ids)?;
    Ok(ids.iter().filter_map(|id| rows.remove(id)).collect())
}

pub fn list(
    conn: &mut PgConnection,
    params: &PageParams,
    filters: &DeliveryFilter,
) -> QueryResult<Page<DeliveryListItem>> {
    #[derive(QueryableByName)]
    struct Selection {
        #[diesel(sql_type = sql_types::BigInt)]
        total: i64,
        #[diesel(sql_type = sql_types::Array<sql_types::Uuid>)]
        ids: Vec<Uuid>,
    }
    let pattern = params.q.as_ref().map(|q| format!("%{q}%"));
    let description = filters.line_description.as_ref().map(|text| {
        let escaped = text
            .replace('/', "//")
            .replace('%', "/%")
            .replace('_', "/_");
        format!("%{escaped}%")
    });
    let row = diesel::sql_query(
        "WITH matches AS (
            SELECT d.id, d.created_at, d.delivery_number
            FROM deliveries d
            LEFT JOIN tax_invoices i ON i.id = d.invoice_id
            LEFT JOIN customers ci ON ci.id = i.customer_id
            LEFT JOIN laybys y ON y.id = d.layby_id
            LEFT JOIN customers cy ON cy.id = y.customer_id
            LEFT JOIN sales_orders s ON s.id = d.sales_order_id
            LEFT JOIN customers cs ON cs.id = s.customer_id
            WHERE ($1 IS NULL OR d.delivery_number ILIKE $1 OR ci.name ILIKE $1 OR cy.name ILIKE $1 OR cs.name ILIKE $1)
              AND ($2 IS NULL OR d.status = $2)
              AND (($3 IS NULL AND $4 IS NULL) OR EXISTS (
                SELECT 1 FROM delivery_lines x WHERE x.delivery_id = d.id
                  AND ($3 IS NULL OR x.sku_id = $3)
                  AND ($4 IS NULL OR x.description ILIKE $4 ESCAPE '/')
              ))
         )
         SELECT (SELECT count(*) FROM matches) AS total, ARRAY(
            SELECT id FROM matches ORDER BY created_at DESC, delivery_number DESC LIMIT $5 OFFSET $6
         ) AS ids"
    ).bind::<sql_types::Nullable<sql_types::Text>, _>(pattern)
        .bind::<sql_types::Nullable<sql_types::Text>, _>(filters.status.map(DeliveryStatus::as_str))
        .bind::<sql_types::Nullable<sql_types::Uuid>, _>(filters.line_sku_id)
        .bind::<sql_types::Nullable<sql_types::Text>, _>(description)
        .bind::<sql_types::BigInt, _>(params.limit)
        .bind::<sql_types::BigInt, _>(params.offset).get_result::<Selection>(conn)?;
    Ok(Page {
        items: by_ids(conn, &row.ids)?,
        total: row.total,
    })
}

pub fn active(conn: &mut PgConnection, source: DeliverySource) -> QueryResult<bool> {
    let query = deliveries::table.filter(deliveries::status.ne(DeliveryStatus::Cancelled));
    Ok(match source {
        DeliverySource::Invoice(id) => query
            .filter(deliveries::invoice_id.eq(id))
            .select(deliveries::id)
            .first::<Uuid>(conn)
            .optional()?,
        DeliverySource::Layby(id) => query
            .filter(deliveries::layby_id.eq(id))
            .select(deliveries::id)
            .first::<Uuid>(conn)
            .optional()?,
        DeliverySource::SalesOrder(id) => query
            .filter(deliveries::sales_order_id.eq(id))
            .select(deliveries::id)
            .first::<Uuid>(conn)
            .optional()?,
    }
    .is_some())
}

pub fn lock_invoice_origins(conn: &mut PgConnection, invoice: Uuid) -> QueryResult<()> {
    laybys::table
        .filter(laybys::invoice_id.eq(invoice))
        .order(laybys::id)
        .select(laybys::id)
        .for_update()
        .load::<Uuid>(conn)?;
    sales_orders::table
        .filter(sales_orders::invoice_id.eq(invoice))
        .order(sales_orders::id)
        .select(sales_orders::id)
        .for_update()
        .load::<Uuid>(conn)?;
    Ok(())
}

pub fn insert(
    conn: &mut PgConnection,
    team: Uuid,
    user: Uuid,
    number: &str,
    draft: DeliveryDraft,
    lines: Vec<NewDeliveryLine>,
    now: Timestamp,
) -> QueryResult<Uuid> {
    let id = Uuid::new_v4();
    let (source_type, invoice, layby, sales_order) = draft.source.fields();
    diesel::insert_into(deliveries::table)
        .values((
            deliveries::id.eq(id),
            deliveries::team_id.eq(team),
            deliveries::delivery_number.eq(number),
            deliveries::source_type.eq(source_type),
            deliveries::invoice_id.eq(invoice),
            deliveries::layby_id.eq(layby),
            deliveries::sales_order_id.eq(sales_order),
            deliveries::location_id.eq(draft.location_id),
            deliveries::status.eq(DeliveryStatus::Draft),
            deliveries::created_by_user_id.eq(user),
            deliveries::notes.eq(draft.notes),
            deliveries::created_at.eq(now),
            deliveries::updated_at.eq(now),
        ))
        .execute(conn)?;
    let rows = lines
        .into_iter()
        .zip(0..)
        .map(|(line, index)| {
            (
                delivery_lines::id.eq(Uuid::new_v4()),
                delivery_lines::team_id.eq(team),
                delivery_lines::delivery_id.eq(id),
                delivery_lines::sku_id.eq(line.sku_id),
                delivery_lines::description.eq(line.description),
                delivery_lines::qty.eq(line.qty),
                delivery_lines::sort_order.eq(index),
                delivery_lines::created_at.eq(now),
                delivery_lines::updated_at.eq(now),
            )
        })
        .collect::<Vec<_>>();
    diesel::insert_into(delivery_lines::table)
        .values(rows)
        .execute(conn)?;
    Ok(id)
}

#[derive(Default, AsChangeset)]
#[diesel(table_name = deliveries)]
pub struct Change {
    pub status: Option<DeliveryStatus>,
    pub carton_count: Option<i32>,
    pub loaded_at: Option<Timestamp>,
    pub delivery_date: Option<NaiveDate>,
    pub tracking_number: Option<String>,
    pub carrier: Option<String>,
}

pub fn save(conn: &mut PgConnection, id: Uuid, change: Change, now: Timestamp) -> QueryResult<()> {
    diesel::update(deliveries::table.find(id))
        .set((change, deliveries::updated_at.eq(now)))
        .execute(conn)?;
    Ok(())
}

/// Completed returns are the only lines that reduce an invoice's deliverable quantities.
pub fn returned_qty_by_invoice_line(
    conn: &mut PgConnection,
    invoice: Uuid,
) -> QueryResult<HashMap<Uuid, i64>> {
    stock_return_lines::table
        .inner_join(stock_returns::table.on(stock_returns::id.eq(stock_return_lines::return_id)))
        .filter(stock_returns::invoice_id.eq(invoice))
        .filter(stock_returns::status.eq("completed"))
        .group_by(stock_return_lines::invoice_line_id)
        .select((
            stock_return_lines::invoice_line_id,
            diesel::dsl::sum(stock_return_lines::qty),
        ))
        .load::<(Uuid, Option<i64>)>(conn)
        .map(|rows| {
            rows.into_iter()
                .map(|(id, qty)| (id, qty.unwrap_or_default()))
                .collect()
        })
}
