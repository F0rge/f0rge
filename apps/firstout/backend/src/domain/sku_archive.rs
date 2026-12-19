//! Archiving a SKU: what stands in the way and what the reviewer should know.

use serde::Serialize;
use serde_json::json;
use uuid::Uuid;

use super::{
    canonical_json::payload_hash,
    location_stock::SkuStock,
    quantity::quantity_text,
    sku_bom::{RecipeEdge, graph_problem},
    skus::Sku,
    time::UtcTimestamp,
};

/// A record that blocks the change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Dependency {
    pub id: Uuid,
    pub label: String,
}

/// What archiving or restoring a SKU would meet.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ArchiveImpact {
    /// Why it is refused.
    pub reason: Option<String>,
    /// For archiving only: what stays behind.
    pub warnings: Vec<String>,
    pub dependencies: Vec<Dependency>,
    /// Changes whenever the kits, stock or open documents of the SKU do.
    pub fingerprint: String,
}

/// Where a SKU is in stock or on order, also quantities of zero.
#[derive(Debug, Clone, Default)]
pub struct StockSnapshot {
    /// Row, location name, on hand.
    pub locations: Vec<(Uuid, String, rust_decimal::Decimal)>,
    /// Row, bin, on hand.
    pub bins: Vec<(Uuid, Uuid, rust_decimal::Decimal)>,
    pub on_order: Option<SkuStock>,
}

/// The kinds of document that keep a SKU in business, as `DocumentLine::kind` counts them.
pub const DOCUMENT_KINDS: [&str; 10] = [
    "quotes",
    "sales orders",
    "laybys",
    "purchase orders",
    "transfers",
    "deliveries",
    "stocktakes",
    "adjustments",
    "returns",
    "picks",
];

/// A line with the SKU on an open document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentLine {
    /// The index in `DOCUMENT_KINDS`.
    pub kind: usize,
    pub document_id: Uuid,
    /// The document header and mapped line columns, formatted as in the Python snapshot.
    pub state: Vec<String>,
}

/// Whether the shop may sell the SKU before there is stock.
pub fn has_active_offer(sku: &Sku, now: UtcTimestamp) -> bool {
    sku.made_to_order_offer_id.is_some()
        && sku
            .made_to_order_capacity
            .is_some_and(|capacity| capacity > 0)
        && sku
            .made_to_order_expires_at
            .is_some_and(|expiry| expiry > now)
}

/// What the rules below look at. `lines` are the recipes connected to the SKU, and `skus`
/// those SKUs.
pub(crate) struct Surroundings<'a> {
    pub lines: &'a [RecipeEdge],
    pub skus: &'a [Sku],
    pub stock: &'a StockSnapshot,
    pub documents: &'a [DocumentLine],
    pub now: UtcTimestamp,
    /// The shop takes an archived SKU down by itself.
    pub auto_publish: bool,
}

impl ArchiveImpact {
    /// Of archiving `sku`, or with `archive` false of restoring it.
    pub(crate) fn new(sku: &Sku, archive: bool, around: &Surroundings<'_>) -> Self {
        let mut impact = Self::default();
        let related = |is_related: &dyn Fn(&RecipeEdge) -> Option<Uuid>| {
            let ids: Vec<Uuid> = around.lines.iter().filter_map(is_related).collect();
            let mut found: Vec<&Sku> = around.skus.iter().filter(|s| ids.contains(&s.id)).collect();
            found.sort_by(|a, b| a.our_ref.cmp(&b.our_ref));
            found
        };
        let parents =
            related(&|line| (line.component_sku_id == sku.id).then_some(line.parent_sku_id));
        let components =
            related(&|line| (line.parent_sku_id == sku.id).then_some(line.component_sku_id));
        let named = |skus: Vec<&&Sku>| -> Vec<Dependency> {
            skus.into_iter()
                .map(|sku| Dependency {
                    id: sku.id,
                    label: format!("{} · {}", sku.our_ref, sku.name),
                })
                .collect()
        };
        if let Some(problem) = graph_problem(around.lines) {
            impact.reason = Some(problem.into());
        } else if archive {
            impact.dependencies = named(parents.iter().filter(|kit| !kit.is_archived).collect());
            let is_in_shop = sku.storefront_published && !around.auto_publish;
            if !impact.dependencies.is_empty() {
                impact.reason = Some(
                    "This component is used by active kits. \
                     Replace it in those recipes or archive the kits first"
                        .into(),
                );
            } else if is_in_shop || has_active_offer(sku, around.now) {
                impact.reason = Some(
                    "Withdraw this SKU from the online shop and \
                     end its active made-to-order offer before archiving"
                        .into(),
                );
            }
        } else {
            impact.dependencies =
                named(components.iter().filter(|part| part.is_archived).collect());
            if !impact.dependencies.is_empty() {
                impact.reason =
                    Some("Restore the archived components before restoring this kit".into());
            }
        }
        if archive {
            impact.warnings = stock_warnings(around.stock);
            impact.warnings.extend(document_warnings(around.documents));
        }
        let mut nodes = [vec![sku], parents, components].concat();
        nodes.sort_by_key(|node| node.id);
        nodes.dedup_by_key(|node| node.id);
        impact.fingerprint = fingerprint(&nodes, around);
        impact
    }
}

