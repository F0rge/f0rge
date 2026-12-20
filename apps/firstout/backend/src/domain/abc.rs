//! SKU and category contribution to invoiced sales.
use crate::domain::{
    error::{Error, Result},
    money::{in_context, wide_decimal},
};
use bigdecimal::{BigDecimal, RoundingMode, ToPrimitive};
use chrono::{Months, NaiveDate};
use rust_decimal::Decimal;
use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SkuCriticalityLine {
    pub sku_id: Uuid,
    pub our_ref: String,
    pub name: String,
    pub category: Option<String>,
    pub qty: i64,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub value_zar: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub share_pct: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub cumulative_pct: Decimal,
    pub abc_class: String,
    pub hits_50pct_band: bool,
    pub is_a: bool,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SkuCriticalityCategoryLine {
    pub category: String,
    pub qty: i64,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub value_zar: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub share_pct: Decimal,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub cumulative_pct: Decimal,
    pub abc_class: String,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SkuCriticalityReport {
    pub from_date: NaiveDate,
    pub to_date: NaiveDate,
    pub sku_count_for_50pct: i64,
    pub sku_count_for_80pct: i64,
    #[schema(value_type = crate::domain::money::DecimalText, inline)]
    pub top_sku_share_pct: Decimal,
    pub lines: Vec<SkuCriticalityLine>,
    pub categories: Vec<SkuCriticalityCategoryLine>,
}

pub fn check_range(from: NaiveDate, to: NaiveDate) -> Result<()> {
    if from > to {
        return Err(Error::validation(
            "The start date must be on or before the end date.",
        ));
    }
    Ok(())
}

pub fn resolve_range(
    from: Option<NaiveDate>,
    to: Option<NaiveDate>,
    today: NaiveDate,
) -> Result<(NaiveDate, NaiveDate)> {
    match (from, to) {
        (Some(from), Some(to)) => {
            check_range(from, to)?;
            Ok((from, to))
        }
        (None, None) => Ok((
            today
                .checked_sub_months(Months::new(12))
                .ok_or_else(|| Error::validation("Invalid report date"))?,
            today,
        )),
        _ => Err(Error::validation(
            "Provide both a start and an end date, or neither.",
        )),
    }
}

pub struct AbcSkuInput {
    pub sku_id: Uuid,
    pub our_ref: String,
    pub name: String,
    pub category: Option<String>,
    pub qty: i64,
    pub value_zar: Decimal,
}

struct Rank {
    share_pct: Decimal,
    cumulative_pct: Decimal,
    class: &'static str,
}

fn percentage(value: &BigDecimal) -> Decimal {
    let cents = (value * BigDecimal::from(10_000)).with_scale_round(0, RoundingMode::HalfEven);
    Decimal::new(cents.to_i64().unwrap_or_default(), 2)
}

fn ranks(values: impl IntoIterator<Item = Decimal>) -> Vec<(Rank, BigDecimal)> {
    let values: Vec<_> = values.into_iter().map(wide_decimal).collect();
    let total = values
        .iter()
        .fold(BigDecimal::from(0), |sum, value| in_context(sum + value));
    let mut cumulative = BigDecimal::from(0);
    let a = BigDecimal::new(80.into(), 2);
    let b = BigDecimal::new(95.into(), 2);
    values
        .into_iter()
        .map(|value| {
            let share = in_context(value / &total);
            cumulative = in_context(&cumulative + &share);
            let class = if cumulative <= a {
                "A"
            } else if cumulative <= b {
                "B"
            } else {
                "C"
            };
            (
                Rank {
                    share_pct: percentage(&share),
                    cumulative_pct: percentage(&cumulative),
                    class,
                },
                cumulative.clone(),
            )
        })
        .collect()
}

pub fn build_abc_report(
    mut rows: Vec<AbcSkuInput>,
    from_date: NaiveDate,
    to_date: NaiveDate,
) -> SkuCriticalityReport {
    rows.retain(|row| row.value_zar > Decimal::ZERO);
    rows.sort_by_key(|row| std::cmp::Reverse(row.value_zar));

    // Category insertion order breaks value ties, like the ordered Python mapping.
    let mut grouped: Vec<(String, i64, Decimal)> = Vec::new();
    let mut groups = std::collections::HashMap::new();
    for row in &rows {
        let category = row
            .category
            .as_deref()
            .filter(|label| !label.is_empty())
            .unwrap_or("Uncategorised");
        let index = *groups.entry(category).or_insert_with(|| {
            grouped.push((category.to_owned(), 0, Decimal::ZERO));
            grouped.len() - 1
        });
        grouped[index].1 += row.qty;
        grouped[index].2 += row.value_zar;
    }
    grouped.sort_by_key(|row| std::cmp::Reverse(row.2));
    let categories = ranks(grouped.iter().map(|row| row.2))
        .into_iter()
        .zip(grouped)
        .map(
            |((rank, _), (category, qty, value_zar))| SkuCriticalityCategoryLine {
                category,
                qty,
                value_zar,
                share_pct: rank.share_pct,
                cumulative_pct: rank.cumulative_pct,
                abc_class: rank.class.into(),
            },
        )
        .collect();

    let half = BigDecimal::new(50.into(), 2);
    let eighty = BigDecimal::new(80.into(), 2);
    let mut sku_count_for_50pct = 0;
    let mut sku_count_for_80pct = 0;
    let ranks = ranks(rows.iter().map(|row| row.value_zar));
    let top_sku_share_pct = ranks
        .first()
        .map_or(Decimal::ZERO, |(rank, _)| rank.share_pct);
    let lines = ranks
        .into_iter()
        .zip(rows)
        .enumerate()
        .map(|(index, ((rank, cumulative), row))| {
            let hits_50pct_band = sku_count_for_50pct == 0 && cumulative >= half;
            if hits_50pct_band {
                sku_count_for_50pct = index as i64 + 1;
            }
            if sku_count_for_80pct == 0 && cumulative >= eighty {
                sku_count_for_80pct = index as i64 + 1;
            }
            SkuCriticalityLine {
                sku_id: row.sku_id,
                our_ref: row.our_ref,
                name: row.name,
                category: row.category,
                qty: row.qty,
                value_zar: row.value_zar,
                share_pct: rank.share_pct,
                cumulative_pct: rank.cumulative_pct,
                abc_class: rank.class.into(),
                hits_50pct_band,
                is_a: rank.class == "A",
            }
        })
        .collect();
    SkuCriticalityReport {
        from_date,
        to_date,
        sku_count_for_50pct,
        sku_count_for_80pct,
        top_sku_share_pct,
        lines,
        categories,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_abc_rounds_each_accumulation_with_python_decimal_precision() {
        let day = NaiveDate::from_ymd_opt(2026, 9, 1).unwrap();
        let rows = (1..=22)
            .map(|sku| AbcSkuInput {
                sku_id: Uuid::from_u128(sku),
                our_ref: format!("SKU-{sku:02}"),
                name: format!("Item {sku}"),
                category: Some(format!("Category {sku:02}")),
                qty: 1,
                value_zar: Decimal::new(100, 2),
            })
            .collect();
        let report = build_abc_report(rows, day, day);
        assert_eq!(report.sku_count_for_50pct, 12);
        assert_eq!(report.sku_count_for_80pct, 18);
        assert_eq!(report.lines[10].cumulative_pct, Decimal::new(5000, 2));
        for (i, (sku, category)) in report.lines.iter().zip(&report.categories).enumerate() {
            assert_eq!(sku.our_ref, format!("SKU-{:02}", i + 1));
            assert_eq!(category.category, format!("Category {:02}", i + 1));
            assert_eq!(sku.hits_50pct_band, i == 11);
            assert_eq!(sku.abc_class, category.abc_class);
        }
    }

    #[test]
    fn test_abc_three_way_split_50_30_20() {
        let rows = [
            ("A", Some("Seating"), 50),
            ("B", Some("Tables"), 30),
            ("C", None, 20),
        ]
        .into_iter()
        .map(|(our_ref, category, value)| AbcSkuInput {
            sku_id: Uuid::new_v4(),
            our_ref: our_ref.into(),
            name: our_ref.into(),
            category: category.map(str::to_owned),
            qty: 1,
            value_zar: Decimal::from(value),
        })
        .collect();
        let day = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
        let report = build_abc_report(rows, day, day);
        assert_eq!(report.top_sku_share_pct, Decimal::new(5000, 2));
        assert_eq!(report.sku_count_for_50pct, 1);
        assert_eq!(report.sku_count_for_80pct, 2);
        for (reference, share, cumulative, class, hits_50, is_a) in [
            ("A", 5000, 5000, "A", true, true),
            ("B", 3000, 8000, "A", false, true),
            ("C", 2000, 10000, "C", false, false),
        ] {
            let line = report
                .lines
                .iter()
                .find(|line| line.our_ref == reference)
                .unwrap();
            assert_eq!(line.share_pct, Decimal::new(share, 2));
            assert_eq!(line.cumulative_pct, Decimal::new(cumulative, 2));
            assert_eq!(line.abc_class, class);
            assert_eq!(line.hits_50pct_band, hits_50);
            assert_eq!(line.is_a, is_a);
        }
        for (label, share) in [("Seating", 5000), ("Tables", 3000), ("Uncategorised", 2000)] {
            let line = report
                .categories
                .iter()
                .find(|line| line.category == label)
                .unwrap();
            assert_eq!(line.share_pct, Decimal::new(share, 2));
        }
    }
}
