//! Statistics over dated, completed purchase orders.
use crate::domain::{
    purchase_orders::{ReceivedDates, ReceivedSkuLine, ReceivedSupplierOrder},
    time::UtcTimestamp,
};
use serde::Serialize;
use std::collections::HashMap;
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SupplierLeadTimeLine {
    pub supplier_id: Uuid,
    pub supplier_name: String,
    pub n: i64,
    pub median_days: f64,
    pub median_last_3_days: f64,
    pub median_water_days: Option<f64>,
    pub p90_days: Option<f64>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SupplierLeadTimesReport {
    pub lines: Vec<SupplierLeadTimeLine>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SkuLeadTimeLine {
    pub sku_id: Uuid,
    pub our_ref: String,
    pub name: String,
    pub manual_lead_time_days: Option<i64>,
    pub n: i64,
    pub median_days: f64,
    pub median_last_3_days: f64,
    pub median_water_days: Option<f64>,
    pub p90_days: Option<f64>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SkuLeadTimesReport {
    pub lines: Vec<SkuLeadTimeLine>,
}

struct LeadSample {
    received_at: UtcTimestamp,
    po_days: i64,
    water_days: Option<i64>,
}

impl From<ReceivedDates> for LeadSample {
    fn from(dates: ReceivedDates) -> Self {
        let received = dates.received_at.0.date_naive();
        Self {
            received_at: dates.received_at,
            po_days: (received - dates.ordered_at.0.date_naive()).num_days(),
            water_days: dates
                .on_water_at
                .map(|water| (received - water.0.date_naive()).num_days()),
        }
    }
}

struct Summary {
    n: i64,
    median: f64,
    last_three: f64,
    water_median: Option<f64>,
    p90: f64,
}

fn median(sorted: &[i64]) -> f64 {
    let mid = sorted.len() / 2;
    (sorted[(sorted.len() - 1) / 2] + sorted[mid]) as f64 / 2.0
}

fn summarize(mut samples: Vec<LeadSample>) -> Summary {
    samples.sort_by_key(|sample| std::cmp::Reverse(sample.received_at.0));
    let mut days: Vec<_> = samples.iter().map(|sample| sample.po_days).collect();
    let mut last_three: Vec<_> = days.iter().take(3).copied().collect();
    let mut water: Vec<_> = samples
        .iter()
        .filter_map(|sample| sample.water_days)
        .collect();
    days.sort_unstable();
    last_three.sort_unstable();
    water.sort_unstable();
    let position = (days.len() - 1) * 9;
    let lower = position / 10;
    let weight = position % 10;
    Summary {
        n: days.len() as i64,
        median: median(&days),
        last_three: median(&last_three),
        water_median: (!water.is_empty()).then(|| median(&water)),
        p90: (days[lower] * (10 - weight) as i64 + days[position.div_ceil(10)] * weight as i64)
            as f64
            / 10.0,
    }
}

pub fn supplier_report(orders: Vec<ReceivedSupplierOrder>) -> SupplierLeadTimesReport {
    let mut groups: HashMap<_, (_, Vec<_>)> = HashMap::new();
    for order in orders {
        let (_, samples) = groups
            .entry(order.supplier_id)
            .or_insert_with(|| (order.supplier_name, Vec::new()));
        samples.push(order.dates.into());
    }
    let mut lines: Vec<_> = groups
        .into_iter()
        .map(|(supplier_id, (supplier_name, samples))| {
            let summary = summarize(samples);
            SupplierLeadTimeLine {
                supplier_id,
                supplier_name,
                n: summary.n,
                median_days: summary.median,
                median_last_3_days: summary.last_three,
                median_water_days: summary.water_median,
                p90_days: Some(summary.p90),
            }
        })
        .collect();
    lines.sort_by_cached_key(|line| (line.supplier_name.to_lowercase(), line.supplier_id));
    SupplierLeadTimesReport { lines }
}

pub fn sku_report(receipts: Vec<ReceivedSkuLine>) -> SkuLeadTimesReport {
    let mut groups: HashMap<_, (_, _, _, Vec<_>)> = HashMap::new();
    for receipt in receipts {
        let (_, _, _, samples) = groups.entry(receipt.sku_id).or_insert_with(|| {
            (
                receipt.our_ref,
                receipt.name,
                receipt.lead_time_days,
                Vec::new(),
            )
        });
        samples.push(receipt.dates.into());
    }
    let mut lines: Vec<_> = groups
        .into_iter()
        .map(
            |(sku_id, (our_ref, name, manual_lead_time_days, samples))| {
                let summary = summarize(samples);
                SkuLeadTimeLine {
                    sku_id,
                    our_ref,
                    name,
                    manual_lead_time_days: manual_lead_time_days.map(i64::from),
                    n: summary.n,
                    median_days: summary.median,
                    median_last_3_days: summary.last_three,
                    median_water_days: summary.water_median,
                    p90_days: Some(summary.p90),
                }
            },
        )
        .collect();
    lines.sort_by(|a, b| (&a.our_ref, a.sku_id).cmp(&(&b.our_ref, b.sku_id)));
    SkuLeadTimesReport { lines }
}
