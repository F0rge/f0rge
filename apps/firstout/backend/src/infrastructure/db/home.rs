//! Set-oriented Home reads. Tenant-owned rows are also subject to the app role's RLS.

use std::collections::HashMap;

use chrono::{DateTime, NaiveDate, NaiveDateTime, Utc};
use diesel::{
    QueryableByName,
    pg::PgConnection,
    prelude::*,
    sql_query,
    sql_types::{
        BigInt, Bool, Date, Integer, Nullable, Numeric, Text, Timestamp as SqlTimestamp,
        Timestamptz, Uuid as SqlUuid,
    },
};
use rust_decimal::Decimal;
use serde_json::Value;
use uuid::Uuid;

use crate::domain::{
    accounts::CODE_INVENTORY,
    bills::Bill,
    home::{
        ArrivingLine, BillOfMaterials, CategoryAmount, DailySales, HomeBestSeller,
        HomeLowStockItem, HomeLowStockResponse, HomeRecentMovement, InvoiceBalance,
        OpenDocumentLine, OpenSalesOrder, PerformanceWindow, Product, PurchaseValueLine,
        StockAgeRow,
    },
    money::cents,
    quantity::Quantity,
    sku_overview::HeldKind,
    skus::PhotoKeys,
    stock_reservations::SELLABLE_TYPES,
    text_enum::TextEnum,
    time::{Timestamp, UtcTimestamp},
};

use super::{
    bills,
    schema::{bills as bills_table, home_layouts, locations, sku_bom_lines, skus, suppliers},
};

#[derive(QueryableByName)]
pub struct SummaryNumbers {
    #[diesel(sql_type = Numeric)]
    pub on_order_qty: Decimal,
    #[diesel(sql_type = Numeric)]
    pub on_hand_qty: Decimal,
    #[diesel(sql_type = Numeric)]
    pub on_hand_value: Decimal,
    #[diesel(sql_type = Numeric)]
    pub aged_stock_value: Decimal,
    #[diesel(sql_type = BigInt)]
    pub open_laybys_count: i64,
    #[diesel(sql_type = Numeric)]
    pub open_laybys_balance: Decimal,
    #[diesel(sql_type = BigInt)]
    pub overdue_laybys: i64,
    #[diesel(sql_type = BigInt)]
    pub open_returns: i64,
    #[diesel(sql_type = BigInt)]
    pub unmatched_bank_lines: i64,
}

pub fn summary_numbers(
    conn: &mut PgConnection,
    team: Uuid,
    cutoff: Timestamp,
    today: NaiveDate,
) -> QueryResult<SummaryNumbers> {
    sql_query(
        "SELECT
            (SELECT coalesce(sum(on_order), 0) FROM sku_stock WHERE team_id = $1) AS on_order_qty,
            stock.on_hand_qty, stock.on_hand_value, stock.aged_stock_value,
            layby.open_laybys_count, layby.open_laybys_balance, layby.overdue_laybys,
            (SELECT count(*) FROM stock_returns WHERE team_id = $1 AND status = 'draft')
                AS open_returns,
            (SELECT count(*) FROM bank_import_lines
             WHERE team_id = $1 AND matched_payment_id IS NULL AND matched_journal_id IS NULL)
                 AS unmatched_bank_lines
        FROM (
            SELECT coalesce(sum(on_hand), 0) AS on_hand_qty,
                   coalesce(sum(on_hand * unit_cost_zar), 0) AS on_hand_value,
                   coalesce(sum(on_hand * unit_cost_zar) FILTER (WHERE updated_at <= $2), 0) AS aged_stock_value
            FROM location_stock WHERE team_id = $1 AND on_hand > 0
        ) stock CROSS JOIN (
            SELECT count(*) AS open_laybys_count,
                   coalesce(sum(total_inc_vat - amount_paid), 0) AS open_laybys_balance,
                   count(*) FILTER (WHERE status = 'open' AND due_date < $3) AS overdue_laybys
            FROM laybys WHERE team_id = $1 AND status IN ('open', 'ready')
        ) layby",
    )
    .bind::<SqlUuid, _>(team)
    .bind::<SqlTimestamp, _>(*cutoff)
    .bind::<Date, _>(today)
    .get_result(conn)
}

pub fn purchase_values(conn: &mut PgConnection, team: Uuid) -> QueryResult<Vec<PurchaseValueLine>> {
    // All lines, including a free-text line without a SKU.
    #[derive(QueryableByName)]
    struct Row {
        #[diesel(sql_type = Numeric)]
        qty: Decimal,
        #[diesel(sql_type = Nullable<Numeric>)]
        unit_cost_zar: Option<Decimal>,
        #[diesel(sql_type = Nullable<Numeric>)]
        factory_unit_amount: Option<Decimal>,
        #[diesel(sql_type = Nullable<Numeric>)]
        fx_to_zar: Option<Decimal>,
        #[diesel(sql_type = Text)]
        default_currency: String,
    }

    let rows = sql_query(
        "SELECT line.qty, line.unit_cost_zar, line.factory_unit_amount, po.fx_to_zar, s.default_currency
         FROM purchase_orders po
         JOIN po_lines line ON line.team_id = po.team_id AND line.po_id = po.id
         JOIN suppliers s ON s.team_id = po.team_id AND s.id = po.supplier_id
         WHERE po.team_id = $1 AND NOT po.is_archive AND po.status IN ('on_water', 'landed')",
    ).bind::<SqlUuid, _>(team).load::<Row>(conn)?;
    Ok(rows
        .into_iter()
        .map(|row| PurchaseValueLine {
            qty: row.qty,
            landed_unit_cost: row.unit_cost_zar,
            factory_unit_cost: row.factory_unit_amount,
            fx_to_zar: row.fx_to_zar,
            currency: row.default_currency,
        })
        .collect())
}

