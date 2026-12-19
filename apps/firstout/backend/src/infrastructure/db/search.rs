use diesel::prelude::*;
use uuid::Uuid;

use super::{
    rows::row,
    schema::{customers, purchase_orders, skus, suppliers, tax_invoices},
    skus::{SkuRow, filtered},
};
use crate::domain::{
    search::{InvoiceSearchHit, PurchaseOrderSearchHit},
    skus::{Sku, SkuFilter},
};

const MAX_RESULTS: i64 = 20;

row! {
    struct PurchaseOrderHit in purchase_orders for PurchaseOrderSearchHit {
        id: Uuid,
        po_number: String,
        status: String,
        #[diesel(select_expression = suppliers::name)]
        #[diesel(select_expression_type = suppliers::name)]
        supplier_name: String,
    }
}

row! {
    struct InvoiceHit in tax_invoices for InvoiceSearchHit {
        id: Uuid,
        invoice_number: String,
        #[diesel(select_expression = customers::name)]
        #[diesel(select_expression_type = customers::name)]
        customer_name: String,
    }
}

pub fn purchase_orders(
    conn: &mut PgConnection,
    team: Uuid,
    pattern: &str,
) -> QueryResult<Vec<PurchaseOrderSearchHit>> {
    purchase_orders::table
        .inner_join(suppliers::table.on(suppliers::id.eq(purchase_orders::supplier_id)))
        .filter(purchase_orders::team_id.eq(team))
        .filter(suppliers::team_id.eq(team))
        .filter(purchase_orders::po_number.ilike(pattern))
        .order(purchase_orders::po_number)
        .limit(MAX_RESULTS)
        .select(PurchaseOrderHit::as_select())
        .load(conn)
        .map(|rows| rows.into_iter().map(Into::into).collect())
}

pub fn invoices(
    conn: &mut PgConnection,
    team: Uuid,
    pattern: &str,
) -> QueryResult<Vec<InvoiceSearchHit>> {
    tax_invoices::table
        .inner_join(customers::table.on(customers::id.eq(tax_invoices::customer_id)))
        .filter(tax_invoices::team_id.eq(team))
        .filter(customers::team_id.eq(team))
        .filter(tax_invoices::invoice_number.ilike(pattern))
        .order(tax_invoices::invoice_number)
        .limit(MAX_RESULTS)
        .select(InvoiceHit::as_select())
        .load(conn)
        .map(|rows| rows.into_iter().map(Into::into).collect())
}

pub fn skus(conn: &mut PgConnection, team: Uuid, filter: &SkuFilter) -> QueryResult<Vec<Sku>> {
    filtered(team, filter)
        .order(skus::our_ref)
        .limit(MAX_RESULTS)
        .select(SkuRow::as_select())
        .load(conn)
        .map(|rows| rows.into_iter().map(Into::into).collect())
}
