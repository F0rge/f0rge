//! `customers`, with what they owe on `tax_invoices` and `laybys`.

use std::collections::HashMap;

use chrono::NaiveDate;
use diesel::{
    dsl::{case_when, count, max, sum},
    pg::Pg,
    prelude::*,
    sql_types::{Bool, Nullable, Text},
};
use rust_decimal::Decimal;
use uuid::Uuid;

use super::{
    functions::lower,
    payment_terms::{invoice_balance, invoice_overdue},
    rows::row,
    schema::{customers, laybys, tax_invoices},
    skus::escape_like,
};
use crate::domain::{
    customer_match::{DuplicateKeys, phone_search_needles},
    customers::{
        Customer, CustomerSummary, CustomerType, InvoiceTotals, LaybyTotals, NewCustomer,
        PriceClassification,
    },
    party_archive::PartyArchiveCounts,
    text::strip,
    time::Timestamp,
};

/// `LaybyStatus.OPEN` and `LaybyStatus.READY`.
const ACTIVE_LAYBYS: [&str; 2] = ["open", "ready"];

diesel::define_sql_function! { fn btrim(value: Text) -> Text; }
diesel::define_sql_function! {
    #[sql_name = "regexp_replace"]
    fn replace_pattern(value: Text, pattern: Text, replacement: Text, flags: Text) -> Text;
}

row! {
    struct CustomerRow in customers for Customer {
        id: Uuid,
        name: String,
        email: Option<String>,
        phone: Option<String>,
        phone_national: Option<String>,
        vat_number: Option<String>,
        billing_address: Option<String>,
        customer_type: CustomerType,
        price_tier: String,
        price_classification: PriceClassification,
        credit_limit: Option<Decimal>,
        is_archived: bool,
        on_hold: bool,
        on_hold_reason: Option<String>,
        payment_terms_days: Option<i32>,
        price_list_id: Option<Uuid>,
        created_at: Timestamp,
        updated_at: Timestamp,
    }
}

row! {
    struct SummaryRow in customers for CustomerSummary {
        id: Uuid,
        name: String,
        email: Option<String>,
        phone: Option<String>,
        is_archived: bool,
        customer_type: CustomerType,
        price_classification: PriceClassification,
        price_list_id: Option<Uuid>,
        payment_terms_days: Option<i32>,
        on_hold: bool,
    }
}

type Condition = Box<dyn BoxableExpression<customers::table, Pg, SqlType = Nullable<Bool>>>;

fn any_of(conditions: Vec<Condition>) -> Option<Condition> {
    conditions
        .into_iter()
        .reduce(|left, right| Box::new(left.or(right)))
}

/// Part of a name, an email or a phone number in any South African notation.
fn matches_search(text: &str) -> Option<Condition> {
    let term = strip(text);
    if term.is_empty() {
        return None;
    }
    let contains = |text: &str| format!("%{}%", escape_like(text));
    let mut conditions: Vec<Condition> = vec![
        Box::new(customers::name.ilike(contains(term)).nullable()),
        Box::new(customers::email.ilike(contains(term))),
    ];
    for needle in phone_search_needles(term) {
        conditions.push(Box::new(customers::phone_national.ilike(contains(&needle))));
    }
    any_of(conditions)
}

pub fn by_id(conn: &mut PgConnection, team_id: Uuid, id: Uuid) -> QueryResult<Option<Customer>> {
    let found = customers::table
        .find(id)
        .filter(customers::team_id.eq(team_id))
        .select(CustomerRow::as_select())
        .first(conn)
        .optional()?;
    Ok(found.map(Customer::from))
}

pub fn list_by_ids(
    conn: &mut PgConnection,
    team_id: Uuid,
    ids: &[Uuid],
) -> QueryResult<Vec<Customer>> {
    let rows = customers::table
        .filter(
            customers::id
                .eq_any(ids)
                .and(customers::team_id.eq(team_id)),
        )
        .select(CustomerRow::as_select())
        .load(conn)?;
    Ok(rows.into_iter().map(Customer::from).collect())
}