pub fn active_stocktakes(conn: &mut PgConnection, team: Uuid) -> QueryResult<Vec<String>> {
    use super::schema::stocktakes;
    stocktakes::table
        .inner_join(
            locations::table.on(locations::id
                .eq(stocktakes::location_id)
                .and(locations::team_id.eq(stocktakes::team_id))),
        )
        .filter(stocktakes::team_id.eq(team))
        .filter(stocktakes::status.eq("in_progress"))
        .order(stocktakes::started_at.desc())
        .limit(2)
        .select(locations::name)
        .load(conn)
}

pub fn recent_movements(
    conn: &mut PgConnection,
    team: Uuid,
) -> QueryResult<Vec<HomeRecentMovement>> {
    #[derive(QueryableByName)]
    struct Row {
        #[diesel(sql_type = Text)]
        source: String,
        #[diesel(sql_type = Text)]
        title: String,
        #[diesel(sql_type = Nullable<Text>)]
        location_name: Option<String>,
        #[diesel(sql_type = Timestamptz)]
        created_at: DateTime<Utc>,
    }
    let rows = sql_query(
        "SELECT a.source, coalesce(s.our_ref, a.note, '') AS title, l.name AS location_name, a.created_at
         FROM unit_cost_audit a
         LEFT JOIN skus s ON s.team_id = a.team_id AND s.id = a.sku_id
         LEFT JOIN locations l ON l.team_id = a.team_id AND l.id = a.location_id
         WHERE a.team_id = $1 ORDER BY a.created_at DESC LIMIT 10",
    ).bind::<SqlUuid, _>(team).load::<Row>(conn)?;
    Ok(rows
        .into_iter()
        .map(|row| {
            let detail = match row.location_name.filter(|name| !name.is_empty()) {
                Some(name) => format!("{} — {name}", row.source),
                None => row.source.clone(),
            };
            HomeRecentMovement {
                source: row.source,
                title: row.title,
                detail,
                created_at: UtcTimestamp(row.created_at),
            }
        })
        .collect())
}

pub fn active_locations(conn: &mut PgConnection, team: Uuid) -> QueryResult<Vec<(Uuid, String)>> {
    locations::table
        .filter(locations::team_id.eq(team))
        .filter(locations::is_archived.eq(false))
        .order(locations::name)
        .select((locations::id, locations::name))
        .load(conn)
}

macro_rules! low_stock_cte {
    () => {
        "WITH low AS (
            SELECT stock.sku_id, sum(stock.on_hand) AS qty,
                   CASE WHEN count(*) = 1 THEN min(l.name) END AS location_name
            FROM location_stock stock
            JOIN locations l ON l.team_id = stock.team_id AND l.id = stock.location_id
            WHERE stock.team_id = $1 AND stock.on_hand > 0
              AND ($2 IS NULL OR stock.location_id = $2)
            GROUP BY stock.sku_id HAVING sum(stock.on_hand) BETWEEN $3 AND $4
        ) "
    };
}

#[derive(QueryableByName, Queryable, Selectable)]
#[diesel(table_name = skus)]
struct Photos {
    #[diesel(sql_type = Nullable<Text>)]
    photo_storage_key: Option<String>,
    #[diesel(sql_type = Nullable<diesel::sql_types::Array<Nullable<Text>>>)]
    gallery_photo_keys: Option<Vec<Option<String>>>,
    #[diesel(sql_type = Nullable<Text>)]
    setting_photo_storage_key: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    detail_photo_storage_key: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    second_detail_photo_storage_key: Option<String>,
}

impl Photos {
    fn version(self) -> Option<String> {
        PhotoKeys::from(self).version()
    }
}

impl From<Photos> for PhotoKeys {
    fn from(photos: Photos) -> Self {
        Self {
            photo_storage_key: photos.photo_storage_key,
            // A present legacy gallery supersedes the old single-photo slot even if
            // every entry in the gallery is null. PhotoKeys filters empty slots.
            gallery_photo_keys: photos
                .gallery_photo_keys
                .map(|gallery| gallery.into_iter().map(Option::unwrap_or_default).collect()),
            setting_photo_storage_key: photos.setting_photo_storage_key,
            detail_photo_storage_key: photos.detail_photo_storage_key,
            second_detail_photo_storage_key: photos.second_detail_photo_storage_key,
        }
    }
}

