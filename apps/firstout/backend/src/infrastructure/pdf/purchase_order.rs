//! Paginated supplier-facing purchase order. Commercial fields only.

use rust_decimal::Decimal;

use super::{
    A4, Canvas, Colour, Font, MM,
    flow::{self, Align, Flow, Frame, Style, Table},
};
use crate::domain::{
    money::cents,
    purchase_orders::{PurchaseOrderStatus, SupplierOrderDocument},
    seller::SellerDetails,
};

pub fn build(
    order: &SupplierOrderDocument,
    seller: &SellerDetails,
) -> Result<Vec<u8>, flow::TooHigh> {
    let body = Style::new(Font::Helvetica, 10.0, 14.0);
    let small = Style::new(Font::Helvetica, 9.0, 13.0);
    let heading = Style::new(Font::HelveticaBold, 12.0, 16.0);
    let margin = 20.0 * MM;
    let width = f64::from(A4.0 - 2.0 * margin);
    let frame = Frame {
        left: margin.into(),
        bottom: margin.into(),
        width,
        height: (A4.1 - 47.0 * MM - margin).into(),
    };
    let mut story = vec![
        Flow::text(&seller.name, heading),
        Flow::text(&seller.address, body),
        Flow::text(&format!("VAT No: {}", seller.vat_number), body),
        Flow::Space(f64::from(4.0 * MM)),
    ];
    let supplier_ref = order.supplier_ref.as_deref().unwrap_or("-");
    for text in [
        format!("Supplier: {}", order.supplier_name),
        format!("PO number: {}", order.po_number),
        format!("Date: {}", order.date),
        format!("Supplier reference: {supplier_ref}"),
        format!("Status: {}", order.status.label()),
        format!("Currency: {}", order.currency),
    ] {
        story.push(Flow::text(&text, body));
    }
    story.push(Flow::Space(f64::from(4.0 * MM)));
    let mut grand = Decimal::ZERO;
    for (index, line) in order.lines.iter().enumerate() {
        let total = cents(line.qty * line.unit_price);
        grand += total;
        let code = line.supplier_code.as_deref().unwrap_or("-");
        let reference = line.our_ref.as_deref().unwrap_or("-");
        let mut rows = vec![
            vec![
                Flow::text(
                    &format!("Line {} | Supplier code: {code}", index + 1),
                    heading,
                )
                .into(),
            ],
            vec![Flow::text(&format!("Description: {}", line.description), body).into()],
            vec![Flow::text(&format!("Our ref: {reference}"), small).into()],
        ];
        if let Some(finish) = &line.fabric {
            rows.push(vec![Flow::text(&format!("Finish: {finish}"), body).into()]);
        }
        if let Some(notes) = &line.notes {
            rows.push(vec![Flow::text(&format!("Notes: {notes}"), body).into()]);
        }
        let currency = &order.currency;
        rows.push(vec![
            Flow::text(
                &format!(
                    "Qty: {}    Unit price: {currency} {}    Line total: {currency} {total}",
                    line.qty,
                    cents(line.unit_price)
                ),
                body,
            )
            .into(),
        ]);
        let mut table = Table::new(vec![width], rows);
        table.has_header = true;
        table.split_in_row = true;
        table.align = Align::Left;
        table.hang = true;
        table.pad_sides = (4.0, 4.0);
        table.header_fill = Some(Colour(244.0 / 255.0, 244.0 / 255.0, 244.0 / 255.0));
        table.space_after = f64::from(4.0 * MM);
        story.push(Flow::Table(table));
    }
    story.push(Flow::text(
        &format!("Grand total: {} {}", order.currency, cents(grand)),
        heading,
    ));
    story.push(Flow::Space(f64::from(4.0 * MM)));
    if let Some(notes) = &order.notes {
        let mut label = Style::new(Font::HelveticaBold, 10.0, 14.0);
        label.keep_with_next = true;
        story.push(Flow::text("Order notes", label));
        story.push(Flow::text(notes, body));
    }
    let mut canvas = Canvas::new(A4);
    flow::print(&mut canvas, frame, story, |pdf| {
        let y = A4.1 - 22.0 * MM;
        pdf.set_fill(Colour::BLACK);
        pdf.set_font(Font::HelveticaBold, 16.0);
        pdf.draw_string(margin, y, "Purchase Order");
        pdf.draw_seller_logo(seller.logo.as_deref(), y);
        if order.status == PurchaseOrderStatus::PendingApproval {
            pdf.set_fill(Colour(0.7, 0.1, 0.1));
            pdf.set_font(Font::HelveticaBold, 12.0);
            pdf.draw_string(margin, y - 8.0 * MM, "DRAFT - not approved");
        }
        pdf.set_fill(Colour::BLACK);
        pdf.set_font(Font::Helvetica, 8.0);
        pdf.draw_string(margin, 12.0 * MM, "Supplier purchase order");
        pdf.draw_right_string(
            A4.0 - margin,
            12.0 * MM,
            &format!("Page {}", pdf.page_number()),
        );
    })?;
    Ok(canvas.save())
}
