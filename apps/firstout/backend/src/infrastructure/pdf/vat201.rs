#[cfg(test)]
mod tests {
    use crate::domain::{
        csv_reader,
        vat201::{AS_FILED, VAT201_WORKSHEET_GUIDANCE, Vat201Draft, build_vat201_csv, legacy_fields},
    };
    use super::build_vat201_pdf;

    const WORKSHEET_ROWS: [[&str; 4]; 5] = [
        ["SARS field", "Description", "Amount (ZAR)", "Note"],
        ["", "Net invoiced sales (excl. VAT)", "2000.00", ""],
        ["", "Output VAT on net invoiced sales", "300.00", ""],
        ["", "Input VAT in this worksheet", "340.00", ""],
        ["20", "VAT payable / refundable", "-40.00", ""],
    ];

    fn snapshot() -> Vat201Draft {
        let mut draft: Vat201Draft = serde_json::from_value(serde_json::json!({
            "period_from": "2026-07-01", "period_to": "2026-08-31",
            "standard_rated_supplies_ex_vat": "2000.00", "output_tax": "300.00",
            "input_tax": "340.00", "net_vat_payable": "-40.00",
            "invoice_count": 2, "credit_note_count": 1,
            "disclaimer": "Draft for manual entry into SARS eFiling only."
        })).unwrap();
        draft.fields = legacy_fields(&draft);
        draft.field_note = Some(AS_FILED.to_owned());
        draft
    }

    #[test]
    fn test_csv_exports_worksheet_labels_and_snapshot_amounts() {
        let draft = snapshot();
        let rows = csv_reader::rows(&build_vat201_csv(&draft)).unwrap();
        let start = rows.iter().position(|row| row == &WORKSHEET_ROWS[0]).unwrap();
        assert_eq!(rows[start..start + WORKSHEET_ROWS.len()], WORKSHEET_ROWS);
        assert_eq!(rows[0], ["VAT201 worksheet"]);
        assert!(rows.iter().any(|row| row == &[VAT201_WORKSHEET_GUIDANCE]));
        assert!(rows.iter().any(|row| row == &[AS_FILED]));
        assert!(!rows.iter().any(|row| row == &[draft.disclaimer.as_str()]));
    }

    #[test]
    fn test_pdf_exports_worksheet_labels_and_snapshot_amounts() {
        let draft = snapshot();
        let pdf = lopdf::Document::load_mem(&build_vat201_pdf(&draft).unwrap()).unwrap();
        let page = pdf.extract_text(&[1]).unwrap();
        let lines: Vec<_> = page.lines().collect();
        let start = lines.iter().position(|line| *line == "SARS field").unwrap();
        let expected: Vec<_> = WORKSHEET_ROWS.iter().flat_map(|row| row[..3].iter().copied())
            .filter(|cell| !cell.is_empty()).collect();
        assert_eq!(lines[start..].iter().copied().filter(|line| !line.trim().is_empty())
            .take(expected.len()).collect::<Vec<_>>(), expected);
        assert!(lines.contains(&AS_FILED));
        assert_eq!(lines[0], "VAT201 worksheet");
        assert!(lines.contains(&VAT201_WORKSHEET_GUIDANCE));
        assert!(!lines.contains(&draft.disclaimer.as_str()));
    }
}