macro_rules! photo_columns {
    () => {
        "s.photo_storage_key, s.gallery_photo_keys, s.setting_photo_storage_key,
         s.detail_photo_storage_key, s.second_detail_photo_storage_key"
    };
}

pub fn low_stock(
    conn: &mut PgConnection,
    team: Uuid,
    location: Option<Uuid>,
    limit: i64,
    offset: i64,
) -> QueryResult<HomeLowStockResponse> {
    use crate::domain::home::{LOW_STOCK_MAX, LOW_STOCK_MIN};
    #[derive(QueryableByName)]
    struct Row {
        #[diesel(sql_type = SqlUuid)]
        sku_id: Uuid,
        #[diesel(sql_type = Text)]
        our_ref: String,
        #[diesel(sql_type = Text)]
        name: String,
        #[diesel(sql_type = Numeric)]
        qty: Decimal,
        #[diesel(sql_type = Nullable<Text>)]
        location_name: Option<String>,
        #[diesel(sql_type = BigInt)]
        total: i64,
        #[diesel(embed)]
        photos: Photos,
    }
    let page = sql_query(concat!(
        low_stock_cte!(),
        "SELECT s.id AS sku_id, s.our_ref, s.name, low.qty, low.location_name, count(*) OVER () AS total, ",
        photo_columns!(),
        " FROM low JOIN skus s ON s.team_id = $1 AND s.id = low.sku_id
          ORDER BY low.qty, s.our_ref, s.id LIMIT $5 OFFSET $6",
    ))
    .bind::<SqlUuid, _>(team)
    .bind::<Nullable<SqlUuid>, _>(location)
    .bind::<Integer, _>(LOW_STOCK_MIN)
    .bind::<Integer, _>(LOW_STOCK_MAX)
    .bind::<BigInt, _>(limit)
    .bind::<BigInt, _>(offset)
    .load::<Row>(conn)?;

    let low_stock_count = match page.first() {
        Some(row) => row.total,
        None if offset == 0 => 0,
        None => {
            #[derive(QueryableByName)]
            struct Count {
                #[diesel(sql_type = BigInt)]
                total: i64,
            }
            sql_query(concat!(
                low_stock_cte!(),
                "SELECT count(*) AS total FROM low"
            ))
            .bind::<SqlUuid, _>(team)
            .bind::<Nullable<SqlUuid>, _>(location)
            .bind::<Integer, _>(LOW_STOCK_MIN)
            .bind::<Integer, _>(LOW_STOCK_MAX)
            .get_result::<Count>(conn)?
            .total
        }
    };
    Ok(HomeLowStockResponse {
        low_stock_count,
        low_stock: page
            .into_iter()
            .map(|row| HomeLowStockItem {
                sku_id: row.sku_id,
                our_ref: row.our_ref,
                name: row.name,
                on_hand: Quantity(row.qty),
                location_name: row.location_name,
                photo_version: row.photos.version(),
            })
            .collect(),
    })
}

// Exclude imports and use the credit's own date. Only orders and laybys supply a branch;
// equal origins collapse and conflicting origins leave the sale unassigned.
macro_rules! sales_documents {
    () => {
        "WITH events AS (
            SELECT i.id, i.id AS invoice_id, i.issue_date AS day, i.subtotal_ex_vat AS net, true AS is_invoice
            FROM tax_invoices i WHERE i.team_id = $1 AND NOT i.is_archive AND i.issue_date >= $2 AND i.issue_date < $3
            UNION ALL
            SELECT c.id, c.invoice_id, c.issue_date, -c.subtotal_ex_vat, false
            FROM credit_notes c
            JOIN tax_invoices i ON i.team_id = c.team_id AND i.id = c.invoice_id
            WHERE c.team_id = $1 AND NOT i.is_archive AND c.issue_date >= $2 AND c.issue_date < $3
        ), origins AS (
            SELECT invoice_id, location_id FROM sales_orders
            WHERE team_id = $1 AND invoice_id IN (SELECT invoice_id FROM events)
            UNION ALL
            SELECT invoice_id, location_id FROM laybys
            WHERE team_id = $1 AND invoice_id IN (SELECT invoice_id FROM events)
        ), unique_origins AS (
            SELECT invoice_id, (array_agg(location_id))[1] AS location_id
            FROM origins WHERE location_id IS NOT NULL GROUP BY invoice_id
            HAVING count(DISTINCT location_id) = 1
        ), documents AS (
            SELECT e.*, l.id AS location_id
            FROM events e LEFT JOIN unique_origins o ON o.invoice_id = e.invoice_id
            LEFT JOIN locations l ON l.team_id = $1 AND l.id = o.location_id AND NOT l.is_archived
        ) "
    };
}

