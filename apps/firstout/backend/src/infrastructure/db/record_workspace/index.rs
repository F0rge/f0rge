//! Low-cost candidate rows. Only the requested, registered fields are selected.

use std::{
    collections::{BTreeMap, HashMap},
    fmt::Write,
};

use chrono::NaiveDate;
use diesel::{
    PgConnection, QueryResult, QueryableByName, RunQueryDsl, sql_query,
    sql_types::{Array, Bool, Date, Jsonb, Nullable, Text, Uuid as SqlUuid},
};
use serde_json::Value;
use uuid::Uuid;

use crate::domain::record_workspace::{FieldKind, Fields, LABEL_FIELDS, WorkspaceResource};
use WorkspaceResource::*;

pub(super) fn table(resource: WorkspaceResource) -> &'static str {
    match resource {
        Skus => "skus",
        Customers => "customers",
        Suppliers => "suppliers",
        PriceLists => "price_lists",
        Locations => "locations",
        Users => "users",
        Roles => "roles",
        Accounts => "accounts",
        RepeatingInvoices => "repeating_invoices",
        Proformas => "proformas",
        Quotes => "quotes",
        Payments => "payments",
        Bills => "bills",
        Invoices => "tax_invoices",
        Transfers => "transfers",
        Picks => "picks",
        Deliveries => "deliveries",
        InboundOrders | PurchaseOrders => "purchase_orders",
        SalesOrders => "sales_orders",
        Laybys => "laybys",
        Returns => "stock_returns",
        CreditNotes => "credit_notes",
        Journals => "journal_entries",
        AuditEvents => "books_events",
        StockByBin => "bin_stock",
        SalesHistory => "invoice_lines",
        PurchaseHistory => "bill_lines",
        SupplierPrices => "sku_supplier_prices",
    }
}

pub struct IndexContext {
    pub team: Uuid,
    pub today: NaiveDate,
    pub show_cost: bool,
}

#[derive(QueryableByName)]
struct IndexRow {
    #[diesel(sql_type = SqlUuid)]
    id: Uuid,
    #[diesel(sql_type = Jsonb)]
    fields: Value,
}

pub fn indexed(
    conn: &mut PgConnection,
    context: &IndexContext,
    resource: WorkspaceResource,
    requested: &std::collections::BTreeSet<&str>,
    ids: Option<&[Uuid]>,
) -> QueryResult<Vec<(Uuid, Fields)>> {
    if ids.is_some_and(<[Uuid]>::is_empty) {
        return Ok(Vec::new());
    }
    let definition = resource.definition();
    let mut fields: BTreeMap<_, _> = definition
        .fields()
        .filter(|(name, _)| requested.contains(name))
        .collect();
    for field in LABEL_FIELDS
        .iter()
        .copied()
        .filter(|name| requested.contains(name) && label_column(resource, name))
    {
        fields.entry(field).or_insert(FieldKind::Text);
    }
    fields
        .entry(definition.archive_field)
        .or_insert(FieldKind::Boolean);
    if resource == Picks && fields.contains_key("item_label") {
        for field in ["number", "kit_sku_our_ref", "kit_sku_name"] {
            fields.entry(field).or_insert(FieldKind::Text);
        }
    }
    if resource == Invoices
        && (fields.contains_key("vat_amount") || fields.contains_key("total_inc_vat"))
    {
        fields.insert("is_archive", FieldKind::Boolean);
    }
    if resource == Picks && fields.contains_key("is_closed") {
        fields.entry("status").or_insert(FieldKind::Text);
    }
    // Both names and expressions here are owned by the registry. Caller input only
    // determines whether a known expression is included. All data is bound.
    let mut query = String::from("SELECT r.id, jsonb_build_object(");
    let mut separator = "";
    for (field, kind) in fields {
        let cast = if kind == FieldKind::Number {
            "::text"
        } else {
            ""
        };
        match column(resource, field) {
            Column::Derived => (),
            Column::Sql(expr) => {
                let _ = write!(query, "{separator}'{field}', ({expr}){cast}");
                separator = ", ";
            }
            Column::Direct => {
                let _ = write!(query, "{separator}'{field}', r.{field}{cast}");
                separator = ", ";
            }
        }
    }
    let _ = write!(
        query,
        ") AS fields FROM {} r {}",
        table(resource),
        joins(resource)
    );
    query.push_str(if resource == Users {
        " WHERE m.team_id = $1 AND r.role <> 'system'"
    } else {
        " WHERE r.team_id = $1"
    });
    query.push_str(" AND ($2::uuid[] IS NULL OR r.id = ANY($2)) AND $3::date IS NOT NULL AND $4::boolean IS NOT NULL");
    query.push_str(match resource {
        InboundOrders => " AND r.status IN ('on_water', 'landed', 'received') AND NOT r.is_archive",
        Bills => " AND NOT r.is_archive",
        Journals => " AND ($4 OR r.document_type = 'bill' OR NOT EXISTS (
            SELECT 1 FROM journal_lines jl JOIN accounts a ON a.id = jl.account_id AND a.team_id = $1
            WHERE jl.entry_id = r.id AND jl.team_id = $1 AND a.code = '1300'
        ))",
        _ => "",
    });
    let rows = sql_query(query)
        .bind::<SqlUuid, _>(context.team)
        .bind::<Nullable<Array<SqlUuid>>, _>(ids)
        .bind::<Date, _>(context.today)
        .bind::<Bool, _>(context.show_cost)
        .load::<IndexRow>(conn)?;
    Ok(rows
        .into_iter()
        .map(|row| match row.fields {
            Value::Object(fields) => (row.id, fields),
            _ => (row.id, Fields::new()),
        })
        .collect())
}

