//! Layby payment summary with the same page layout as the original document.

use super::{A4, Canvas, Font, MM};
use crate::domain::{
    laybys::LaybyResponse, pricing::two_decimals, seller::SellerDetails, text_enum::TextEnum,
};

pub fn build(layby: &LaybyResponse, seller: &SellerDetails) -> Vec<u8> {
    let mut pdf = Canvas::new(A4);
    let mut y = A4.1 - 25.0 * MM;
    let x = 25.0 * MM;
    pdf.set_font(Font::HelveticaBold, 16.0);
    pdf.draw_string(x, y, "Layby");
    y -= 10.0 * MM;
    pdf.set_font(Font::Helvetica, 10.0);
    pdf.draw_string(x, y, &format!("Number: {}", layby.layby_number));
    y -= 6.0 * MM;
    pdf.draw_string(x, y, &format!("Due date: {}", layby.due_date));
    y -= 6.0 * MM;
    pdf.draw_string(x, y, &format!("Status: {}", layby.status.as_str()));
    y -= 12.0 * MM;
    pdf.set_font(Font::HelveticaBold, 11.0);
    pdf.draw_string(x, y, "Seller");
    pdf.draw_seller_logo(seller.logo.as_deref(), y);
    y -= 6.0 * MM;
    pdf.set_font(Font::Helvetica, 10.0);
    pdf.draw_string(x, y, &seller.name);
    y -= 5.0 * MM;
    pdf.draw_string(x, y, &seller.address);
    y -= 8.0 * MM;
    pdf.set_font(Font::HelveticaBold, 11.0);
    pdf.draw_string(x, y, "Customer");
    y -= 6.0 * MM;
    pdf.set_font(Font::Helvetica, 10.0);
    pdf.draw_string(x, y, &layby.customer_name);
    y -= 10.0 * MM;
    pdf.set_font(Font::HelveticaBold, 11.0);
    pdf.draw_string(x, y, "Items");
    y -= 6.0 * MM;
    pdf.set_font(Font::Helvetica, 10.0);
    for line in &layby.lines {
        if y < 40.0 * MM {
            pdf.show_page();
            y = A4.1 - 25.0 * MM;
            pdf.set_font(Font::Helvetica, 10.0);
        }
        pdf.draw_string(x, y, &format!("{} × {}", line.name, line.qty));
        y -= 6.0 * MM;
    }
    y -= 8.0 * MM;
    pdf.set_font(Font::HelveticaBold, 10.0);
    pdf.draw_string(
        x,
        y,
        &format!("Total inc-VAT: {}", two_decimals(layby.total_inc_vat)),
    );
    y -= 6.0 * MM;
    pdf.draw_string(x, y, &format!("Paid: {}", two_decimals(layby.amount_paid)));
    y -= 6.0 * MM;
    pdf.draw_string(x, y, &format!("Balance: {}", two_decimals(layby.balance)));
    pdf.save()
}