pub fn daily_sales(
    conn: &mut PgConnection,
    team: Uuid,
    window: PerformanceWindow,
    can_view_margin: bool,
) -> QueryResult<Vec<DailySales>> {
    #[derive(QueryableByName)]
    struct Row {
        #[diesel(sql_type = Date)]
        day: NaiveDate,
        #[diesel(sql_type = Nullable<SqlUuid>)]
        location_id: Option<Uuid>,
        #[diesel(sql_type = Numeric)]
        net: Decimal,
        #[diesel(sql_type = BigInt)]
        orders: i64,
        #[diesel(sql_type = Nullable<Numeric>)]
        cost: Option<Decimal>,
    }
    let rows = if can_view_margin {
        sql_query(concat!(sales_documents!(),
            ", costs AS (
                SELECT d.id, d.is_invoice, sum(jl.credit_zar - jl.debit_zar) AS amount
                FROM documents d JOIN journal_entries j ON j.team_id = $1 AND j.document_id = d.id
                  AND j.document_type = CASE WHEN d.is_invoice THEN 'invoice' ELSE 'credit_note' END
                JOIN journal_lines jl ON jl.team_id = j.team_id AND jl.entry_id = j.id
                JOIN accounts a ON a.team_id = j.team_id AND a.id = jl.account_id
                WHERE j.status = 'posted' AND a.code = $4
                GROUP BY d.id, d.is_invoice
            )
            SELECT d.day, d.location_id, sum(d.net) AS net, count(*) FILTER (WHERE d.is_invoice) AS orders,
                CASE WHEN count(*) FILTER (WHERE d.is_invoice AND (c.amount IS NULL OR EXISTS (
                    SELECT 1 FROM picks p WHERE p.team_id = $1 AND p.invoice_id = d.invoice_id
                      AND p.source_type = 'till' AND p.kit_sku_id IS NULL AND p.status = 'draft'
                ))) = 0 THEN coalesce(sum(c.amount), 0) END AS cost
            FROM documents d LEFT JOIN costs c ON c.id = d.id AND c.is_invoice = d.is_invoice
            GROUP BY d.day, d.location_id",
        )).bind::<SqlUuid, _>(team).bind::<Date, _>(window.previous)
            .bind::<Date, _>(window.end).bind::<Text, _>(CODE_INVENTORY).load::<Row>(conn)?
    } else {
        sql_query(concat!(sales_documents!(),
            "SELECT day, location_id, sum(net) AS net, count(*) FILTER (WHERE is_invoice) AS orders,
                    NULL::numeric AS cost
             FROM documents GROUP BY day, location_id",
        ))
        .bind::<SqlUuid, _>(team)
        .bind::<Date, _>(window.previous)
        .bind::<Date, _>(window.end)
        .load::<Row>(conn)?
    };
    Ok(rows
        .into_iter()
        .map(|row| DailySales {
            day: row.day,
            location_id: row.location_id,
            net: row.net,
            orders: row.orders,
            cost: row.cost,
        })
        .collect())
}

pub fn categories(
    conn: &mut PgConnection,
    team: Uuid,
    window: PerformanceWindow,
    location: Option<Uuid>,
) -> QueryResult<Vec<CategoryAmount>> {
    #[derive(QueryableByName)]
    struct Row {
        #[diesel(sql_type = Nullable<Text>)]
        name: Option<String>,
        #[diesel(sql_type = Nullable<SqlUuid>)]
        location_id: Option<Uuid>,
        #[diesel(sql_type = Numeric)]
        sales: Decimal,
    }
    let rows = sql_query(concat!(sales_documents!(),
        ", category_sales AS (
            SELECT coalesce(s.category, 'Uncategorised') AS name, d.location_id, sum(line.ex_vat) AS sales
            FROM documents d JOIN invoice_lines line ON line.team_id = $1 AND line.invoice_id = d.invoice_id
            LEFT JOIN skus s ON s.team_id = line.team_id AND s.id = line.sku_id
            WHERE d.is_invoice AND d.day >= $4 AND ($5 IS NULL OR d.location_id = $5)
            GROUP BY 1, d.location_id
        ), top AS (
            SELECT name, sum(sales) AS total FROM category_sales
            GROUP BY name ORDER BY total DESC, name LIMIT 5
        )
        SELECT top.name, cs.location_id, sum(cs.sales) AS sales
        FROM category_sales cs LEFT JOIN top ON top.name = cs.name
        GROUP BY top.name, top.total, cs.location_id
        ORDER BY top.total DESC NULLS LAST, top.name, cs.location_id",
    )).bind::<SqlUuid, _>(team).bind::<Date, _>(window.previous)
        .bind::<Date, _>(window.end).bind::<Date, _>(window.start)
        .bind::<Nullable<SqlUuid>, _>(location).load::<Row>(conn)?;
    Ok(rows
        .into_iter()
        .map(|row| CategoryAmount {
            name: row.name,
            location_id: row.location_id,
            sales: row.sales,
        })
        .collect())
}

