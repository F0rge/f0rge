#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_abc_three_way_split_50_30_20() {
        let rows = [("A", Some("Seating"), 50), ("B", Some("Tables"), 30), ("C", None, 20)]
            .into_iter().map(|(our_ref, category, value)| AbcSkuInput {
                sku_id: Uuid::new_v4(), our_ref: our_ref.into(), name: our_ref.into(),
                category: category.map(str::to_owned), qty: 1, value_zar: Decimal::from(value),
            }).collect();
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
            let line = report.lines.iter().find(|line| line.our_ref == reference).unwrap();
            assert_eq!(line.share_pct, Decimal::new(share, 2));
            assert_eq!(line.cumulative_pct, Decimal::new(cumulative, 2));
            assert_eq!(line.abc_class, class);
            assert_eq!(line.hits_50pct_band, hits_50);
            assert_eq!(line.is_a, is_a);
        }
        for (label, share) in [("Seating", 5000), ("Tables", 3000), ("Uncategorised", 2000)] {
            let line = report.categories.iter().find(|line| line.category == label).unwrap();
            assert_eq!(line.share_pct, Decimal::new(share, 2));
        }
    }
}