pub fn list(
    conn: &mut PgConnection,
    team_id: Uuid,
    search: Option<&str>,
    archived: bool,
) -> QueryResult<Vec<Customer>> {
    let mut query = customers::table
        .filter(customers::team_id.eq(team_id))
        .filter(customers::is_archived.eq(archived))
        .order(customers::name)
        .select(CustomerRow::as_select())
        .into_boxed();
    if let Some(condition) = matches_search(search.unwrap_or_default()) {
        query = query.filter(condition);
    }
    let rows = query.load(conn)?;
    Ok(rows.into_iter().map(Customer::from).collect())
}

/// `None` lists archived and active customers.
pub fn list_summaries(
    conn: &mut PgConnection,
    team_id: Uuid,
    archived: Option<bool>,
) -> QueryResult<Vec<CustomerSummary>> {
    let mut query = customers::table
        .filter(customers::team_id.eq(team_id))
        .order(customers::name)
        .select(SummaryRow::as_select())
        .into_boxed();
    if let Some(archived) = archived {
        query = query.filter(customers::is_archived.eq(archived));
    }
    let rows = query.load(conn)?;
    Ok(rows.into_iter().map(CustomerSummary::from).collect())
}

pub fn archive_counts(conn: &mut PgConnection, team_id: Uuid) -> QueryResult<PartyArchiveCounts> {
    let (active, archived) = customers::table
        .filter(customers::team_id.eq(team_id))
        .select((
            count(customers::id).aggregate_filter(customers::is_archived.eq(false)),
            count(customers::id).aggregate_filter(customers::is_archived.eq(true)),
        ))
        .first(conn)?;
    Ok(PartyArchiveCounts { active, archived })
}

/// At most 50 customers who share a key. `DuplicateKeys::matched_fields` says which.
pub fn possible_duplicates(
    conn: &mut PgConnection,
    team_id: Uuid,
    keys: &DuplicateKeys,
) -> QueryResult<Vec<Customer>> {
    let mut conditions: Vec<Condition> = Vec::new();
    if !keys.name.is_empty() {
        let single_spaced = replace_pattern(btrim(customers::name), r"\s+", " ", "g");
        conditions.push(Box::new(
            lower(single_spaced).eq(keys.name.clone()).nullable(),
        ));
    }
    if !keys.email.is_empty() {
        let email = lower(btrim(customers::email.assume_not_null()));
        conditions.push(Box::new(email.eq(keys.email.clone()).nullable()));
    }
    if !keys.phone.is_empty() {
        conditions.push(Box::new(customers::phone_national.eq(keys.phone.clone())));
    }
    let Some(condition) = any_of(conditions) else {
        return Ok(Vec::new());
    };
    let rows = customers::table
        .filter(customers::team_id.eq(team_id))
        .filter(condition)
        .order(customers::name)
        .limit(50)
        .select(CustomerRow::as_select())
        .load(conn)?;
    Ok(rows.into_iter().map(Customer::from).collect())
}

pub fn insert(
    conn: &mut PgConnection,
    customer: &NewCustomer,
    now: Timestamp,
) -> QueryResult<Customer> {
    diesel::insert_into(customers::table)
        .values((
            customers::id.eq(Uuid::new_v4()),
            customers::name.eq(&customer.name),
            customers::email.eq(&customer.email),
            customers::phone.eq(&customer.phone),
            customers::vat_number.eq(&customer.vat_number),
            customers::billing_address.eq(&customer.billing_address),
            customers::customer_type.eq(CustomerType::from(customer.price_classification)),
            customers::price_classification.eq(customer.price_classification),
            customers::price_tier.eq(&customer.price_tier),
            customers::payment_terms_days.eq(customer.payment_terms_days),
            customers::price_list_id.eq(customer.price_list_id),
            customers::is_archived.eq(false),
            customers::on_hold.eq(false),
            customers::created_at.eq(now),
            customers::updated_at.eq(now),
        ))
        .returning(CustomerRow::as_returning())
        .get_result(conn)
        .map(Customer::from)
}