pub fn best_sellers(
    conn: &mut PgConnection,
    team: Uuid,
    window: PerformanceWindow,
    location: Option<Uuid>,
) -> QueryResult<Vec<HomeBestSeller>> {
    #[derive(QueryableByName)]
    struct Row {
        #[diesel(sql_type = SqlUuid)]
        sku_id: Uuid,
        #[diesel(sql_type = Text)]
        our_ref: String,
        #[diesel(sql_type = Text)]
        name: String,
        #[diesel(sql_type = BigInt)]
        qty: i64,
        #[diesel(sql_type = Numeric)]
        net: Decimal,
        #[diesel(sql_type = Nullable<Numeric>)]
        previous: Option<Decimal>,
        #[diesel(embed)]
        photos: Photos,
    }
    let rows = sql_query(concat!(
        sales_documents!(),
        ", top AS (
            SELECT line.sku_id, sum(line.qty) FILTER (WHERE d.day >= $4) AS qty,
                sum(line.ex_vat) FILTER (WHERE d.day >= $4) AS net,
                sum(line.ex_vat) FILTER (WHERE d.day < $4) AS previous
            FROM invoice_lines line JOIN documents d ON d.invoice_id = line.invoice_id
            WHERE line.team_id = $1 AND line.sku_id IS NOT NULL AND d.is_invoice
              AND ($5 IS NULL OR d.location_id = $5)
            GROUP BY line.sku_id
        )
        SELECT s.id AS sku_id, s.our_ref, s.name, t.qty, t.net, t.previous, ",
        photo_columns!(),
        " FROM skus s JOIN top t ON t.sku_id = s.id
          WHERE s.team_id = $1 AND t.net > 0 ORDER BY t.net DESC, s.name, s.id LIMIT 10",
    ))
    .bind::<SqlUuid, _>(team)
    .bind::<Date, _>(window.previous)
    .bind::<Date, _>(window.end)
    .bind::<Date, _>(window.start)
    .bind::<Nullable<SqlUuid>, _>(location)
    .load::<Row>(conn)?;
    Ok(rows
        .into_iter()
        .map(|row| HomeBestSeller {
            sku_id: row.sku_id,
            our_ref: row.our_ref,
            name: row.name,
            photo_version: row.photos.version(),
            qty: Quantity(Decimal::from(row.qty)),
            net_zar: row.net,
            previous_net_zar: cents(row.previous.unwrap_or_default()),
        })
        .collect())
}

pub fn layout(
    conn: &mut PgConnection,
    team: Uuid,
    user: Uuid,
) -> QueryResult<Option<(Option<Value>, Value)>> {
    home_layouts::table
        .filter(home_layouts::team_id.eq(team))
        .filter(home_layouts::user_id.eq(user))
        .select((home_layouts::widgets, home_layouts::running_low))
        .first(conn)
        .optional()
}

pub fn save_layout(
    conn: &mut PgConnection,
    team: Uuid,
    user: Uuid,
    widgets: Option<Value>,
    rule: Value,
    now: Timestamp,
) -> QueryResult<()> {
    diesel::insert_into(home_layouts::table)
        .values((
            home_layouts::id.eq(Uuid::new_v4()),
            home_layouts::team_id.eq(team),
            home_layouts::user_id.eq(user),
            home_layouts::widgets.eq(&widgets),
            home_layouts::running_low.eq(&rule),
            home_layouts::created_at.eq(*now),
            home_layouts::updated_at.eq(*now),
        ))
        .on_conflict((home_layouts::team_id, home_layouts::user_id))
        .do_update()
        .set((
            home_layouts::widgets.eq(&widgets),
            home_layouts::running_low.eq(&rule),
            home_layouts::updated_at.eq(*now),
        ))
        .execute(conn)?;
    Ok(())
}

pub fn stock_request_report(
    conn: &mut PgConnection,
    team: Uuid,
) -> QueryResult<Option<(UtcTimestamp, Value)>> {
    use super::schema::storefront_stock_request_reports as reports;
    reports::table
        .filter(reports::team_id.eq(team))
        .select((reports::received_at, reports::items))
        .first(conn)
        .optional()
}

#[derive(QueryableByName)]
struct OpenLine {
    #[diesel(sql_type = SqlUuid)]
    id: Uuid,
    #[diesel(sql_type = Text)]
    number: String,
    #[diesel(sql_type = Text)]
    customer_name: String,
    #[diesel(sql_type = SqlUuid)]
    sku_id: Uuid,
    #[diesel(sql_type = Integer)]
    unheld: i32,
    #[diesel(sql_type = Integer)]
    qty: i32,
    #[diesel(sql_type = Numeric)]
    unit_ex_vat: Decimal,
    #[diesel(sql_type = Nullable<Numeric>)]
    discount: Option<Decimal>,
    #[diesel(sql_type = Numeric)]
    vat_rate: Decimal,
    #[diesel(sql_type = Numeric)]
    amount_paid: Decimal,
    #[diesel(sql_type = Numeric)]
    total_inc_vat: Decimal,
    #[diesel(sql_type = SqlTimestamp)]
    created_at: NaiveDateTime,
}

impl OpenLine {
    fn document(self, kind: HeldKind) -> OpenDocumentLine {
        OpenDocumentLine {
            kind,
            id: self.id,
            number: self.number,
            customer_name: self.customer_name,
            sku_id: self.sku_id,
            unheld: self.unheld,
            qty: self.qty,
            unit_ex_vat: self.unit_ex_vat,
            discount: self.discount,
            vat_rate: self.vat_rate,
            amount_paid: self.amount_paid,
            total_inc_vat: self.total_inc_vat,
            created_at: self.created_at.into(),
        }
    }
}

