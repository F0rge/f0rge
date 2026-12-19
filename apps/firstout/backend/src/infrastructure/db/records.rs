//! Imported records. The row queries keep the original archive and tenant filters.

use chrono::NaiveDate;
use diesel::{
    deserialize::QueryableByName,
    pg::Pg,
    prelude::*,
    query_builder::{BoxedSqlQuery, SqlQuery},
    sql_query,
    sql_types::{BigInt, Bool, Date, Nullable, Numeric, Text, Uuid as SqlUuid},
};
use rust_decimal::Decimal;
use uuid::Uuid;

use crate::domain::{
    page::{Page, PageParams},
    quantity::Quantity,
    records::*,
};

macro_rules! projection {
    (@value kind, $value:expr) => { SalesHistoryKind::from($value) };
    (@value $field:ident, $value:expr) => { $value };
    ($row:ident => $domain:ident { $($field:ident: $rust:ty = $sql:ty),+ $(,)? }) => {
        #[derive(QueryableByName)]
        struct $row {
            $(#[diesel(sql_type = $sql)] $field: $rust),+
        }

        impl From<$row> for $domain {
            fn from(row: $row) -> Self {
                Self { $($field: projection!(@value $field, row.$field)),+ }
            }
        }
    };
}

projection! { AddressResponseProjection => AddressResponse {
    id: Uuid = SqlUuid,
    address_type: Option<String> = Nullable<Text>,
    is_default: bool = Bool,
    line1: Option<String> = Nullable<Text>,
    line2: Option<String> = Nullable<Text>,
    city: Option<String> = Nullable<Text>,
    state: Option<String> = Nullable<Text>,
    postcode: Option<String> = Nullable<Text>,
    country: Option<String> = Nullable<Text>,
} }

projection! { ContactResponseProjection => ContactResponse {
    id: Uuid = SqlUuid,
    name: Option<String> = Nullable<Text>,
    job_title: Option<String> = Nullable<Text>,
    phone: Option<String> = Nullable<Text>,
    mobile: Option<String> = Nullable<Text>,
    fax: Option<String> = Nullable<Text>,
    email: Option<String> = Nullable<Text>,
    website: Option<String> = Nullable<Text>,
    comment: Option<String> = Nullable<Text>,
    is_default: bool = Bool,
    include_in_emails: bool = Bool,
} }

projection! { SupplierPriceRowProjection => SupplierPriceRow {
    id: Uuid = SqlUuid,
    supplier_id: Uuid = SqlUuid,
    supplier_name: String = Text,
    sku_id: Uuid = SqlUuid,
    our_ref: String = Text,
    sku_name: String = Text,
    supplier_sku: Option<String> = Nullable<Text>,
    currency: String = Text,
    latest_price: Option<Decimal> = Nullable<Numeric>,
    fixed_price: Option<Decimal> = Nullable<Numeric>,
} }

projection! { SalesHistoryRowProjection => SalesHistoryRow {
    id: Uuid = SqlUuid,
    kind: bool = Bool,
    document_id: Uuid = SqlUuid,
    document_number: String = Text,
    issue_date: NaiveDate = Date,
    customer_id: Option<Uuid> = Nullable<SqlUuid>,
    customer_name: Option<String> = Nullable<Text>,
    sku_id: Option<Uuid> = Nullable<SqlUuid>,
    our_ref: Option<String> = Nullable<Text>,
    description: String = Text,
    qty: Decimal = Numeric,
    ex_vat: Decimal = Numeric,
    vat_amount: Decimal = Numeric,
    inc_vat: Decimal = Numeric,
} }

projection! { PurchaseHistoryRowProjection => PurchaseHistoryRow {
    id: Uuid = SqlUuid,
    bill_id: Uuid = SqlUuid,
    bill_number: String = Text,
    issue_date: NaiveDate = Date,
    supplier_id: Uuid = SqlUuid,
    supplier_name: String = Text,
    description: String = Text,
    qty: Quantity = Numeric,
    currency: String = Text,
    unit_amount: Option<Decimal> = Nullable<Numeric>,
    amount_foreign: Option<Decimal> = Nullable<Numeric>,
    fx_rate_known: bool = Bool,
    bill_amount_zar: Option<Decimal> = Nullable<Numeric>,
} }

projection! { StockByBinRowProjection => StockByBinRow {
    id: Uuid = SqlUuid,
    is_archived: bool = Bool,
    location_id: Uuid = SqlUuid,
    location_name: String = Text,
    bin_id: Uuid = SqlUuid,
    bin_code: String = Text,
    sku_id: Uuid = SqlUuid,
    our_ref: String = Text,
    sku_name: String = Text,
    on_hand: Quantity = Numeric,
} }

pub fn addresses(
    conn: &mut PgConnection,
    team: Uuid,
    party: Party,
    id: Uuid,
) -> QueryResult<Vec<AddressResponse>> {
    let source = match party {
        Party::Customer => "FROM customer_addresses WHERE team_id = $1 AND customer_id = $2",
        Party::Supplier => "FROM supplier_addresses WHERE team_id = $1 AND supplier_id = $2",
    };
    sql_query("SELECT id, address_type, is_default, line1, line2, city, state, postcode, country ")
        .sql(source)
        .sql(" ORDER BY is_default DESC, address_type")
        .bind::<SqlUuid, _>(team)
        .bind::<SqlUuid, _>(id)
        .load::<AddressResponseProjection>(conn)
        .map(|rows| rows.into_iter().map(Into::into).collect())
}

pub fn contacts(
    conn: &mut PgConnection,
    team: Uuid,
    party: Party,
    id: Uuid,
) -> QueryResult<Vec<ContactResponse>> {
    let source = match party {
        Party::Customer => "FROM customer_contacts WHERE team_id = $1 AND customer_id = $2",
        Party::Supplier => "FROM supplier_contacts WHERE team_id = $1 AND supplier_id = $2",
    };
    sql_query("SELECT id, name, job_title, phone, mobile, fax, email, website, comment, is_default, include_in_emails ")
        .sql(source).sql(" ORDER BY is_default DESC, name")
        .bind::<SqlUuid, _>(team).bind::<SqlUuid, _>(id)
        .load::<ContactResponseProjection>(conn)
        .map(|rows| rows.into_iter().map(Into::into).collect())
}

#[derive(QueryableByName)]
struct Count {
    #[diesel(sql_type = BigInt)]
    total: i64,
}

fn list<Row, Model>(
    conn: &mut PgConnection,
    page: Option<&PageParams>,
    query: impl Fn(&'static str) -> BoxedSqlQuery<'static, Pg, SqlQuery>,
    pagination: &'static str,
) -> QueryResult<Page<Model>>
where
    Row: QueryableByName<Pg> + Into<Model> + 'static,
{
    let total = if page.is_some() {
        Some(
            query("SELECT count(*) AS total FROM (")
                .sql(") AS rows")
                .get_result::<Count>(conn)?
                .total,
        )
    } else {
        None
    };
    let mut statement = query("");
    if let Some(page) = page {
        statement = statement
            .sql(pagination)
            .bind::<BigInt, _>(page.limit)
            .bind::<BigInt, _>(page.offset);
    }
    let rows = statement.load::<Row>(conn)?;
    Ok(Page {
        total: total.unwrap_or(rows.len() as i64),
        items: rows.into_iter().map(Into::into).collect(),
    })
}

fn pattern(page: Option<&PageParams>) -> Option<String> {
    page.and_then(|page| page.q.as_deref())
        .map(|q| format!("%{}%", q.replace('%', "").replace('_', " ")))
}

pub fn supplier_prices(
    conn: &mut PgConnection,
    team: Uuid,
    page: Option<&PageParams>,
    (supplier, sku): (Option<Uuid>, Option<Uuid>),
    show_cost: bool,
) -> QueryResult<Page<SupplierPriceRow>> {
    let pattern = pattern(page);
    list::<SupplierPriceRowProjection, _>(
        conn,
        page,
        |prefix| {
            sql_query(prefix)
                .into_boxed()
                .sql(
                    "SELECT p.id, s.id AS supplier_id, s.name AS supplier_name, k.id AS sku_id,
                    k.our_ref, k.name AS sku_name, p.supplier_sku, s.default_currency AS currency,
                    CASE WHEN $5 THEN p.latest_price END AS latest_price,
                    CASE WHEN $5 THEN p.fixed_price END AS fixed_price
             FROM sku_supplier_prices p
             JOIN suppliers s ON s.id = p.supplier_id AND s.team_id = $1
             JOIN skus k ON k.id = p.sku_id AND k.team_id = $1
             WHERE p.team_id = $1 AND ($2 IS NULL OR p.supplier_id = $2)
                 AND ($3 IS NULL OR p.sku_id = $3)
                 AND ($4 IS NULL OR k.our_ref ILIKE $4 OR k.name ILIKE $4
                     OR p.supplier_sku ILIKE $4 OR s.name ILIKE $4)
             ORDER BY s.name, k.our_ref",
                )
                .bind::<SqlUuid, _>(team)
                .bind::<Nullable<SqlUuid>, _>(supplier)
                .bind::<Nullable<SqlUuid>, _>(sku)
                .bind::<Nullable<Text>, _>(pattern.clone())
                .bind::<Bool, _>(show_cost)
        },
        " LIMIT $6 OFFSET $7",
    )
}

pub fn sales_history(
    conn: &mut PgConnection,
    team: Uuid,
    page: Option<&PageParams>,
    (customer, sku): (Option<Uuid>, Option<Uuid>),
    dates: &HistoryDates,
) -> QueryResult<Page<SalesHistoryRow>> {
    let pattern = pattern(page);
    list::<SalesHistoryRowProjection, _>(
        conn,
        page,
        |prefix| {
            sql_query(prefix).into_boxed().sql(
            "WITH lines AS (
                SELECT l.id, false AS kind, i.id AS document_id, i.invoice_number AS document_number,
                       i.issue_date, i.customer_id, l.sku_id, l.description,
                       l.qty::numeric(14,4) AS qty, l.ex_vat, l.vat_amount, l.inc_vat
                FROM tax_invoices i JOIN invoice_lines l ON l.invoice_id = i.id AND l.team_id = $1
                WHERE i.team_id = $1 AND i.is_archive
                UNION ALL
                SELECT l.id, true, c.id, c.document_number, c.issue_date, c.customer_id, l.sku_id,
                       l.description, l.qty, l.ex_vat, l.vat_amount, l.inc_vat
                FROM archive_credit_notes c
                JOIN archive_credit_note_lines l ON l.credit_note_id = c.id AND l.team_id = $1
                WHERE c.team_id = $1
             )
             SELECT lines.*, c.name AS customer_name, k.our_ref
             FROM lines
             LEFT JOIN customers c ON c.id = lines.customer_id AND c.team_id = $1
             LEFT JOIN skus k ON k.id = lines.sku_id AND k.team_id = $1
             WHERE ($2 IS NULL OR lines.customer_id = $2) AND ($3 IS NULL OR lines.sku_id = $3)
                 AND ($4 IS NULL OR issue_date >= $4) AND ($5 IS NULL OR issue_date <= $5)
                 AND ($6 IS NULL OR document_number ILIKE $6 OR description ILIKE $6
                     OR c.name ILIKE $6 OR k.our_ref ILIKE $6)
             ORDER BY issue_date DESC, document_number DESC")
            .bind::<SqlUuid, _>(team)
            .bind::<Nullable<SqlUuid>, _>(customer)
            .bind::<Nullable<SqlUuid>, _>(sku)
            .bind::<Nullable<Date>, _>(dates.from)
            .bind::<Nullable<Date>, _>(dates.to)
            .bind::<Nullable<Text>, _>(pattern.clone())
        },
        " LIMIT $7 OFFSET $8",
    )
}

pub fn purchase_history(
    conn: &mut PgConnection,
    team: Uuid,
    page: Option<&PageParams>,
    supplier: Option<Uuid>,
    dates: &HistoryDates,
    show_cost: bool,
) -> QueryResult<Page<PurchaseHistoryRow>> {
    let pattern = pattern(page);
    list::<PurchaseHistoryRowProjection, _>(
        conn,
        page,
        |prefix| {
            sql_query(prefix).into_boxed().sql(
            "SELECT l.id, b.id AS bill_id, coalesce(nullif(b.supplier_ref, ''), b.bill_number) AS bill_number,
                    b.issue_date, s.id AS supplier_id, s.name AS supplier_name, l.description, l.qty,
                    b.currency, CASE WHEN $6 AND (b.cin7_source_payload->>'format')
                        IS DISTINCT FROM 'cin7-prepared-v1' THEN l.unit_amount END AS unit_amount,
                    CASE WHEN $6 THEN l.amount_foreign END AS amount_foreign, b.fx_rate_known,
                    CASE WHEN $6 AND b.fx_rate_known THEN b.amount_zar END AS bill_amount_zar
             FROM bills b JOIN bill_lines l ON l.bill_id = b.id AND l.team_id = $1
             JOIN suppliers s ON s.id = b.supplier_id AND s.team_id = $1
             WHERE b.team_id = $1 AND b.is_archive AND ($2 IS NULL OR s.id = $2)
                 AND ($3 IS NULL OR issue_date >= $3) AND ($4 IS NULL OR issue_date <= $4)
                 AND ($5 IS NULL OR b.bill_number ILIKE $5 OR b.supplier_ref ILIKE $5
                     OR l.description ILIKE $5 OR s.name ILIKE $5)
             ORDER BY b.issue_date DESC, b.bill_number, l.sort_order")
            .bind::<SqlUuid, _>(team)
            .bind::<Nullable<SqlUuid>, _>(supplier)
            .bind::<Nullable<Date>, _>(dates.from)
            .bind::<Nullable<Date>, _>(dates.to)
            .bind::<Nullable<Text>, _>(pattern.clone())
            .bind::<Bool, _>(show_cost)
        },
        " LIMIT $7 OFFSET $8",
    )
}

pub fn stock_by_bin(
    conn: &mut PgConnection,
    team: Uuid,
    page: Option<&PageParams>,
    location: Option<Uuid>,
    sku: Option<Uuid>,
) -> QueryResult<Page<StockByBinRow>> {
    let pattern = pattern(page);
    list::<StockByBinRowProjection, _>(
        conn,
        page,
        |prefix| {
            sql_query(prefix).into_boxed().sql(
            "SELECT s.id, l.id AS location_id, l.name AS location_name, b.id AS bin_id, b.code AS bin_code,
                    k.id AS sku_id, k.is_archived, k.our_ref, k.name AS sku_name, s.on_hand
             FROM bin_stock s JOIN location_bins b ON b.id = s.bin_id AND b.team_id = $1
             JOIN locations l ON l.id = b.location_id AND l.team_id = $1
             JOIN skus k ON k.id = s.sku_id AND k.team_id = $1
             WHERE s.team_id = $1 AND s.on_hand <> 0 AND ($2 IS NULL OR l.id = $2)
                 AND ($3 IS NULL OR k.id = $3) AND ($4 IS NULL OR k.our_ref ILIKE $4 OR k.name ILIKE $4)
             ORDER BY l.name, b.code, k.our_ref")
            .bind::<SqlUuid, _>(team)
            .bind::<Nullable<SqlUuid>, _>(location)
            .bind::<Nullable<SqlUuid>, _>(sku)
            .bind::<Nullable<Text>, _>(pattern.clone())
        },
        " LIMIT $5 OFFSET $6",
    )
}
