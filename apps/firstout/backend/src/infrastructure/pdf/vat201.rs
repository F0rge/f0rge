//! Printable VAT201 worksheet, painted with the shared PDF layout.

use super::{
    A4, Canvas, Colour, Font, MM,
    flow::{self, Align, Cell, Edge, Flow, Frame, Paragraph, Rule, Span, Style, Table},
};
use crate::domain::{
    error::{Error, Result},
    vat201::{
        VAT201_WORKSHEET_GUIDANCE, Vat201Draft, WORKSHEET_HEADER, WORKSHEET_TITLE, worksheet_rows,
    },
};

pub fn build_vat201_pdf(draft: &Vat201Draft) -> Result<Vec<u8>> {
    let mut canvas = Canvas::new(A4);
    let margin = f64::from(20.0 * MM);
    let bottom = 72.0; // ReportLab leaves the bottom margin at one inch.
    let frame = Frame {
        left: margin,
        bottom,
        width: f64::from(A4.0) - 2.0 * margin,
        height: f64::from(A4.1) - margin - bottom,
    };
    let body = Style::new(Font::Helvetica, 10.0, 12.0);
    let bold = Style::new(Font::HelveticaBold, 10.0, 12.0);
    let title = Style::new(Font::HelveticaBold, 18.0, 22.0);
    let mut story = vec![
        Flow::text(WORKSHEET_TITLE, title),
        Flow::text(VAT201_WORKSHEET_GUIDANCE, body),
        Flow::text(
            &format!("Period: {} to {}", draft.period_from, draft.period_to),
            body,
        ),
        Flow::text(
            &format!(
                "Vendor: {}   VAT: {}",
                draft.vendor_name, draft.vendor_vat_number
            ),
            body,
        ),
    ];
    if let Some(note) = draft.field_note.as_deref().filter(|note| !note.is_empty()) {
        story.push(Flow::text(note, body));
    }
    let mut rows = vec![vec![
        Flow::text(WORKSHEET_HEADER[0], bold).into(),
        Flow::text(WORKSHEET_HEADER[1], bold).into(),
        Cell {
            content: vec![Flow::text(WORKSHEET_HEADER[2], bold)],
            align: Align::Right,
        },
    ]];
    rows.extend(
        worksheet_rows(draft)
            .into_iter()
            .map(|[number, label, amount, note]| {
                let description = if note.is_empty() {
                    Flow::text(&label, body)
                } else {
                    Flow::Paragraph(Paragraph::new(
                        [
                            Span {
                                text: format!("{label}\n"),
                                size: body.size,
                                colour: body.colour,
                            },
                            Span {
                                text: note,
                                size: 8.0,
                                colour: body.colour,
                            },
                        ],
                        body,
                    ))
                };
                vec![
                    Flow::text(&number, body).into(),
                    description.into(),
                    Cell {
                        content: vec![Flow::text(&amount, body)],
                        align: Align::Right,
                    },
                ]
            }),
    );
    let mut table = Table::new(vec![60.0, frame.width - 155.0, 95.0], rows);
    // The legacy header is a single string within the 60-point field column.
    table.pad_sides = (4.0, 4.0);
    table.has_header = true;
    table.hang = true;
    table.rules.push(Rule {
        edge: Edge::Below(0),
        weight: 0.5,
        colour: Colour::BLACK,
    });
    story.extend([
        Flow::Space(8.0),
        Flow::Table(table),
        Flow::text(
            &format!(
                "Invoices: {}   Credit notes: {}",
                draft.invoice_count, draft.credit_note_count
            ),
            body,
        ),
    ]);
    flow::print(&mut canvas, frame, story, |_| {}).map_err(Error::internal)?;
    Ok(canvas.save())
}
#[cfg(test)]
mod tests {
    use super::build_vat201_pdf;
    use crate::domain::{
        csv_reader,
        vat201::{AS_FILED, Vat201Draft, build_vat201_csv, legacy_fields},
    };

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
        }))
        .unwrap();
        draft.fields = legacy_fields(&draft);
        draft.field_note = Some(AS_FILED.to_owned());
        draft
    }

    #[test]
    fn test_csv_exports_worksheet_labels_and_snapshot_amounts() {
        let draft = snapshot();
        let rows = csv_reader::rows(&build_vat201_csv(&draft)).unwrap();
        let start = rows
            .iter()
            .position(|row| row == &WORKSHEET_ROWS[0])
            .unwrap();
        assert_eq!(rows[start..start + WORKSHEET_ROWS.len()], WORKSHEET_ROWS);
        assert_eq!(rows[0], ["VAT201 worksheet"]);
        assert!(
            rows.iter().any(|row| row
                == &["Reconcile these totals before completing your return in SARS eFiling."])
        );
        assert!(rows.iter().any(|row| row == &[AS_FILED]));
        assert!(!rows.iter().any(|row| row == &[draft.disclaimer.as_str()]));
    }

    #[test]
    fn test_pdf_exports_worksheet_labels_and_snapshot_amounts() {
        let draft = snapshot();
        let pdf = lopdf::Document::load_mem(&build_vat201_pdf(&draft).unwrap()).unwrap();
        let page = pdf.extract_text(&[1]).unwrap();
        let lines: Vec<_> = page.lines().collect();
        let start = lines
            .iter()
            .position(|line| *line == "SARS field")
            .unwrap_or_else(|| panic!("Missing worksheet header in the first page: {page:?}"));
        let expected: Vec<_> = WORKSHEET_ROWS
            .iter()
            .flat_map(|row| row[..3].iter().copied())
            .filter(|cell| !cell.is_empty())
            .collect();
        assert_eq!(
            lines[start..]
                .iter()
                .copied()
                .filter(|line| !line.trim().is_empty())
                .take(expected.len())
                .collect::<Vec<_>>(),
            expected
        );
        assert!(lines.contains(&AS_FILED));
        assert_eq!(lines[0], "VAT201 worksheet");
        assert!(
            lines
                .contains(&"Reconcile these totals before completing your return in SARS eFiling.")
        );
        assert!(!lines.contains(&draft.disclaimer.as_str()));
    }
}
