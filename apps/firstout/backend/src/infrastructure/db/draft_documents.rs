//! Draft `quotes` and `sales_orders` of one customer, read and repriced the same way.

use std::collections::HashMap;

use diesel::prelude::*;
use rust_decimal::Decimal;
use uuid::Uuid;

use super::schema::{quote_lines, quotes, sales_order_lines, sales_orders};
use crate::domain::{
    draft_documents::{DraftDocument, DraftLine},
    time::Timestamp,
};

/// `QuoteStatus.DRAFT` and `SalesOrderStatus.DRAFT`.
const DRAFT: &str = "draft";

type DocumentRow = (Uuid, Decimal, Decimal, Decimal, Decimal, bool);
type LineRow = (
    Uuid,
    (Uuid, Uuid, i32, Decimal, Option<Decimal>, Option<String>),
);

fn with_lines(documents: Vec<DocumentRow>, lines: Vec<LineRow>) -> Vec<DraftDocument> {
    let mut by_document: HashMap<Uuid, Vec<DraftLine>> = HashMap::new();
    for (document_id, (id, sku_id, quantity, unit_ex_vat, discount_percent, price_warning)) in lines
    {
        by_document.entry(document_id).or_default().push(DraftLine {
            id,
            sku_id,
            quantity,
            unit_ex_vat,
            discount_percent,
            price_warning,
        });
    }
    documents
        .into_iter()
        .map(
            |(id, subtotal_ex_vat, vat_amount, total_inc_vat, vat_rate, prices_include_vat)| {
                DraftDocument {
                    lines: by_document.remove(&id).unwrap_or_default(),
                    id,
                    subtotal_ex_vat,
                    vat_amount,
                    total_inc_vat,
                    vat_rate,
                    prices_include_vat,
                }
            },
        )
        .collect()
}

/// The same four functions for both kinds of document.
macro_rules! drafts {
    ($module:ident, $documents:ident, $lines:ident, $document_id:ident) => {
        pub mod $module {
            use super::*;

            pub fn count(conn: &mut PgConnection, customer_id: Uuid) -> QueryResult<i64> {
                $documents::table
                    .filter($documents::customer_id.eq(customer_id))
                    .filter($documents::status.eq(DRAFT))
                    .count()
                    .get_result(conn)
            }

            pub fn list(
                conn: &mut PgConnection,
                customer_id: Uuid,
            ) -> QueryResult<Vec<DraftDocument>> {
                let documents: Vec<DocumentRow> = $documents::table
                    .filter($documents::customer_id.eq(customer_id))
                    .filter($documents::status.eq(DRAFT))
                    .select((
                        $documents::id,
                        $documents::subtotal_ex_vat,
                        $documents::vat_amount,
                        $documents::total_inc_vat,
                        $documents::vat_rate,
                        $documents::prices_include_vat,
                    ))
                    .load(conn)?;
                let ids: Vec<Uuid> = documents.iter().map(|document| document.0).collect();
                let lines: Vec<LineRow> = $lines::table
                    .filter($lines::$document_id.eq_any(ids))
                    .select((
                        $lines::$document_id,
                        (
                            $lines::id,
                            $lines::sku_id,
                            $lines::qty,
                            $lines::unit_ex_vat,
                            $lines::discount_percent.nullable(),
                            $lines::price_warning,
                        ),
                    ))
                    .load(conn)?;
                Ok(with_lines(documents, lines))
            }

            pub fn save_line(
                conn: &mut PgConnection,
                before: &DraftLine,
                line: &DraftLine,
                now: Timestamp,
            ) -> QueryResult<()> {
                diesel::update($lines::table.find(line.id))
                    .set((
                        (before.unit_ex_vat != line.unit_ex_vat)
                            .then(|| $lines::unit_ex_vat.eq(line.unit_ex_vat)),
                        (before.price_warning != line.price_warning)
                            .then(|| $lines::price_warning.eq(&line.price_warning)),
                        $lines::updated_at.eq(now),
                    ))
                    .execute(conn)?;
                Ok(())
            }

            pub fn save_totals(
                conn: &mut PgConnection,
                before: &DraftDocument,
                document: &DraftDocument,
                now: Timestamp,
            ) -> QueryResult<()> {
                diesel::update($documents::table.find(document.id))
                    .set((
                        (before.subtotal_ex_vat != document.subtotal_ex_vat)
                            .then(|| $documents::subtotal_ex_vat.eq(document.subtotal_ex_vat)),
                        (before.vat_amount != document.vat_amount)
                            .then(|| $documents::vat_amount.eq(document.vat_amount)),
                        (before.total_inc_vat != document.total_inc_vat)
                            .then(|| $documents::total_inc_vat.eq(document.total_inc_vat)),
                        (before.prices_include_vat != document.prices_include_vat).then(|| {
                            $documents::prices_include_vat.eq(document.prices_include_vat)
                        }),
                        $documents::updated_at.eq(now),
                    ))
                    .execute(conn)?;
                Ok(())
            }
        }
    };
}

drafts!(quote_drafts, quotes, quote_lines, quote_id);
drafts!(
    order_drafts,
    sales_orders,
    sales_order_lines,
    sales_order_id
);

pub fn quote_exists(conn: &mut PgConnection, id: Uuid) -> QueryResult<bool> {
    diesel::select(diesel::dsl::exists(quotes::table.find(id))).get_result(conn)
}
