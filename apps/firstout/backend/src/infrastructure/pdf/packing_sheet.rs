//! The packing sheet of a purchase order.

use rust_decimal::Decimal;

use super::{A4, Canvas, Font, MM};
use crate::domain::{seller::SellerDetails, text::strip};

pub struct PackingLine {
    pub our_ref: String,
    pub our_barcode: String,
    pub name: String,
    /// The finish label (colour and material); "-" means none.
    pub fabric: String,
    /// Sellable units, printed with the stored scale as the Python does: `2.0000`.
    pub qty: Decimal,
    /// How many cartons one unit fills. Printed only, never stock.
    pub carton_count: i32,
}

pub fn build(po_number: &str, lines: &[PackingLine], seller: &SellerDetails) -> Vec<u8> {
    let x = 30.0 * MM;
    let top = A4.1 - 30.0 * MM;
    let mut pdf = Canvas::new(A4);
    let mut y = top;

    pdf.set_font(Font::HelveticaBold, 14.0);
    pdf.draw_string(x, y, &format!("Packing Sheet — {po_number}"));
    pdf.draw_seller_logo(seller.logo.as_deref(), y);
    y -= 6.0 * MM;
    pdf.set_font(Font::Helvetica, 10.0);
    pdf.draw_string(x, y, &seller.name);
    y -= 9.0 * MM;

    for line in lines {
        if y < 40.0 * MM {
            pdf.show_page();
            y = top;
            pdf.set_font(Font::Helvetica, 10.0);
        }
        let mut rows = vec![
            format!("Ref: {}", line.our_ref),
            format!("Barcode: {}", line.our_barcode),
            format!("Name: {}", line.name),
        ];
        let finish = strip(&line.fabric);
        if !finish.is_empty() && finish != "-" {
            rows.push(format!("Finish: {finish}"));
        }
        let (qty, cartons) = (line.qty, line.carton_count);
        rows.push(format!("Qty: {qty}"));
        if cartons > 1 {
            let total = qty * Decimal::from(cartons);
            rows.push(format!("Cartons: {qty} × {cartons} = {total}"));
        }
        for row in rows {
            pdf.draw_string(x, y, &row);
            y -= 6.0 * MM;
        }
        y -= 4.0 * MM;
    }
    pdf.save()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(our_ref: &str, name: &str, fabric: &str, qty: i32, carton_count: i32) -> PackingLine {
        PackingLine {
            our_ref: our_ref.into(),
            our_barcode: our_ref.replace("REF", "BAR"),
            name: name.into(),
            fabric: fabric.into(),
            qty: qty.into(),
            carton_count,
        }
    }

    fn text(pdf: &[u8]) -> String {
        let pdf = lopdf::Document::load_mem(pdf).unwrap();
        pdf.extract_text(&pdf.get_pages().into_keys().collect::<Vec<_>>())
            .unwrap()
    }

    #[test]
    fn test_packing_sheet_labels_finish_and_hides_placeholder() {
        let lines = [
            line("REF-1", "Arc sofa", "Oat Bouclé", 1, 1),
            line("REF-2", "Plain stool", "-", 1, 1),
        ];
        let text = text(&build("PO-0001", &lines, &SellerDetails::default()));
        assert!(text.contains("Finish: Oat Bouclé"), "{text}");
        assert!(!text.contains("Fabric"));
        assert_eq!(text.matches("Finish:").count(), 1);
    }

    /// `fixtures/packing_sheet.txt` is what pypdf read from the Python's sheet for this data.
    #[test]
    fn prints_the_lines_the_python_printed() {
        let mut lines = vec![
            line("REF-1", "Arc sofa (3-seat) \\ left", "Oat Bouclé", 1, 1),
            line("REF-2", "Plain stool", "-", 2, 3),
        ];
        for number in 3..15 {
            let name = format!("Item – {number} × “x”");
            lines.push(line(&format!("REF-{number}"), &name, "Finish é", number, 1));
        }
        let seller = SellerDetails {
            name: "Firstout & Co".into(),
            ..SellerDetails::default()
        };
        let sheet = build("PO-0001", &lines, &seller);
        assert_eq!(
            text(&sheet).trim(),
            include_str!("fixtures/packing_sheet.txt").trim()
        );
    }
}
