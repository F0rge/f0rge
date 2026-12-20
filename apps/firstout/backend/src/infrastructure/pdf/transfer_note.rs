use crate::domain::{seller::SellerDetails, time::Timestamp, transfers::TransferResponse};

use super::{A4, Canvas, Font, MM};

fn time(value: Option<Timestamp>) -> String {
    value.map_or_else(
        || "—".into(),
        |value| value.format("%Y-%m-%d %H:%M").to_string(),
    )
}

pub fn build(
    transfer: &TransferResponse,
    dispatcher: Option<&str>,
    seller: &SellerDetails,
) -> Vec<u8> {
    let mut pdf = Canvas::new(A4);
    let mut y = A4.1 - 30.0 * MM;
    let x = 30.0 * MM;
    pdf.set_font(Font::HelveticaBold, 14.0);
    pdf.draw_string(
        x,
        y,
        &format!("Transfer Note — {}", transfer.transfer_number),
    );
    pdf.draw_seller_logo(seller.logo.as_deref(), y);
    y -= 6.0 * MM;
    pdf.set_font(Font::Helvetica, 10.0);
    pdf.draw_string(x, y, &seller.name);
    y -= 4.0 * MM;
    for text in [
        format!("Status: {}", transfer.status),
        format!("From: {}", transfer.from_location_name),
        format!("To: {}", transfer.to_location_name),
        format!(
            "Dispatched by: {} at {}",
            dispatcher.unwrap_or("—"),
            time(transfer.dispatched_at)
        ),
    ] {
        pdf.draw_string(x, y, &text);
        y -= 6.0 * MM;
    }
    if transfer.received_display_name.is_some() || transfer.received_at.is_some() {
        pdf.draw_string(
            x,
            y,
            &format!(
                "Received by: {} at {}",
                transfer
                    .received_display_name
                    .as_deref()
                    .filter(|name| !name.is_empty())
                    .unwrap_or("—"),
                time(transfer.received_at)
            ),
        );
        y -= 6.0 * MM;
    }
    y -= 4.0 * MM;
    for line in &transfer.lines {
        if y < 40.0 * MM {
            pdf.show_page();
            y = A4.1 - 30.0 * MM;
            pdf.set_font(Font::Helvetica, 10.0);
        }
        for text in [
            format!("Ref: {}", line.sku_our_ref),
            format!("Name: {}", line.sku_name),
            format!("Qty dispatched: {}", line.qty_dispatched.0),
        ] {
            pdf.draw_string(x, y, &text);
            y -= 6.0 * MM;
        }
        if let Some(quantity) = line.qty_received {
            pdf.draw_string(x, y, &format!("Qty received: {}", quantity.0));
            y -= 6.0 * MM;
        }
        y -= 4.0 * MM;
    }
    pdf.save()
}
