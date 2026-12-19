//! The part of ReportLab's `pdfgen.canvas` the documents use, over `printpdf`.

use std::{collections::BTreeMap, sync::LazyLock};

pub use printpdf::BuiltinFont as Font;
use printpdf::{
    Color, ImageOptimizationOptions, Line, LineCapStyle, LineJoinStyle, LinePoint, Op, PaintMode,
    PdfDocument, PdfFontHandle, PdfPage, PdfSaveOptions, Point, Pt, RawImage, Rect, Rgb, TextItem,
    WindingOrder, XObjectTransform,
};

use crate::domain::text::words;

/// One millimetre in points.
pub const MM: f32 = 72.0 / 25.4;
/// Width and height in points.
pub const A4: (f32, f32) = (210.0 * MM, 297.0 * MM);

/// Red, green and blue from 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Colour(pub f32, pub f32, pub f32);

impl Colour {
    pub const BLACK: Self = Self(0.0, 0.0, 0.0);
    pub const WHITE: Self = Self(1.0, 1.0, 1.0);

    /// `#rrggbb` as a number: `Colour::hex(0x52_52_52)`.
    pub const fn hex(rgb: u32) -> Self {
        let [_, r, g, b] = rgb.to_be_bytes();
        Self(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0)
    }
}

impl From<Colour> for Color {
    fn from(Colour(r, g, b): Colour) -> Self {
        Self::Rgb(Rgb::new(r, g, b, None))
    }
}

/// A decoded picture, for `Canvas::draw_image`.
#[derive(Clone)]
pub struct Image(RawImage);

impl Image {
    /// `None` when the bytes are not a JPEG or PNG: documents print without a broken logo.
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        RawImage::decode_from_bytes(bytes, &mut Vec::new())
            .ok()
            .filter(|image| image.width > 0 && image.height > 0)
            .map(Self)
    }

    /// Width and height in pixels.
    pub fn size(&self) -> (f32, f32) {
        (self.0.width as f32, self.0.height as f32)
    }
}

/// A document being drawn. Colours, font and line width return to their defaults on every
/// page, as in ReportLab.
pub struct Canvas {
    document: PdfDocument,
    size: (f32, f32),
    ops: Vec<Op>,
    font: (Font, f32),
}

impl Canvas {
    pub fn new(size: (f32, f32)) -> Self {
        Self {
            document: PdfDocument::new("untitled"),
            size,
            ops: Vec::new(),
            font: DEFAULT_FONT,
        }
    }

    pub fn set_title(&mut self, title: &str) {
        self.document.metadata.info.document_title = title.to_owned();
    }

    pub fn set_author(&mut self, author: &str) {
        self.document.metadata.info.author = author.to_owned();
    }

    pub fn page_width(&self) -> f32 {
        self.size.0
    }

    /// The number of the page being drawn, from 1.
    pub fn page_number(&self) -> usize {
        self.document.pages.len() + 1
    }

    pub fn set_font(&mut self, font: Font, size: f32) {
        self.font = (font, size);
    }

    pub fn set_fill(&mut self, colour: Colour) {
        self.ops.push(Op::SetFillColor { col: colour.into() });
    }

    pub fn set_stroke(&mut self, colour: Colour) {
        self.ops.push(Op::SetOutlineColor { col: colour.into() });
    }

    pub fn set_line_width(&mut self, width: f32) {
        self.ops.push(Op::SetOutlineThickness { pt: Pt(width) });
    }

    /// Makes every blank this much wider, or narrower.
    pub fn set_word_spacing(&mut self, extra: f32) {
        self.ops.push(Op::SetWordSpacing { pt: Pt(extra) });
    }

    /// Lines end in a half circle and meet in one, as those of a ReportLab table do.
    pub fn set_round_line_ends(&mut self) {
        self.ops.extend([
            Op::SetLineCapStyle {
                cap: LineCapStyle::Round,
            },
            Op::SetLineJoinStyle {
                join: LineJoinStyle::Round,
            },
        ]);
    }

    /// One line of text with its baseline starting at `x`, `y`. Characters outside Windows-1252
    /// print as `?`.
    pub fn draw_string(&mut self, x: f32, y: f32, text: &str) {
        let (font, size) = self.font;
        self.ops.extend([
            Op::StartTextSection,
            Op::SetFont {
                font: PdfFontHandle::Builtin(font),
                size: Pt(size),
            },
            Op::SetTextCursor { pos: point(x, y) },
            Op::ShowText {
                items: vec![TextItem::Text(text.to_owned())],
            },
            Op::EndTextSection,
        ]);
    }

