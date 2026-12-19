use std::collections::HashMap;

use uuid::Uuid;

use crate::domain::{sale_kit_stock::KitPick, seller::SellerDetails};

use super::{A4, Canvas, Font, MM};

pub fn build(
    pick: &KitPick,
    customer: Option<&str>,
    skus: &HashMap<Uuid, (String, String)>,
    locations: &HashMap<Uuid, String>,
    seller: &SellerDetails,
) -> Vec<u8> {
    let mut pdf = Canvas::new(A4);
    let mut y = A4.1 - 30.0 * MM;
    let x = 30.0 * MM;
    pdf.set_font(Font::HelveticaBold, 14.0);
    pdf.draw_string(x, y, &format!("Pick — {}", pick.number));
    pdf.draw_seller_logo(seller.logo.as_deref(), y);
    y -= 6.0 * MM;
    pdf.set_font(Font::Helvetica, 10.0);
    pdf.draw_string(x, y, &seller.name);
    y -= 4.0 * MM;
    let customer = customer.filter(|name| !name.is_empty()).unwrap_or("—");
    pdf.draw_string(x, y, &format!("Customer: {customer}"));
    y -= 6.0 * MM;
    let label = pick
        .kit_sku_id
        .zip(pick.kit_qty)
        .or_else(|| {
            pick.lines
                .first()
                .map(|first| (first.sku_id, first.qty_needed))
        })
        .and_then(|(sku, qty)| {
            skus.get(&sku)
                .map(|(code, name)| format!("{code} {name} × {qty}"))
        })
        .unwrap_or_else(|| pick.number.clone());
    pdf.draw_string(x, y, &format!("Kit: {label}"));
    y -= 10.0 * MM;

    let mut sections = Vec::<(&str, Vec<String>)>::new();
    let mut completeness = Vec::new();
    for line in &pick.lines {
        let name = &skus[&line.sku_id].1;
        let allocated: i64 = line
            .allocations
            .iter()
            .map(|&(_, qty)| i64::from(qty))
            .sum();
        completeness.push(format!("{name} {allocated}/{}", line.qty_needed));
        for &(location, qty) in &line.allocations {
            let location = locations[&location].as_str();
            let index = sections
                .iter()
                .position(|(name, _)| *name == location)
                .unwrap_or_else(|| {
                    sections.push((location, Vec::new()));
                    sections.len() - 1
                });
            sections[index]
                .1
                .push(format!("{}  {name}  × {qty}", line.sku_ref));
        }
    }
    for (name, lines) in sections {
        new_page_if_needed(&mut pdf, &mut y, 40.0);
        pdf.set_font(Font::HelveticaBold, 11.0);
        pdf.draw_string(x, y, name);
        y -= 6.0 * MM;
        pdf.set_font(Font::Helvetica, 10.0);
        for line in lines {
            new_page_if_needed(&mut pdf, &mut y, 40.0);
            pdf.draw_string(x, y, &line);
            y -= 6.0 * MM;
        }
        y -= 4.0 * MM;
    }
    new_page_if_needed(&mut pdf, &mut y, 50.0);
    pdf.set_font(Font::HelveticaBold, 11.0);
    pdf.draw_string(x, y, "Set completeness");
    y -= 6.0 * MM;
    pdf.set_font(Font::Helvetica, 10.0);
    for line in completeness {
        new_page_if_needed(&mut pdf, &mut y, 30.0);
        pdf.draw_string(x, y, &line);
        y -= 6.0 * MM;
    }
    pdf.save()
}

fn new_page_if_needed(pdf: &mut Canvas, y: &mut f32, mm: f32) {
    if *y < mm * MM {
        pdf.show_page();
        *y = A4.1 - 30.0 * MM;
        pdf.set_font(Font::Helvetica, 10.0);
    }
}