fn label_column(resource: WorkspaceResource, field: &str) -> bool {
    match resource {
        Proformas | Invoices => field == "invoice_number",
        Skus | Customers | Suppliers | PriceLists | Locations | Roles | Accounts
        | RepeatingInvoices => field == "name",
        Users => matches!(field, "display_name" | "email"),
        Quotes => field == "quote_number",
        Bills => field == "bill_number",
        Transfers => field == "transfer_number",
        Picks => field == "number",
        Deliveries => matches!(field, "delivery_number" | "invoice_number"),
        InboundOrders | PurchaseOrders => field == "po_number",
        SalesOrders => field == "so_number",
        Laybys => field == "layby_number",
        Returns => matches!(field, "return_number" | "invoice_number"),
        CreditNotes => matches!(field, "credit_note_number" | "invoice_number"),
        Journals => field == "journal_number",
        _ => false,
    }
}

enum Column {
    Direct,
    Derived,
    Sql(&'static str),
}

fn column(resource: WorkspaceResource, field: &str) -> Column {
    let expression = match (resource, field) {
        (_, "") | (Users | Roles, "created_at" | "updated_at")
        | (Skus, "on_hand" | "held" | "on_order" | "stocked_at" | "available" | "below_reorder_min")
        | (Picks, "is_closed" | "item_label") => return Column::Derived,
        (Users, "role") => "CASE WHEN m.is_legacy_home THEN r.role ELSE m.role END",
        (Users, "is_disabled") => "(r.is_disabled OR m.is_disabled)",
        (Roles, "permissions") => "COALESCE((SELECT jsonb_agg(p.key ORDER BY p.key COLLATE \"C\") FROM role_permissions p WHERE p.team_id = $1 AND p.role_id = r.id), '[]'::jsonb)",
        (Accounts, "balance_zar") => "COALESCE((SELECT sum(jl.debit_zar - jl.credit_zar) FROM journal_lines jl JOIN journal_entries j ON j.id = jl.entry_id AND j.team_id = $1 WHERE jl.team_id = $1 AND jl.account_id = r.id AND j.status <> 'draft'), 0)",
        (Skus, "subcategory") => "sub.name",
        (Skus, "main_material") => "mat.name",
        (Skus, "material_family") => "mat.family",
        (Skus, "preferred_supplier_name") => "s.name",
        (Skus, "is_kit") => "EXISTS (SELECT 1 FROM sku_bom_lines b WHERE b.parent_sku_id = r.id AND b.team_id = $1)",
        (Skus, "material") => "to_jsonb(array_remove(ARRAY[mat.name], NULL) || ARRAY(
            SELECT om.name FROM sku_materials sm JOIN materials om ON om.id = sm.material_id AND om.team_id = $1
            WHERE sm.sku_id = r.id AND sm.team_id = $1 ORDER BY sm.position
        ))",
        (Skus, "retail_inc_vat") => "r.retail_ex_vat",
        (Customers, "open_invoices_zar") => "COALESCE(inv.open_total, 0)",
        (Customers, "overdue_invoices_zar") => "COALESCE(inv.overdue_total, 0)",
        (Customers, "last_purchase_date") => "inv.last_purchase_date",
        (Customers, "active_laybys_zar") => "COALESCE((SELECT sum(l.total_inc_vat - l.amount_paid) FROM laybys l WHERE l.team_id = $1 AND l.customer_id = r.id AND l.status IN ('open', 'ready')), 0)",
        (RepeatingInvoices | Quotes | Invoices | Picks | SalesOrders | Laybys, "customer_name") => "c.name",
        (Proformas | Bills | PurchaseOrders | InboundOrders, "supplier_name") => "s.name",
        (Quotes | Invoices, "sales_staff_name") => "sp.name",
        (Quotes, "is_converted") => "r.status IN ('converted', 'accepted')",
        (Quotes, "state") => "CASE WHEN r.status IN ('draft', 'sent', 'expired') THEN
            CASE WHEN r.status = 'expired' OR r.valid_until < $3 THEN 'expired' ELSE 'open' END ELSE r.status END",
        (Quotes, "issue_date") => "(r.created_at AT TIME ZONE 'UTC' AT TIME ZONE 'Africa/Johannesburg')::date",
        (Quotes, "item_count") => "COALESCE((SELECT sum(l.qty) FROM quote_lines l WHERE l.team_id = $1 AND l.quote_id = r.id), 0)",
        (Payments, "party_name") => "COALESCE(c.name, s.name)",
        (Payments, "document_number") => "CASE WHEN r.invoice_id IS NOT NULL THEN i.invoice_number
            WHEN b.is_archive AND b.supplier_ref <> '' THEN b.supplier_ref ELSE b.bill_number END",
        (Payments, "is_voided") => "r.voided_at IS NOT NULL",
        (Payments, "amount_on_account") => "CASE WHEN r.customer_id IS NOT NULL AND r.voided_at IS NULL THEN r.amount -
            COALESCE((SELECT sum(a.amount) FROM payment_allocations a WHERE a.team_id = $1 AND a.payment_id = r.id AND a.reversed_at IS NULL), 0) ELSE 0 END",
        (Bills | Invoices, "is_archived") => "r.archived_at IS NOT NULL",
        (Bills, "status") => "CASE WHEN r.is_archive THEN 'unknown' WHEN r.voided_at IS NOT NULL THEN 'void'
            WHEN r.approval_status <> 'approved' THEN r.approval_status WHEN r.payment_status = 'paid' THEN 'paid'
            WHEN r.due_date < $3 THEN 'overdue' ELSE r.payment_status END",
        (Bills, "balance_zar") => "CASE WHEN r.voided_at IS NOT NULL THEN 0 ELSE r.amount_zar - r.amount_paid_zar END",
        (Bills, "attachment_count") => BILL_FILES,
        (Invoices, "status") => "CASE WHEN r.is_archive THEN 'unknown'
            WHEN round(r.amount_credited, 2) > 0 AND round(r.amount_credited, 2) >= round(r.total_inc_vat, 2) THEN 'credited'
            WHEN r.payment_status = 'paid' THEN 'paid' WHEN r.due_date < $3 THEN 'overdue'
            WHEN r.payment_status = 'partially_paid' THEN 'partially_paid'
            WHEN r.on_account THEN 'on_statement' ELSE 'unpaid' END",
        (Invoices, "source") => "CASE WHEN r.is_archive THEN 'imported' ELSE r.source END",
        (Invoices, "balance") => "round(r.total_inc_vat - r.amount_paid - r.amount_credited, 2)",
        (Transfers, "from_location_name") => "origin.name",
        (Transfers, "to_location_name") => "dest.name",
        (Transfers, "line_count") => "COALESCE((SELECT count(*) FROM transfer_lines l WHERE l.team_id = $1 AND l.transfer_id = r.id), 0)",
        (Transfers, "total_qty") => "COALESCE((SELECT sum(l.qty_dispatched) FROM transfer_lines l WHERE l.team_id = $1 AND l.transfer_id = r.id), 0)",
        (Transfers, "is_closed") => "r.status IN ('received', 'cancelled')",
        (Picks, "kit_sku_our_ref") => "s.our_ref",
        (Picks, "kit_sku_name") => "s.name",
        (Deliveries, "source_number") => "COALESCE(i.invoice_number, l.layby_number, so.so_number)",
        (Deliveries, "customer_name") => "COALESCE(ic.name, lc.name, sc.name)",
        (Deliveries | SalesOrders | Laybys | Returns, "location_name") => "loc.name",
        (Deliveries | Returns | CreditNotes, "invoice_number") => "i.invoice_number",
        (Deliveries, "is_closed") => "r.status IN ('delivered', 'cancelled')",
        (PurchaseOrders | InboundOrders, "line_count") => "COALESCE((SELECT count(*) FROM po_lines l WHERE l.team_id = $1 AND l.po_id = r.id), 0)",
        (PurchaseOrders | InboundOrders, "needs_sku_count") => "COALESCE((SELECT count(*) FROM po_lines l WHERE l.team_id = $1 AND l.po_id = r.id AND l.sku_id IS NULL), 0)",
        (InboundOrders, "is_received") => "r.status = 'received'",
        (SalesOrders | Laybys, "balance") => "r.total_inc_vat - r.amount_paid",
        (Journals, "debit_total_zar") => "COALESCE((SELECT sum(l.debit_zar) FROM journal_lines l WHERE l.team_id = $1 AND l.entry_id = r.id), 0)",
        (Journals, "credit_total_zar") => "COALESCE((SELECT sum(l.credit_zar) FROM journal_lines l WHERE l.team_id = $1 AND l.entry_id = r.id), 0)",
        _ => return Column::Direct,
    };
    Column::Sql(expression)
}