pub fn open_document_lines(
    conn: &mut PgConnection,
    team: Uuid,
) -> QueryResult<Vec<OpenDocumentLine>> {
    let orders = sql_query(
        "SELECT o.id, o.so_number AS number, c.name AS customer_name, line.sku_id,
                line.qty - line.held_qty AS unheld, line.qty, line.unit_ex_vat,
                line.discount_percent AS discount, o.vat_rate, o.amount_paid, o.total_inc_vat, o.created_at
         FROM sales_orders o
         JOIN sales_order_lines line ON line.team_id = o.team_id AND line.sales_order_id = o.id
         JOIN customers c ON c.team_id = o.team_id AND c.id = o.customer_id
         WHERE o.team_id = $1 AND NOT o.is_archive AND o.status IN ('open', 'awaiting_stock')
           AND EXISTS (SELECT 1 FROM sales_order_lines unheld
               WHERE unheld.team_id = o.team_id AND unheld.sales_order_id = o.id AND unheld.qty > unheld.held_qty)
         ORDER BY o.id, line.created_at, line.id",
    ).bind::<SqlUuid, _>(team).load::<OpenLine>(conn)?;
    let laybys = sql_query(
        "SELECT o.id, o.layby_number AS number, c.name AS customer_name, line.sku_id,
                line.qty AS unheld, line.qty, line.unit_ex_vat,
                NULL::numeric AS discount, o.vat_rate, o.amount_paid, o.total_inc_vat, o.created_at
         FROM laybys o
         JOIN layby_lines line ON line.team_id = o.team_id AND line.layby_id = o.id
         JOIN customers c ON c.team_id = o.team_id AND c.id = o.customer_id
         WHERE o.team_id = $1 AND NOT o.hold_stock AND o.status IN ('open', 'ready')
         ORDER BY o.id, line.created_at, line.id",
    )
    .bind::<SqlUuid, _>(team)
    .load::<OpenLine>(conn)?;
    Ok(orders
        .into_iter()
        .map(|row| row.document(HeldKind::SalesOrder))
        .chain(laybys.into_iter().map(|row| row.document(HeldKind::Layby)))
        .collect())
}

pub fn bom(conn: &mut PgConnection, team: Uuid, ids: &[Uuid]) -> QueryResult<BillOfMaterials> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows = sku_bom_lines::table
        .filter(sku_bom_lines::team_id.eq(team))
        .filter(sku_bom_lines::parent_sku_id.eq_any(ids))
        .select((
            sku_bom_lines::parent_sku_id,
            sku_bom_lines::component_sku_id,
            sku_bom_lines::qty,
        ))
        .load::<(Uuid, Uuid, Decimal)>(conn)?;
    let mut bom = BillOfMaterials::new();
    for (parent, component, qty) in rows {
        bom.entry(parent).or_default().push((component, qty));
    }
    Ok(bom)
}

/// The Home projections count positive balances only, even when a legacy row is oversold.
pub fn positive_shelf(
    conn: &mut PgConnection,
    team: Uuid,
    ids: &[Uuid],
) -> QueryResult<HashMap<Uuid, Decimal>> {
    use super::schema::location_stock;
    use diesel::dsl::sum;
    let rows = location_stock::table
        .inner_join(
            locations::table.on(locations::id
                .eq(location_stock::location_id)
                .and(locations::team_id.eq(location_stock::team_id))),
        )
        .filter(location_stock::team_id.eq(team))
        .filter(location_stock::sku_id.eq_any(ids))
        .filter(location_stock::on_hand.gt(Decimal::ZERO))
        .filter(locations::is_archived.eq(false))
        .filter(locations::type_.eq_any(SELLABLE_TYPES))
        .group_by(location_stock::sku_id)
        .select((location_stock::sku_id, sum(location_stock::on_hand)))
        .load::<(Uuid, Option<Decimal>)>(conn)?;
    Ok(rows
        .into_iter()
        .map(|(id, qty)| (id, qty.unwrap_or_default()))
        .collect())
}

pub fn products(conn: &mut PgConnection, team: Uuid, ids: &[Uuid]) -> QueryResult<Vec<Product>> {
    type ProductDetails = (
        Uuid,
        String,
        String,
        Option<i32>,
        bool,
        Option<String>,
        Photos,
    );
    let rows = skus::table
        .left_join(
            suppliers::table.on(suppliers::id
                .nullable()
                .eq(skus::preferred_supplier_id)
                .and(suppliers::team_id.eq(skus::team_id))),
        )
        .filter(skus::team_id.eq(team))
        .filter(skus::id.eq_any(ids))
        .filter(skus::is_archived.eq(false))
        .select((
            skus::id,
            skus::our_ref,
            skus::name,
            skus::lead_time_days,
            skus::do_not_reorder,
            suppliers::name.nullable(),
            Photos::as_select(),
        ))
        .load::<ProductDetails>(conn)?;
    Ok(rows
        .into_iter()
        .map(
            |(sku_id, our_ref, name, lead_time_days, do_not_reorder, supplier_name, photos)| {
                Product {
                    sku_id,
                    our_ref,
                    name,
                    lead_time_days,
                    do_not_reorder,
                    supplier_name,
                    photos: photos.into(),
                }
            },
        )
        .collect())
}