/// Writes the fields that differ from `before`, and no other. Call it only when one differs.
pub fn save(
    conn: &mut PgConnection,
    before: &Customer,
    customer: &Customer,
    now: Timestamp,
) -> QueryResult<Customer> {
    macro_rules! changed {
        ($field:ident) => {
            (before.$field != customer.$field)
                .then(|| customers::$field.eq(customer.$field.clone()))
        };
    }
    diesel::update(customers::table.find(customer.id))
        .set((
            changed!(name),
            changed!(email),
            changed!(phone),
            changed!(vat_number),
            changed!(billing_address),
            changed!(customer_type),
            changed!(price_tier),
            changed!(price_classification),
            changed!(credit_limit),
            changed!(is_archived),
            changed!(on_hold),
            changed!(on_hold_reason),
            changed!(payment_terms_days),
            changed!(price_list_id),
            customers::updated_at.eq(now),
        ))
        .returning(CustomerRow::as_returning())
        .get_result(conn)
        .map(Customer::from)
}

type InvoiceTotalsRow = (
    Uuid,
    i64,
    Option<Decimal>,
    i64,
    Option<Decimal>,
    Option<NaiveDate>,
);

/// Open and overdue invoices per customer. A customer without invoices is absent.
pub fn invoice_totals(
    conn: &mut PgConnection,
    customer_ids: &[Uuid],
    as_of: NaiveDate,
) -> QueryResult<HashMap<Uuid, InvoiceTotals>> {
    if customer_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let open = || {
        invoice_balance()
            .gt(Decimal::ZERO)
            .and(tax_invoices::is_archive.eq(false))
    };
    let rows: Vec<InvoiceTotalsRow> = tax_invoices::table
        .filter(tax_invoices::customer_id.eq_any(customer_ids))
        .group_by(tax_invoices::customer_id)
        .select((
            tax_invoices::customer_id,
            count(tax_invoices::id).aggregate_filter(open()),
            sum(case_when(open(), invoice_balance())),
            count(tax_invoices::id).aggregate_filter(invoice_overdue(as_of).assume_not_null()),
            sum(case_when(
                invoice_overdue(as_of).assume_not_null(),
                invoice_balance(),
            )),
            max(tax_invoices::issue_date),
        ))
        .load(conn)?;
    let totals = |(id, open_count, open_zar, overdue_count, overdue_zar, last_purchase_date)| {
        let totals = InvoiceTotals {
            open_count,
            open_zar: Option::unwrap_or_default(open_zar),
            overdue_count,
            overdue_zar: Option::unwrap_or_default(overdue_zar),
            last_purchase_date,
        };
        (id, totals)
    };
    Ok(rows.into_iter().map(totals).collect())
}

/// Open and ready laybys per customer. A customer without laybys is absent.
pub fn layby_totals(
    conn: &mut PgConnection,
    customer_ids: &[Uuid],
) -> QueryResult<HashMap<Uuid, LaybyTotals>> {
    if customer_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let active = || laybys::status.eq_any(ACTIVE_LAYBYS);
    let rows: Vec<(Uuid, i64, Option<Decimal>)> = laybys::table
        .filter(laybys::customer_id.eq_any(customer_ids))
        .group_by(laybys::customer_id)
        .select((
            laybys::customer_id,
            count(laybys::id).aggregate_filter(active()),
            sum(case_when(
                active(),
                laybys::total_inc_vat - laybys::amount_paid,
            )),
        ))
        .load(conn)?;
    let totals = |(id, active_count, active_zar)| {
        let totals = LaybyTotals {
            active_count,
            active_zar: Option::unwrap_or_default(active_zar),
        };
        (id, totals)
    };
    Ok(rows.into_iter().map(totals).collect())
}
