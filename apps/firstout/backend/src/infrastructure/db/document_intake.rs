//! The active catalogue and suppliers used by the document matcher.

use diesel::prelude::*;

use super::schema::{sku_supplier_prices as p, skus as s, suppliers as supp};
use crate::domain::document_intake::{PriceRecord, SkuRecord, SupplierRecord};

pub fn suppliers(conn: &mut PgConnection) -> QueryResult<Vec<SupplierRecord>> {
    supp::table
        .filter(supp::is_archived.eq(false))
        .order(supp::name)
        .select((supp::id, supp::name, supp::vat_number, supp::address))
        .load(conn)
        .map(|rows| {
            rows.into_iter()
                .map(|(id, name, vat_number, address)| SupplierRecord {
                    id,
                    name,
                    vat_number,
                    address,
                })
                .collect()
        })
}

pub fn skus(conn: &mut PgConnection) -> QueryResult<Vec<SkuRecord>> {
    s::table
        .filter(s::is_archived.eq(false))
        .order((s::our_ref, s::id))
        .select((
            s::id,
            s::our_ref,
            s::our_barcode,
            s::name,
            s::design,
            s::fabric,
            s::supplier_ref,
        ))
        .load(conn)
        .map(|rows| {
            rows.into_iter()
                .map(
                    |(id, our_ref, our_barcode, name, design, fabric, supplier_ref)| SkuRecord {
                        id,
                        our_ref,
                        our_barcode,
                        name,
                        design,
                        fabric,
                        supplier_ref,
                    },
                )
                .collect()
        })
}

pub fn prices(conn: &mut PgConnection) -> QueryResult<Vec<PriceRecord>> {
    p::table
        .select((p::sku_id, p::supplier_id, p::supplier_sku))
        .load(conn)
        .map(|rows| {
            rows.into_iter()
                .map(|(sku_id, supplier_id, supplier_sku)| PriceRecord {
                    sku_id,
                    supplier_id,
                    supplier_sku,
                })
                .collect()
        })
}