pub fn invoiced_quantities(
    conn: &mut PgConnection,
    team: Uuid,
    from_exclusive: NaiveDate,
    today: NaiveDate,
) -> QueryResult<HashMap<Uuid, Decimal>> {
    #[derive(QueryableByName)]
    struct Row {
        #[diesel(sql_type = SqlUuid)]
        sku_id: Uuid,
        #[diesel(sql_type = BigInt)]
        qty: i64,
    }
    let rows = sql_query(
        "SELECT line.sku_id, sum(line.qty) AS qty
         FROM invoice_lines line JOIN tax_invoices i ON i.team_id = line.team_id AND i.id = line.invoice_id
         WHERE line.team_id = $1 AND line.sku_id IS NOT NULL AND i.issue_date > $2 AND i.issue_date <= $3
         GROUP BY line.sku_id HAVING sum(line.qty) > 0",
    ).bind::<SqlUuid, _>(team).bind::<Date, _>(from_exclusive).bind::<Date, _>(today).load::<Row>(conn)?;
    Ok(rows
        .into_iter()
        .map(|row| (row.sku_id, Decimal::from(row.qty)))
        .collect())
}

pub fn open_orders(conn: &mut PgConnection, team: Uuid) -> QueryResult<Vec<OpenSalesOrder>> {
    #[derive(QueryableByName)]
    struct Row {
        #[diesel(sql_type = SqlUuid)]
        id: Uuid,
        #[diesel(sql_type = Text)]
        number: String,
        #[diesel(sql_type = Text)]
        customer_name: String,
        #[diesel(sql_type = Numeric)]
        total_inc_vat: Decimal,
        #[diesel(sql_type = SqlTimestamp)]
        created_at: NaiveDateTime,
        #[diesel(sql_type = Text)]
        status: String,
        #[diesel(sql_type = Bool)]
        awaiting_stock: bool,
        #[diesel(sql_type = Nullable<Text>)]
        delivery: Option<String>,
    }
    let rows = sql_query(
        "SELECT o.id, o.so_number AS number, c.name AS customer_name, o.total_inc_vat, o.created_at,
                o.status, o.awaiting_stock, d.status AS delivery
         FROM sales_orders o JOIN customers c ON c.team_id = o.team_id AND c.id = o.customer_id
         LEFT JOIN deliveries d ON d.team_id = o.team_id AND d.sales_order_id = o.id AND d.status <> 'cancelled'
         WHERE o.team_id = $1 AND NOT o.is_archive AND o.status IN ('open', 'awaiting_stock')",
    ).bind::<SqlUuid, _>(team).load::<Row>(conn)?;
    Ok(rows
        .into_iter()
        .map(|row| OpenSalesOrder {
            id: row.id,
            number: row.number,
            customer_name: row.customer_name,
            total_inc_vat: row.total_inc_vat,
            created_at: row.created_at.into(),
            status: row.status,
            awaiting_stock: row.awaiting_stock,
            delivery: row.delivery,
        })
        .collect())
}

pub fn arriving_lines(conn: &mut PgConnection, team: Uuid) -> QueryResult<Vec<ArrivingLine>> {
    use crate::domain::sku_overview::ArrivingStatus;
    #[derive(QueryableByName)]
    struct Row {
        #[diesel(sql_type = SqlUuid)]
        id: Uuid,
        #[diesel(sql_type = Text)]
        po_number: String,
        #[diesel(sql_type = Text)]
        supplier_name: String,
        #[diesel(sql_type = Text)]
        status: String,
        #[diesel(sql_type = Timestamptz)]
        ordered_at: DateTime<Utc>,
        #[diesel(sql_type = Nullable<Integer>)]
        lead_time_days: Option<i32>,
        #[diesel(sql_type = Numeric)]
        qty: Decimal,
    }
    let statuses: Vec<_> = ArrivingStatus::ALL
        .iter()
        .map(|status| status.as_str())
        .collect();
    let rows = sql_query(
        "SELECT po.id, po.po_number, s.name AS supplier_name, po.status, sku.lead_time_days, line.qty,
                coalesce(po.ordered_at, timezone('UTC', po.created_at)) AS ordered_at
         FROM purchase_orders po
         JOIN po_lines line ON line.team_id = po.team_id AND line.po_id = po.id
         JOIN suppliers s ON s.team_id = po.team_id AND s.id = po.supplier_id
         LEFT JOIN skus sku ON sku.team_id = po.team_id AND sku.id = line.sku_id
         WHERE po.team_id = $1 AND NOT po.is_archive AND po.status = ANY($2)",
    ).bind::<SqlUuid, _>(team).bind::<diesel::sql_types::Array<Text>, _>(statuses).load::<Row>(conn)?;
    Ok(rows
        .into_iter()
        .map(|row| ArrivingLine {
            id: row.id,
            po_number: row.po_number,
            supplier_name: row.supplier_name,
            status: row.status,
            ordered_at: UtcTimestamp(row.ordered_at),
            lead_time_days: row.lead_time_days,
            qty: row.qty,
        })
        .collect())
}