    /// The same, ending at `x`.
    pub fn draw_right_string(&mut self, x: f32, y: f32, text: &str) {
        let (font, size) = self.font;
        self.draw_string(x - string_width(text, font, size), y, text);
    }

    pub fn line(&mut self, from: (f32, f32), to: (f32, f32)) {
        let at = |(x, y)| LinePoint {
            p: point(x, y),
            bezier: false,
        };
        self.ops.push(Op::DrawLine {
            line: Line {
                points: vec![at(from), at(to)],
                is_closed: false,
            },
        });
    }

    /// A rectangle from its bottom left corner, filled or outlined.
    pub fn rect(&mut self, (x, y): (f32, f32), (width, height): (f32, f32), filled: bool) {
        self.ops.push(Op::DrawRectangle {
            rectangle: Rect {
                x: Pt(x),
                y: Pt(y),
                width: Pt(width),
                height: Pt(height),
                mode: Some(if filled {
                    PaintMode::Fill
                } else {
                    PaintMode::Stroke
                }),
                winding_order: Some(WindingOrder::NonZero),
            },
        });
    }

    /// Places a picture by its bottom left corner, scaled to `width` by `height`.
    pub fn draw_image(&mut self, image: &Image, (x, y): (f32, f32), (width, height): (f32, f32)) {
        let (pixels_wide, pixels_high) = image.size();
        let id = self.document.add_image(&image.0);
        self.ops.push(Op::UseXobject {
            id,
            transform: XObjectTransform {
                translate_x: Some(Pt(x)),
                translate_y: Some(Pt(y)),
                scale_x: Some(width / pixels_wide),
                scale_y: Some(height / pixels_high),
                // One pixel is one point before scaling.
                dpi: Some(72.0),
                ..XObjectTransform::default()
            },
        });
    }

    /// Ends the page and starts the next.
    pub fn show_page(&mut self) {
        let (width, height) = self.size;
        let ops = std::mem::take(&mut self.ops);
        let page = PdfPage::new(Pt(width).into(), Pt(height).into(), ops);
        self.document.pages.push(page);
        self.font = DEFAULT_FONT;
    }

    /// Ends the last page, unless it is empty, and returns the file.
    pub fn save(mut self) -> Vec<u8> {
        if !self.ops.is_empty() || self.document.pages.is_empty() {
            self.show_page();
        }
        let options = PdfSaveOptions {
            image_optimization: Some(ImageOptimizationOptions {
                // The default shrinks large logos to rough pixels.
                max_image_size: None,
                ..ImageOptimizationOptions::default()
            }),
            ..PdfSaveOptions::default()
        };
        self.document.save(&options, &mut Vec::new())
    }
}

const DEFAULT_FONT: (Font, f32) = (Font::Helvetica, 12.0);

fn point(x: f32, y: f32) -> Point {
    Point { x: Pt(x), y: Pt(y) }
}

/// Advance width of every printable character per font, in thousandths of the size.
static WIDTHS: LazyLock<BTreeMap<Font, BTreeMap<char, f32>>> = LazyLock::new(|| {
    let widths = |font: Font| {
        let face = font.get_parsed_font()?;
        // In a standard font the glyph number is the Windows-1252 code.
        let width = |code: u8| {
            let width = face.get_glyph_width(u16::from(code))?;
            let ch = printpdf::win_ansi_char(code);
            Some((ch, adobe_width(font, ch).unwrap_or(f32::from(width))))
        };
        Some((font, (b' '..=u8::MAX).filter_map(width).collect()))
    };
    Font::all_ids().into_iter().filter_map(widths).collect()
});

/// Where printpdf's widths, measured from other fonts, are not Adobe's. Viewers use Adobe's.
fn adobe_width(font: Font, ch: char) -> Option<f32> {
    use Font::*;
    let width = match (font, ch) {
        (TimesRoman | TimesBold, '€') => 500.0,
        (Helvetica | HelveticaBold | HelveticaOblique, '€') => 556.0,
        (HelveticaBold, '@') => 975.0,
        (HelveticaOblique, '@') => 1015.0,
        (Helvetica, '›') | (HelveticaOblique, '‹') => 333.0,
        (Helvetica, '«' | '»') => 556.0,
        _ => return None,
    };
    Some(width)
}

