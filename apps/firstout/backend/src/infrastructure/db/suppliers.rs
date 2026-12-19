//! `suppliers`.

use std::collections::HashMap;

use diesel::{dsl::count, prelude::*};
use uuid::Uuid;

use super::{
    functions::lower,
    rows::row,
    schema::{sku_supplier_prices, suppliers},
};
use crate::domain::{
    party_archive::{PartyArchiveCounts, SupplierStanding},
    suppliers::{Supplier, SupplierSummary},
    time::Timestamp,
};

row! {
    struct StandingRow in suppliers for SupplierStanding {
        id: Uuid,
        name: String,
        is_archived: bool,
    }
}

row! {
    struct SupplierRow in suppliers for Supplier {
        id: Uuid,
        name: String,
        default_currency: String,
        vat_number: Option<String>,
        address: Option<String>,
        is_archived: bool,
        created_at: Timestamp,
        updated_at: Timestamp,
    }
}

row! {
    struct SummaryRow in suppliers for SupplierSummary {
        id: Uuid,
        name: String,
        default_currency: String,
        is_archived: bool,
    }
}

pub fn standing(
    conn: &mut PgConnection,
    team_id: Uuid,
    id: Uuid,
) -> QueryResult<Option<SupplierStanding>> {
    let found = suppliers::table
        .find(id)
        .filter(suppliers::team_id.eq(team_id))
        .select(StandingRow::as_select())
        .first(conn)
        .optional()?;
    Ok(found.map(SupplierStanding::from))
}

pub fn by_id(conn: &mut PgConnection, team_id: Uuid, id: Uuid) -> QueryResult<Option<Supplier>> {
    let found = suppliers::table
        .find(id)
        .filter(suppliers::team_id.eq(team_id))
        .select(SupplierRow::as_select())
        .first(conn)
        .optional()?;
    Ok(found.map(Supplier::from))
}

/// Whatever the capitals.
pub fn by_name(
    conn: &mut PgConnection,
    team_id: Uuid,
    name: &str,
) -> QueryResult<Option<Supplier>> {
    let found = suppliers::table
        .filter(suppliers::team_id.eq(team_id))
        .filter(lower(suppliers::name).eq(name.to_lowercase()))
        .select(SupplierRow::as_select())
        .first(conn)
        .optional()?;
    Ok(found.map(Supplier::from))
}

pub fn list_by_ids(
    conn: &mut PgConnection,
    team_id: Uuid,
    ids: &[Uuid],
) -> QueryResult<Vec<Supplier>> {
    let rows = suppliers::table
        .filter(
            suppliers::id
                .eq_any(ids)
                .and(suppliers::team_id.eq(team_id)),
        )
        .select(SupplierRow::as_select())
        .load(conn)?;
    Ok(rows.into_iter().map(Supplier::from).collect())
}

pub fn list(conn: &mut PgConnection, team_id: Uuid, archived: bool) -> QueryResult<Vec<Supplier>> {
    let rows = suppliers::table
        .filter(suppliers::team_id.eq(team_id))
        .filter(suppliers::is_archived.eq(archived))
        .order(suppliers::name)
        .select(SupplierRow::as_select())
        .load(conn)?;
    Ok(rows.into_iter().map(Supplier::from).collect())
}

/// `None` lists archived and active suppliers.
pub fn list_summaries(
    conn: &mut PgConnection,
    team_id: Uuid,
    archived: Option<bool>,
) -> QueryResult<Vec<SupplierSummary>> {
    let mut query = suppliers::table
        .filter(suppliers::team_id.eq(team_id))
        .order(suppliers::name)
        .select(SummaryRow::as_select())
        .into_boxed();
    if let Some(archived) = archived {
        query = query.filter(suppliers::is_archived.eq(archived));
    }
    let rows = query.load(conn)?;
    Ok(rows.into_iter().map(SupplierSummary::from).collect())
}

pub fn archive_counts(conn: &mut PgConnection, team_id: Uuid) -> QueryResult<PartyArchiveCounts> {
    let (active, archived) = suppliers::table
        .filter(suppliers::team_id.eq(team_id))
        .select((
            count(suppliers::id).aggregate_filter(suppliers::is_archived.eq(false)),
            count(suppliers::id).aggregate_filter(suppliers::is_archived.eq(true)),
        ))
        .first(conn)?;
    Ok(PartyArchiveCounts { active, archived })
}

/// Names for a list of documents. Unknown IDs are absent.
pub fn names_by_ids(conn: &mut PgConnection, ids: &[Uuid]) -> QueryResult<HashMap<Uuid, String>> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows: Vec<(Uuid, String)> = suppliers::table
        .filter(suppliers::id.eq_any(ids))
        .select((suppliers::id, suppliers::name))
        .load(conn)?;
    Ok(rows.into_iter().collect())
}

/// The supplier's own code for a SKU.
pub fn supplier_code_for_sku(
    conn: &mut PgConnection,
    team_id: Uuid,
    supplier_id: Uuid,
    sku_id: Uuid,
) -> QueryResult<Option<String>> {
    let code: Option<Option<String>> = sku_supplier_prices::table
        .filter(sku_supplier_prices::team_id.eq(team_id))
        .filter(sku_supplier_prices::supplier_id.eq(supplier_id))
        .filter(sku_supplier_prices::sku_id.eq(sku_id))
        .select(sku_supplier_prices::supplier_sku)
        .first(conn)
        .optional()?;
    Ok(code.flatten())
}

pub fn insert(conn: &mut PgConnection, supplier: &Supplier) -> QueryResult<Supplier> {
    diesel::insert_into(suppliers::table)
        .values((
            suppliers::id.eq(supplier.id),
            suppliers::name.eq(&supplier.name),
            suppliers::default_currency.eq(&supplier.default_currency),
            suppliers::vat_number.eq(&supplier.vat_number),
            suppliers::address.eq(&supplier.address),
            suppliers::is_archived.eq(supplier.is_archived),
            suppliers::created_at.eq(supplier.created_at),
            suppliers::updated_at.eq(supplier.updated_at),
        ))
        .returning(SupplierRow::as_returning())
        .get_result(conn)
        .map(Supplier::from)
}

/// Writes the fields that differ from `before`, and no other. Call it only when one differs.
pub fn save(
    conn: &mut PgConnection,
    before: &Supplier,
    supplier: &Supplier,
    now: Timestamp,
) -> QueryResult<Supplier> {
    diesel::update(suppliers::table.find(supplier.id))
        .set((
            (before.name != supplier.name).then(|| suppliers::name.eq(&supplier.name)),
            (before.default_currency != supplier.default_currency)
                .then(|| suppliers::default_currency.eq(&supplier.default_currency)),
            (before.vat_number != supplier.vat_number)
                .then(|| suppliers::vat_number.eq(&supplier.vat_number)),
            (before.address != supplier.address).then(|| suppliers::address.eq(&supplier.address)),
            (before.is_archived != supplier.is_archived)
                .then(|| suppliers::is_archived.eq(supplier.is_archived)),
            suppliers::updated_at.eq(now),
        ))
        .returning(SupplierRow::as_returning())
        .get_result(conn)
        .map(Supplier::from)
}