pub fn stock_age(
    conn: &mut PgConnection,
    team: Uuid,
    can_view_cost: bool,
) -> QueryResult<Vec<StockAgeRow>> {
    #[derive(QueryableByName)]
    struct Row {
        #[diesel(sql_type = Text)]
        category: String,
        #[diesel(sql_type = Timestamptz)]
        since: DateTime<Utc>,
        #[diesel(sql_type = Numeric)]
        on_hand: Decimal,
        #[diesel(sql_type = Nullable<Numeric>)]
        unit_cost_zar: Option<Decimal>,
    }
    let rows = sql_query(
        "WITH receipts AS (
            SELECT line.sku_id, max(po.received_at) AS received FROM po_lines line
            JOIN purchase_orders po ON po.team_id = line.team_id AND po.id = line.po_id
            WHERE line.team_id = $1 AND po.received_at IS NOT NULL GROUP BY line.sku_id
        )
        SELECT coalesce(s.category, 'Uncategorised') AS category, stock.on_hand,
               CASE WHEN $2 THEN stock.unit_cost_zar END AS unit_cost_zar,
               coalesce(r.received, timezone('UTC', s.created_at)) AS since
        FROM location_stock stock JOIN skus s ON s.team_id = stock.team_id AND s.id = stock.sku_id
        LEFT JOIN receipts r ON r.sku_id = s.id
        WHERE stock.team_id = $1 AND stock.on_hand > 0",
    )
    .bind::<SqlUuid, _>(team)
    .bind::<Bool, _>(can_view_cost)
    .load::<Row>(conn)?;
    Ok(rows
        .into_iter()
        .map(|row| StockAgeRow {
            category: row.category,
            since: UtcTimestamp(row.since),
            on_hand: row.on_hand,
            unit_cost_zar: row.unit_cost_zar,
        })
        .collect())
}

pub fn invoice_balances(conn: &mut PgConnection, team: Uuid) -> QueryResult<Vec<InvoiceBalance>> {
    #[derive(QueryableByName)]
    struct Row {
        #[diesel(sql_type = SqlUuid)]
        customer_id: Uuid,
        #[diesel(sql_type = Text)]
        customer_name: String,
        #[diesel(sql_type = Numeric)]
        balance: Decimal,
        #[diesel(sql_type = Nullable<Date>)]
        due_date: Option<NaiveDate>,
    }
    let rows = sql_query(
        "SELECT i.customer_id, c.name AS customer_name, i.due_date, b.balance FROM tax_invoices i
         JOIN customers c ON c.team_id = i.team_id AND c.id = i.customer_id
         CROSS JOIN LATERAL (SELECT round(round(i.total_inc_vat - i.amount_paid - i.amount_credited, 2), 2) AS balance) b
         WHERE i.team_id = $1 AND NOT i.is_archive AND b.balance > 0",
    ).bind::<SqlUuid, _>(team).load::<Row>(conn)?;
    Ok(rows
        .into_iter()
        .map(|row| InvoiceBalance {
            customer_id: row.customer_id,
            customer_name: row.customer_name,
            balance: row.balance,
            due_date: row.due_date,
        })
        .collect())
}

pub fn owing_bills(conn: &mut PgConnection, team: Uuid) -> QueryResult<Vec<(Bill, String)>> {
    use crate::domain::bills::BillApproval;
    let ids = bills_table::table
        .filter(bills_table::team_id.eq(team))
        .filter(bills_table::is_archive.eq(false))
        .filter(bills_table::archived_at.is_null())
        .filter(bills_table::voided_at.is_null())
        .filter(bills_table::approval_status.ne(BillApproval::Draft))
        .filter(bills_table::amount_zar.gt(bills_table::amount_paid_zar))
        .select(bills_table::id)
        .load::<Uuid>(conn)?;
    bills::list_by_ids(conn, &ids)
}

pub fn cash(
    conn: &mut PgConnection,
    team: Uuid,
    first: NaiveDate,
    today: NaiveDate,
) -> QueryResult<Vec<(NaiveDate, bool, Decimal)>> {
    #[derive(QueryableByName)]
    struct Row {
        #[diesel(sql_type = Date)]
        paid_on: NaiveDate,
        #[diesel(sql_type = Bool)]
        incoming: bool,
        #[diesel(sql_type = Numeric)]
        amount: Decimal,
    }
    let rows = sql_query(
        "SELECT paid_on, direction = 'in' AS incoming, sum(amount_zar) AS amount
         FROM payments WHERE team_id = $1 AND voided_at IS NULL AND paid_on BETWEEN $2 AND $3
         GROUP BY paid_on, direction",
    )
    .bind::<SqlUuid, _>(team)
    .bind::<Date, _>(first)
    .bind::<Date, _>(today)
    .load::<Row>(conn)?;
    Ok(rows
        .into_iter()
        .map(|row| (row.paid_on, row.incoming, row.amount))
        .collect())
}