/// Python's `stringWidth`.
pub fn string_width(text: &str, font: Font, size: f32) -> f32 {
    let Some(widths) = WIDTHS.get(&font) else {
        return 0.0;
    };
    let width = |ch| widths.get(&ch).or_else(|| widths.get(&'?')).copied();
    text.chars().filter_map(width).sum::<f32>() * size / 1000.0
}

/// Breaks text into lines no wider than `width`: at blanks, and inside a word that is wider
/// than a line on its own. A newline always starts a new line.
pub fn split_lines(text: &str, font: Font, size: f32, width: f32) -> Vec<String> {
    let fits = |text: &str| string_width(text, font, size) <= width;
    let mut lines = Vec::new();
    for paragraph in text.split('\n') {
        let mut line = String::new();
        for word in words(paragraph) {
            let longer = if line.is_empty() {
                word.to_owned()
            } else {
                format!("{line} {word}")
            };
            if fits(&longer) {
                line = longer;
                continue;
            }
            if !line.is_empty() {
                lines.push(std::mem::take(&mut line));
            }
            for ch in word.chars() {
                line.push(ch);
                if !fits(&line) && line.chars().count() > 1 {
                    line.pop();
                    lines.push(std::mem::replace(&mut line, ch.to_string()));
                }
            }
        }
        lines.push(line);
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `stringWidth` of every Windows-1252 character at size 1000 in ReportLab 5.0.1.
    #[test]
    fn widths_are_reportlabs() {
        let golden: BTreeMap<String, Vec<f32>> =
            serde_json::from_str(include_str!("fixtures/widths.json")).unwrap();
        let mut wrong = Vec::new();
        for font in Font::all_ids() {
            for (code, expected) in
                (32u8..=255).zip(golden.get(font.get_id()).into_iter().flatten())
            {
                let ch = printpdf::win_ansi_char(code);
                if ch == char::REPLACEMENT_CHARACTER || code == 0x7F {
                    continue;
                }
                let width = string_width(&ch.to_string(), font, 1000.0);
                if width != *expected {
                    wrong.push(format!(
                        "{} {code:#x} {ch}: {width} for {expected}",
                        font.get_id()
                    ));
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    /// Each drawing call ends up in the page at the coordinates it was given.
    #[test]
    fn shapes_and_right_aligned_text_land_where_asked() {
        let mut canvas = Canvas::new((200.0, 100.0));
        canvas.set_fill(Colour::hex(0xFF_00_00));
        canvas.rect((10.0, 20.0), (30.0, 40.0), true);
        canvas.set_line_width(0.5);
        canvas.line((1.0, 2.0), (3.0, 4.0));
        canvas.set_font(Font::Courier, 10.0);
        canvas.draw_right_string(100.0, 50.0, "12345");
        canvas.show_page();
        assert_eq!(canvas.page_number(), 2);
        let file = lopdf::Document::load_mem(&canvas.save()).unwrap();
        let pages = file.get_pages();
        assert_eq!(pages.len(), 1, "the empty second page is not written");
        let content = file.get_page_content(pages[&1]);
        let drawn: Vec<(String, Vec<f32>)> = lopdf::content::Content::decode(&content)
            .unwrap()
            .operations
            .into_iter()
            .map(|one| {
                let numbers = one
                    .operands
                    .iter()
                    .filter_map(|value| value.as_float().ok());
                (one.operator, numbers.collect())
            })
            .collect();
        for (operator, numbers) in [
            ("rg", vec![1.0, 0.0, 0.0]),
            ("re", vec![10.0, 20.0, 30.0, 40.0]),
            ("w", vec![0.5]),
            ("m", vec![1.0, 2.0]),
            ("l", vec![3.0, 4.0]),
            ("Td", vec![70.0, 50.0]),
        ] {
            assert!(
                drawn.contains(&(operator.to_owned(), numbers)),
                "{operator}: {drawn:?}"
            );
        }
    }

    #[test]
    fn breaks_at_blanks_and_inside_long_words() {
        let lines = split_lines("one two three\nWWWW", Font::Courier, 10.0, 48.0);
        assert_eq!(lines, ["one two", "three", "WWWW"]);
        let lines = split_lines("a WWWWWWWWWW", Font::Courier, 10.0, 48.0);
        assert_eq!(lines, ["a", "WWWWWWWW", "WW"]);
    }
}