const BILL_FILES: &str = "(SELECT count(*) FROM bill_attachments a WHERE a.team_id = $1 AND a.bill_id = r.id)
    + CASE WHEN btrim(r.pdf_storage_key, U&'\\0009\\000a\\000b\\000c\\000d\\001c\\001d\\001e\\001f \\0085\\00a0\\1680\\2000\\2001\\2002\\2003\\2004\\2005\\2006\\2007\\2008\\2009\\200a\\2028\\2029\\202f\\205f\\3000') <> ''
      AND NOT EXISTS (SELECT 1 FROM bill_attachments a WHERE a.team_id = $1 AND a.bill_id = r.id
        AND a.storage_key = btrim(r.pdf_storage_key, U&'\\0009\\000a\\000b\\000c\\000d\\001c\\001d\\001e\\001f \\0085\\00a0\\1680\\2000\\2001\\2002\\2003\\2004\\2005\\2006\\2007\\2008\\2009\\200a\\2028\\2029\\202f\\205f\\3000'))
      THEN 1 ELSE 0 END";

fn joins(resource: WorkspaceResource) -> &'static str {
    match resource {
        Users => "JOIN memberships m ON m.user_id = r.id AND m.team_id = $1",
        Skus => "LEFT JOIN sku_categories sub ON sub.id = r.subcategory_id AND sub.team_id = $1
            LEFT JOIN materials mat ON mat.id = r.main_material_id AND mat.team_id = $1
            LEFT JOIN suppliers s ON s.id = r.preferred_supplier_id AND s.team_id = $1",
        Customers => "LEFT JOIN (
          SELECT i.customer_id, sum(round(i.total_inc_vat - i.amount_paid - i.amount_credited, 2)) FILTER (WHERE NOT i.is_archive AND round(i.total_inc_vat - i.amount_paid - i.amount_credited, 2) > 0) AS open_total,
                 sum(round(i.total_inc_vat - i.amount_paid - i.amount_credited, 2)) FILTER (WHERE NOT i.is_archive AND round(i.total_inc_vat - i.amount_paid - i.amount_credited, 2) > 0 AND COALESCE(i.due_date, i.issue_date + 30) < $3) AS overdue_total,
                 max(i.issue_date) AS last_purchase_date
          FROM tax_invoices i WHERE i.team_id = $1 GROUP BY i.customer_id
        ) inv ON inv.customer_id = r.id",
        RepeatingInvoices => "LEFT JOIN customers c ON c.id = r.customer_id AND c.team_id = $1",
        Quotes | Invoices => "LEFT JOIN customers c ON c.id = r.customer_id AND c.team_id = $1
            LEFT JOIN sales_staff sp ON sp.id = r.sales_staff_id AND sp.team_id = $1",
        Proformas | Bills | PurchaseOrders | InboundOrders => "LEFT JOIN suppliers s ON s.id = r.supplier_id AND s.team_id = $1",
        Payments => "LEFT JOIN tax_invoices i ON i.id = r.invoice_id AND i.team_id = $1
            LEFT JOIN bills b ON b.id = r.bill_id AND b.team_id = $1
            LEFT JOIN customers c ON c.id = COALESCE(r.customer_id, i.customer_id) AND c.team_id = $1
            LEFT JOIN suppliers s ON s.id = COALESCE(r.supplier_id, b.supplier_id) AND s.team_id = $1",
        Transfers => "LEFT JOIN locations origin ON origin.id = r.from_location_id AND origin.team_id = $1
            LEFT JOIN locations dest ON dest.id = r.to_location_id AND dest.team_id = $1",
        Picks => "LEFT JOIN skus s ON s.id = r.kit_sku_id AND s.team_id = $1
            LEFT JOIN customers c ON c.id = r.customer_id AND c.team_id = $1",
        Deliveries => "LEFT JOIN tax_invoices i ON i.id = r.invoice_id AND i.team_id = $1
            LEFT JOIN laybys l ON l.id = r.layby_id AND l.team_id = $1
            LEFT JOIN sales_orders so ON so.id = r.sales_order_id AND so.team_id = $1
            LEFT JOIN customers ic ON ic.id = i.customer_id AND ic.team_id = $1
            LEFT JOIN customers lc ON lc.id = l.customer_id AND lc.team_id = $1
            LEFT JOIN customers sc ON sc.id = so.customer_id AND sc.team_id = $1
            LEFT JOIN locations loc ON loc.id = r.location_id AND loc.team_id = $1",
        SalesOrders | Laybys => "LEFT JOIN locations loc ON loc.id = r.location_id AND loc.team_id = $1
            LEFT JOIN customers c ON c.id = r.customer_id AND c.team_id = $1",
        Returns => "LEFT JOIN tax_invoices i ON i.id = r.invoice_id AND i.team_id = $1
            LEFT JOIN locations loc ON loc.id = r.location_id AND loc.team_id = $1",
        CreditNotes => "LEFT JOIN tax_invoices i ON i.id = r.invoice_id AND i.team_id = $1",
        _ => "",
    }
}