fn stock_warnings(stock: &StockSnapshot) -> Vec<String> {
    let locations = stock.locations.iter().filter(|(_, _, qty)| !qty.is_zero());
    let locations = locations.map(|(_, name, qty)| {
        format!(
            "Recorded stock: {} at {name}. \
             This stays in Stock and reports; archiving does not write it off.",
            quantity_text(*qty)
        )
    });
    let on_order = stock.on_order.iter().filter(|row| !row.on_order.is_zero());
    let on_order = on_order.map(|row| {
        format!(
            "Recorded on-order quantity: {}. Existing receipts remain possible.",
            quantity_text(row.on_order)
        )
    });
    locations.chain(on_order).collect()
}

fn document_warnings(lines: &[DocumentLine]) -> Vec<String> {
    let count = |kind: usize| {
        let mut ids: Vec<Uuid> = lines
            .iter()
            .filter(|line| line.kind == kind)
            .map(|line| line.document_id)
            .collect();
        ids.sort_unstable();
        ids.dedup();
        ids.len()
    };
    let kinds = DOCUMENT_KINDS.iter().enumerate();
    kinds
        .map(|(kind, title)| (count(kind), title))
        .filter(|(count, _)| *count > 0)
        .map(|(count, title)| {
            format!(
                "{count} open {title}: existing quantities can still be completed or cancelled; \
                 new quantities require restoring the SKU."
            )
        })
        .collect()
}

fn fingerprint(nodes: &[&Sku], around: &Surroundings<'_>) -> String {
    let nodes: Vec<_> = nodes
        .iter()
        .map(|sku| {
            json!([
                sku.id,
                sku.is_archived,
                sku.updated_at.python_text(),
                sku.storefront_published,
                has_active_offer(sku, around.now),
            ])
        })
        .collect();
    let mut edges: Vec<[String; 4]> = around
        .lines
        .iter()
        .map(|line| {
            [
                line.id.to_string(),
                line.parent_sku_id.to_string(),
                line.component_sku_id.to_string(),
                line.qty.text(),
            ]
        })
        .collect();
    edges.sort();
    let StockSnapshot {
        locations,
        bins,
        on_order,
    } = around.stock;
    let locations: Vec<_> = locations
        .iter()
        .map(|(id, name, qty)| json!([id, name, quantity_text(*qty)]))
        .collect();
    let bins: Vec<_> = bins
        .iter()
        .map(|(id, bin_id, qty)| json!([id, bin_id, quantity_text(*qty)]))
        .collect();
    let on_order: Vec<_> = on_order
        .iter()
        .map(|row| json!([row.id, quantity_text(row.on_order)]))
        .collect();
    let documents: serde_json::Map<String, serde_json::Value> = DOCUMENT_KINDS
        .iter()
        .enumerate()
        .map(|(kind, title)| {
            let rows = around
                .documents
                .iter()
                .filter(|line| line.kind == kind)
                .map(|line| &line.state)
                .collect::<Vec<_>>();
            ((*title).to_owned(), json!(rows))
        })
        .collect();
    payload_hash(&json!({
        "graph_nodes": nodes,
        "graph_edges": edges,
        "stock": {"locations": locations, "bins": bins, "on_order": on_order},
        "documents": documents,
    }))
}
