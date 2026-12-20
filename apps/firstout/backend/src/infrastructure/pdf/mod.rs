//! Printed documents. Every PDF is drawn on a `Canvas`, with ReportLab's coordinates: points
//! from the bottom left corner, so the numbers of the Python drawing code carry over.

pub mod canvas;
pub mod document;
pub mod flow;
pub mod intake;
pub mod laybys;
pub mod packing_sheet;
pub mod pick_sheet;
pub mod placeholder;
pub mod purchase_order;
#[cfg(test)]
mod recording;
pub mod transfer_note;
pub mod vat201;

pub use canvas::{A4, Canvas, Colour, Font, Image, MM, split_lines, string_width};

impl Canvas {
    /// The seller's logo at the right margin, its top just above `anchor_y`. A file that is not
    /// a picture prints nothing.
    pub fn draw_seller_logo(&mut self, logo: Option<&[u8]>, anchor_y: f32) {
        let Some(image) = logo.and_then(Image::decode) else {
            return;
        };
        let (width, height) = image.size();
        let scale = (35.0 * MM / width).min(20.0 * MM / height);
        let (width, height) = (width * scale, height * scale);
        let x = self.page_width() - 25.0 * MM - width;
        let y = anchor_y - height + 2.0 * MM;
        self.draw_image(&image, (x, y), (width, height));
    }
}