#[derive(QueryableByName)]
struct PickLine {
    #[diesel(sql_type = SqlUuid)]
    id: Uuid,
    #[diesel(sql_type = Text)]
    reference: String,
    #[diesel(sql_type = Text)]
    name: String,
}

pub fn pick_lines(
    conn: &mut PgConnection,
    team: Uuid,
) -> QueryResult<HashMap<Uuid, Vec<(String, String)>>> {
    let mut found = HashMap::<_, Vec<_>>::new();
    for row in sql_query(
        "SELECT l.pick_id AS id, s.our_ref AS reference, s.name
        FROM pick_lines l JOIN skus s ON s.id = l.sku_id AND s.team_id = $1
        WHERE l.team_id = $1",
    )
    .bind::<SqlUuid, _>(team)
    .load::<PickLine>(conn)?
    {
        found
            .entry(row.id)
            .or_default()
            .push((row.reference, row.name));
    }
    Ok(found)
}

pub fn simple_responses(
    conn: &mut PgConnection,
    context: &IndexContext,
    resource: WorkspaceResource,
    ids: &[Uuid],
) -> QueryResult<Vec<(Uuid, Fields)>> {
    let fields = match resource {
        Locations => "r.name, r.type, r.is_archived, r.archived_at, r.created_at, r.updated_at",
        Roles => {
            "r.name, r.slug, r.is_system, r.is_owner_preset,
            COALESCE((SELECT jsonb_agg(p.key ORDER BY p.key COLLATE \"C\") FROM role_permissions p
                WHERE p.team_id = $1 AND p.role_id = r.id), '[]'::jsonb) AS permissions"
        }
        Accounts => {
            "r.code, r.name, r.type, r.tax_treatment, r.is_bank, r.is_system, r.is_archived,
            r.created_at, r.updated_at, COALESCE((
                SELECT sum(jl.debit_zar - jl.credit_zar) FROM journal_lines jl
                JOIN journal_entries j ON j.id = jl.entry_id AND j.team_id = $1
                WHERE jl.team_id = $1 AND jl.account_id = r.id AND j.status <> 'draft'
            ), 0)::text AS balance_zar"
        }
        _ => return Ok(Vec::new()),
    };
    let sql = format!(
        "SELECT p.id, to_jsonb(p) AS fields FROM (
        SELECT r.id, {fields} FROM {} r WHERE r.team_id = $1 AND r.id = ANY($2)
    ) p",
        table(resource)
    );
    let rows = sql_query(sql)
        .bind::<SqlUuid, _>(context.team)
        .bind::<Array<SqlUuid>, _>(ids)
        .load::<IndexRow>(conn)?;
    Ok(rows
        .into_iter()
        .map(|row| match row.fields {
            Value::Object(fields) => (row.id, fields),
            _ => (row.id, Fields::new()),
        })
        .collect())
}
