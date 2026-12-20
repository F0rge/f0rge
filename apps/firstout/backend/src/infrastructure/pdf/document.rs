//! The one layout every customer document prints with, driven by the business's template:
//! title and dates, logo, Seller and Buyer, a table of lines with a header band, totals, then
//! the template's other sections in its order.

use super::{
    A4, Canvas, Colour, Font, Image, MM, flow,
    flow::{Align, Cell, Edge, Flow, Frame, Rule, Style, Table, TooHigh},
    string_width,
};
use crate::application::ports::DocumentPrinter;
use crate::domain::{
    document_template::{
        DEFAULT_ACCENT, Density, DocumentFont, DocumentTemplate, LogoPosition, SectionKey,
        TableHeader,
    },
    error::{Error, Result},
    printed_document::{DocumentData, DocumentStatus, Row},
    seller::SellerDetails,
    text::{strip, words},
    vat::vat_percent,
};

const MUTED: Colour = Colour::hex(0x52_52_52);
const RULE: Colour = Colour::hex(0xE0_E0_E0);
const MILLIMETRE: f64 = 72.0 / 25.4;
const MARGIN: f64 = 18.0 * MILLIMETRE;
const FOOTER_SPACE: f64 = 18.0 * MILLIMETRE;
const PAGE: (f64, f64) = (210.0 * MILLIMETRE, 297.0 * MILLIMETRE);
const BODY_WIDTH: f64 = PAGE.0 - 2.0 * MARGIN;

pub struct PdfDocumentPrinter;

impl DocumentPrinter for PdfDocumentPrinter {
    fn print(
        &self,
        data: &DocumentData,
        template: &DocumentTemplate,
        seller: &SellerDetails,
    ) -> Result<Vec<u8>> {
        build(data, template, seller)
    }
}

/// The PDF. Fails when one line, or an address, is higher than a page.
pub fn build(
    data: &DocumentData,
    template: &DocumentTemplate,
    seller: &SellerDetails,
) -> Result<Vec<u8>> {
    let layout = Layout::new(data, template, seller);
    let mut story = vec![layout.header()?];
    for section in &template.sections {
        if section.visible {
            story.extend(match section.key {
                SectionKey::Parties => layout.parties(),
                SectionKey::Lines => layout.lines(),
                SectionKey::Totals => layout.totals(),
                SectionKey::Notes => layout.note(),
                SectionKey::Payments => layout.payments(),
                SectionKey::Bank => layout.bank(),
                SectionKey::Terms => layout.terms(),
            });
        }
    }
    let top = match template.density {
        Density::Compact => MARGIN - 4.0 * MILLIMETRE,
        Density::Comfortable => MARGIN,
    };
    let frame = Frame {
        left: MARGIN,
        bottom: FOOTER_SPACE,
        width: BODY_WIDTH,
        height: PAGE.1 - top - FOOTER_SPACE,
    };
    let mut canvas = Canvas::new(A4);
    canvas.set_title(&format!(
        "{} {}",
        template.wording.of(data.kind).title,
        data.number
    ));
    canvas.set_author(&seller.name);
    let footer = footer_lines(&template.footer, layout.regular);
    flow::print(&mut canvas, frame, story, |canvas| {
        draw_footer(canvas, &footer, layout.regular);
    })
    .map_err(|cause: TooHigh| Error::internal(cause))?;
    canvas.try_save()
}

/// At most three lines. A word wider than a line runs out of it, as in ReportLab's `simpleSplit`.
fn footer_lines(footer: &str, font: Font) -> Vec<String> {
    let most = BODY_WIDTH as f32 - 25.0 * MM;
    let mut lines: Vec<String> = Vec::new();
    // Python's splitlines also separates on the ASCII line, file, group and record separators.
    // Splitting CRLF twice is harmless because empty paragraphs are omitted.
    for paragraph in footer.split([
        '\r', '\n', '\x0b', '\x0c', '\x1c', '\x1d', '\x1e', '\u{85}', '\u{2028}', '\u{2029}',
    ]) {
        let mut line = String::new();
        for word in words(paragraph) {
            let longer = format!("{line} {word}");
            if line.is_empty() {
                line = word.to_owned();
            } else if string_width(&longer, font, 8.0) <= most {
                line = longer;
            } else {
                lines.push(std::mem::replace(&mut line, word.to_owned()));
            }
        }
        lines.extend(Some(line).filter(|line| !line.is_empty()));
    }
    lines.truncate(3);
    lines
}

fn draw_footer(canvas: &mut Canvas, lines: &[String], font: Font) {
    let (left, right) = (MARGIN as f32, (PAGE.0 - MARGIN) as f32);
    let space = FOOTER_SPACE as f32;
    canvas.set_stroke(RULE);
    canvas.set_line_width(1.0);
    canvas.line((left, space - 2.0 * MM), (right, space - 2.0 * MM));
    canvas.set_fill(MUTED);
    canvas.set_font(font, 8.0);
    let mut y = space - 6.0 * MM;
    for line in lines {
        canvas.draw_string(left, y, line);
        y -= 3.5 * MM;
    }
    let page = format!("Page {}", canvas.page_number());
    canvas.draw_right_string(right, space - 6.0 * MM, &page);
}

struct Layout<'a> {
    data: &'a DocumentData,
    template: &'a DocumentTemplate,
    seller: &'a SellerDetails,
    regular: Font,
    italic: Font,
    accent: Colour,
    vat_label: String,
    body: Style,
    strong: Style,
    right: Style,
    muted: Style,
    heading: Style,
}

impl<'a> Layout<'a> {
    fn new(
        data: &'a DocumentData,
        template: &'a DocumentTemplate,
        seller: &'a SellerDetails,
    ) -> Self {
        let (regular, bold, italic) = match template.font {
            DocumentFont::Sans => (Font::Helvetica, Font::HelveticaBold, Font::HelveticaOblique),
            DocumentFont::Serif => (Font::TimesRoman, Font::TimesBold, Font::TimesItalic),
            DocumentFont::Mono => (Font::Courier, Font::CourierBold, Font::CourierOblique),
        };
        let size = match template.density {
            Density::Compact => 8.0,
            Density::Comfortable => 9.0,
        };
        let accent = template.accent_colour.trim_start_matches('#');
        let body = Style::new(regular, size, size * 1.4);
        let strong = Style { font: bold, ..body };
        Self {
            data,
            template,
            seller,
            regular,
            italic,
            accent: Colour::hex(u32::from_str_radix(accent, 16).unwrap_or_default()),
            vat_label: data.vat_rate.map_or(String::new(), |rate| {
                format!("{}%", vat_percent(rate)).replace(".00%", "%")
            }),
            body,
            strong,
            right: Style {
                align: Align::Right,
                ..body
            },
            muted: Style {
                colour: MUTED,
                size: size - 1.0,
                ..body
            },
            heading: Style {
                colour: MUTED,
                space_before: 5.0 * MILLIMETRE,
                keep_with_next: true,
                ..strong
            },
        }
    }

    fn trading_name(&self) -> Option<&str> {
        let name = self.seller.trading_name.as_deref();
        name.filter(|name| self.template.show_trading_name && !name.is_empty())
    }

    /// The title block beside the logo, or under it.
    fn header(&self) -> Result<Flow> {
        let (data, template) = (self.data, self.template);
        let is_centred = template.logo_position == LogoPosition::Centre;
        let aligned = Style {
            align: if is_centred {
                Align::Centre
            } else {
                Align::Left
            },
            ..self.body
        };
        let title = Style {
            size: 20.0,
            leading: 26.0,
            colour: self.accent,
            space_after: 2.0 * MILLIMETRE,
            ..aligned
        };
        let labelled = |label: &str, value: &str| {
            let value = format!(" {value}");
            Flow::spans([(label, MUTED), (value.as_str(), Colour::BLACK)], aligned)
        };
        let wording = template.wording.of(data.kind);
        let mut head = vec![
            Flow::text(&wording.title, title),
            labelled(&wording.number_label, &data.number),
            labelled("Issue date", &data.issue_date),
        ];
        head.extend(
            data.details
                .iter()
                .map(|(label, value)| labelled(label, value)),
        );
        if let Some(name) = data.served_by.as_deref().filter(|name| !name.is_empty()) {
            head.push(labelled("Served by", name));
        }
        if let Some(stamp) = self.stamp()? {
            head.extend([Flow::Space(2.0 * MILLIMETRE), stamp]);
        }
        let brand = Cell {
            align: match template.logo_position {
                LogoPosition::Left => Align::Left,
                LogoPosition::Centre => Align::Centre,
                LogoPosition::Right => Align::Right,
            },
            content: self.brand(),
        };
        let wide = |part: f64| BODY_WIDTH * part;
        let (widths, rows) = match template.logo_position {
            LogoPosition::Centre => (vec![wide(1.0)], vec![vec![brand], vec![head.into()]]),
            LogoPosition::Left => (vec![wide(0.4), wide(0.6)], vec![vec![brand, head.into()]]),
            LogoPosition::Right => (vec![wide(0.6), wide(0.4)], vec![vec![head.into(), brand]]),
        };
        Ok(Flow::Table(Table {
            hang: true,
            pad_sides: (0.0, 0.0),
            ..Table::new(widths, rows)
        }))
    }

    /// A box around `PAID`, `ON STATEMENT` or `VOID`.
    fn stamp(&self) -> Result<Option<Flow>> {
        let status = self.data.status;
        let shown =
            status.filter(|status| self.template.paid_stamp || *status == DocumentStatus::Void);
        let (text, colour) = match shown {
            None => return Ok(None),
            Some(DocumentStatus::Paid) => ("PAID", Colour::hex(0x19_80_38)),
            Some(DocumentStatus::OnStatement) => ("ON STATEMENT", Colour::hex(0x0F_62_FE)),
            Some(DocumentStatus::Void) => ("VOID", Colour::hex(0xDA_1E_28)),
            // Python has no colour for this stamp and fails (document_pdf.py:186, KeyError).
            Some(DocumentStatus::Credited) => {
                return Err(Error::internal("the Credited stamp has no colour"));
            }
        };
        let style = Style {
            colour,
            size: self.strong.size + 2.0,
            ..self.strong
        };
        let wide = f64::from(string_width(text, style.font, style.size as f32)) + 14.0;
        Ok(Some(Flow::Table(Table {
            outline: Some((1.5, colour)),
            ..Table::new(vec![wide], vec![vec![Flow::text(text, style).into()]])
        })))
    }

    fn brand(&self) -> Vec<Flow> {
        let mut brand = Vec::new();
        if let Some(image) = self.seller.logo.as_deref().and_then(Image::decode) {
            let (wide, high) = image.size();
            let ratio = f64::from(high) / f64::from(wide);
            let most = f64::from(self.template.logo_height) * 0.72;
            let width = (most / ratio).min(most * 2.5);
            brand.push(Flow::Picture {
                image,
                width,
                height: width * ratio,
            });
        }
        if let Some(name) = self.trading_name() {
            let align = match self.template.logo_position {
                LogoPosition::Left => Align::Left,
                LogoPosition::Centre => Align::Centre,
                LogoPosition::Right => Align::Right,
            };
            brand.push(Flow::text(
                name,
                Style {
                    align,
                    ..self.strong
                },
            ));
        }
        if brand.is_empty() {
            // One empty line of ReportLab's default text.
            brand.push(Flow::Space(12.0));
        }
        brand
    }

    fn parties(&self) -> Vec<Flow> {
        let seller = self.seller;
        let name = match self.trading_name() {
            Some(trading_name) => format!("{} t/a {trading_name}", seller.name),
            None => seller.name.clone(),
        };
        let left = vec![
            Flow::text("Seller", self.muted),
            Flow::text(&name, self.strong),
            Flow::text(&seller.address, self.body),
            Flow::text(&format!("VAT {}", seller.vat_number), self.body),
        ];
        let party = &self.data.party;
        let name = if party.name.is_empty() {
            "-"
        } else {
            &party.name
        };
        let mut right = vec![
            Flow::text(&party.label, self.muted),
            Flow::text(name, self.strong),
        ];
        if let Some(address) = filled(&party.address) {
            right.push(Flow::text(address, self.body));
        }
        if let Some(number) = filled(&party.vat_number) {
            right.push(Flow::text(&format!("VAT {number}"), self.body));
        }
        let widths = vec![BODY_WIDTH / 2.0; 2];
        vec![
            Flow::Space(7.0 * MILLIMETRE),
            Flow::Table(Table {
                hang: true,
                pad_sides: (0.0, 6.0),
                ..Table::new(widths, vec![vec![left.into(), right.into()]])
            }),
        ]
    }

    /// Column titles with their widths (0 takes the rest), and the rows below them.
    fn columns(&self) -> (Vec<(String, f64)>, Vec<Vec<Cell>>) {
        let data = self.data;
        let text = |text: &str, style: Style| Cell::from(Flow::text(text, style));
        if !data.amount_rows.is_empty() {
            let columns = vec![("Description".into(), 0.0), ("Amount".into(), 40.0)];
            let row = |(description, amount): &Row| {
                vec![text(description, self.body), text(amount, self.right)]
            };
            return (columns, data.amount_rows.iter().map(row).collect());
        }
        let shown = &self.template.columns;
        let has_discount = data
            .lines
            .iter()
            .any(|line| filled(&line.discount).is_some());
        let show_discount = shown.discount && has_discount;
        let mut columns = vec![
            ("Description".to_owned(), 0.0),
            ("Qty".into(), 12.0),
            (data.unit_header.clone(), 30.0),
        ];
        if show_discount {
            columns.push(("Disc.".into(), 14.0));
        }
        columns.push(("Excl. VAT".into(), 24.0));
        if shown.line_vat {
            columns.push((format!("VAT {}", self.vat_label), 22.0));
        }
        columns.push(("Incl. VAT".into(), 24.0));
        let rows = data.lines.iter().map(|line| {
            let mut description = line.description.clone();
            if let Some(discount) = filled(&line.discount).filter(|_| !show_discount) {
                description = format!("{description} ({discount} discount)");
            }
            let mut first = vec![Flow::text(&description, self.body)];
            if let Some(sku_ref) = filled(&line.sku_ref).filter(|_| shown.sku_ref) {
                first.push(Flow::text(sku_ref, self.muted));
            }
            let mut row = vec![
                first.into(),
                text(&line.qty, self.right),
                text(&line.unit, self.right),
            ];
            if show_discount {
                row.push(text(line.discount.as_deref().unwrap_or(""), self.right));
            }
            row.push(text(&line.ex_vat, self.right));
            if shown.line_vat {
                row.push(text(&line.vat, self.right));
            }
            row.push(text(&line.inc_vat, self.right));
            row
        });
        (columns, rows.collect())
    }

    fn lines(&self) -> Vec<Flow> {
        let (columns, rows) = self.columns();
        let fixed: f64 = columns.iter().map(|(_, wide)| wide * MILLIMETRE).sum();
        let widths = columns.iter().map(|(_, wide)| match wide {
            0.0 => BODY_WIDTH - fixed,
            wide => wide * MILLIMETRE,
        });
        let look = self.template.table_header;
        let titles = columns.iter().enumerate().map(|(index, (title, _))| {
            let style = Style {
                align: if index == 0 {
                    Align::Left
                } else {
                    Align::Right
                },
                colour: if look == TableHeader::Solid {
                    Colour::WHITE
                } else {
                    Colour::BLACK
                },
                ..self.strong
            };
            Cell::from(Flow::text(title, style))
        });
        let rule = |edge, weight, colour| Rule {
            edge,
            weight,
            colour,
        };
        let mut rules: Vec<Rule> = (1..=rows.len())
            .map(|row| rule(Edge::Below(row), 0.5, RULE))
            .collect();
        if look == TableHeader::Lines {
            rules.push(rule(Edge::Below(0), 1.2, self.accent));
        }
        let pad = match self.template.density {
            Density::Compact => 3.0,
            Density::Comfortable => 5.0,
        };
        let table = Table {
            has_header: true,
            hang: true,
            pad_top: pad,
            pad_bottom: pad,
            header_fill: match look {
                TableHeader::Band => Some(self.band()),
                TableHeader::Solid => Some(self.accent),
                TableHeader::Lines => None,
            },
            rules,
            ..Table::new(
                widths.collect(),
                std::iter::once(titles.collect()).chain(rows).collect(),
            )
        };
        let mut lines = vec![Flow::Space(7.0 * MILLIMETRE)];
        let note = filled(&self.data.unit_basis_note);
        if let Some(note) = note.filter(|_| self.data.amount_rows.is_empty()) {
            let style = Style {
                font: self.italic,
                ..self.muted
            };
            lines.extend([Flow::text(note, style), Flow::Space(1.5 * MILLIMETRE)]);
        }
        lines.push(Flow::Table(table));
        lines
    }

    /// A light tint of the accent. The default black accent gets a grey band.
    fn band(&self) -> Colour {
        if self.template.accent_colour == DEFAULT_ACCENT {
            return RULE;
        }
        let tint = |part: f32| 1.0 - 0.15 * (1.0 - part);
        let Colour(red, green, blue) = self.accent;
        Colour(tint(red), tint(green), tint(blue))
    }

    /// Labels and amounts at the right margin, the last pair in bold under a line.
    fn amounts(&self, rows: &[Row]) -> Flow {
        let last = rows.len().saturating_sub(1);
        let cells = rows.iter().enumerate().map(|(index, (label, value))| {
            let style = if index == last {
                Style {
                    font: self.strong.font,
                    ..self.right
                }
            } else {
                self.right
            };
            [label, value]
                .map(|text| Flow::text(text, style).into())
                .into()
        });
        Flow::Table(Table {
            align: Align::Right,
            pad_top: 1.0,
            pad_bottom: 1.0,
            rules: vec![Rule {
                edge: Edge::Above(last),
                weight: 0.8,
                colour: Colour::BLACK,
            }],
            ..Table::new(vec![55.0 * MILLIMETRE, 32.0 * MILLIMETRE], cells.collect())
        })
    }

    fn totals(&self) -> Vec<Flow> {
        let data = self.data;
        let mut rows = Vec::new();
        if let Some(subtotal) = &data.subtotal_ex_vat {
            rows.push(("Subtotal excl. VAT".to_owned(), subtotal.clone()));
        }
        if let Some(vat) = &data.vat_amount {
            rows.push((format!("VAT ({})", self.vat_label), vat.clone()));
        }
        rows.push((data.total_label.clone(), data.total.clone()));
        vec![Flow::Space(4.0 * MILLIMETRE), self.amounts(&rows)]
    }

    fn payments(&self) -> Vec<Flow> {
        if self.data.payments.is_empty() {
            return Vec::new();
        }
        vec![
            Flow::Space(2.0 * MILLIMETRE),
            self.amounts(&self.data.payments),
        ]
    }

    fn block(&self, name: &str, paragraphs: &[&str]) -> Vec<Flow> {
        let mut block = vec![Flow::text(name, self.heading)];
        block.extend(paragraphs.iter().map(|text| Flow::text(text, self.body)));
        block
    }

    fn note(&self) -> Vec<Flow> {
        filled(&self.data.note).map_or(Vec::new(), |note| self.block("Note", &[note]))
    }

    fn terms(&self) -> Vec<Flow> {
        let terms = &self.template.wording.of(self.data.kind).terms;
        if strip(terms).is_empty() {
            return Vec::new();
        }
        self.block("Terms", &[terms])
    }

    fn bank(&self) -> Vec<Flow> {
        let seller = self.seller;
        let (Some(bank), Some(account)) = (filled(&seller.bank_name), filled(&seller.bank_account))
        else {
            return Vec::new();
        };
        let mut detail = format!("{bank} · Account {account}");
        if let Some(branch) = filled(&seller.bank_branch_code) {
            detail.push_str(&format!(" · Branch {branch}"));
        }
        let reference = format!("Use {} as your payment reference.", self.data.number);
        let mut lines = vec![detail.as_str()];
        if self.data.payment_reference {
            lines.push(&reference);
        }
        self.block("Banking details", &lines)
    }
}

/// An empty text counts as absent.
fn filled(text: &Option<String>) -> Option<&str> {
    text.as_deref().filter(|text| !text.is_empty())
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use image::{DynamicImage, ImageFormat};
    use serde_json::Value;

    use super::{
        super::recording::{compare, drawn},
        *,
    };
    use crate::domain::{
        document_template::DocumentKind,
        printed_document::{DocumentLine, DocumentParty},
        text_enum::TextEnum,
    };

    fn text(value: &Value) -> String {
        value.as_str().unwrap_or_default().to_owned()
    }

    fn maybe(value: &Value) -> Option<String> {
        value.as_str().map(str::to_owned)
    }

    fn rows(value: &Value) -> Vec<Row> {
        let rows = value.as_array().unwrap().iter();
        rows.map(|row| (text(&row[0]), text(&row[1]))).collect()
    }

    fn data(value: &Value) -> DocumentData {
        let party = &value["party"];
        let lines = value["lines"].as_array().unwrap().iter();
        DocumentData {
            kind: DocumentKind::parse(&text(&value["kind"])).unwrap(),
            number: text(&value["number"]),
            issue_date: text(&value["issue_date"]),
            party: DocumentParty {
                label: text(&party["label"]),
                name: text(&party["name"]),
                address: maybe(&party["address"]),
                vat_number: maybe(&party["vat_number"]),
            },
            total: text(&value["total"]),
            subtotal_ex_vat: maybe(&value["subtotal_ex_vat"]),
            vat_amount: maybe(&value["vat_amount"]),
            vat_rate: maybe(&value["vat_rate"]).map(|rate| rate.parse().unwrap()),
            total_label: text(&value["total_label"]),
            lines: lines
                .map(|line| DocumentLine {
                    description: text(&line["description"]),
                    qty: text(&line["qty"]),
                    unit: text(&line["unit"]),
                    ex_vat: text(&line["ex_vat"]),
                    vat: text(&line["vat"]),
                    inc_vat: text(&line["inc_vat"]),
                    discount: maybe(&line["discount"]),
                    sku_ref: maybe(&line["sku_ref"]),
                })
                .collect(),
            amount_rows: rows(&value["amount_rows"]),
            details: rows(&value["details"]),
            served_by: maybe(&value["served_by"]),
            payments: rows(&value["payments"]),
            note: maybe(&value["note"]),
            unit_basis_note: maybe(&value["unit_basis_note"]),
            unit_header: text(&value["unit_header"]),
            status: value["status"].as_str().map(|status| match status {
                "paid" => DocumentStatus::Paid,
                "on_statement" => DocumentStatus::OnStatement,
                "credited" => DocumentStatus::Credited,
                _ => DocumentStatus::Void,
            }),
            payment_reference: value["payment_reference"] == true,
        }
    }

    fn logo(size: &Value) -> Option<Vec<u8>> {
        let side = |index: usize| u32::try_from(size[index].as_u64()?).ok();
        let mut file = Cursor::new(Vec::new());
        DynamicImage::new_rgb8(side(0)?, side(1)?)
            .write_to(&mut file, ImageFormat::Png)
            .unwrap();
        Some(file.into_inner())
    }

    fn seller(value: &Value, logo_size: &Value) -> SellerDetails {
        SellerDetails {
            name: text(&value["name"]),
            address: text(&value["address"]),
            vat_number: text(&value["vat_number"]),
            bank_name: maybe(&value["bank_name"]),
            bank_account: maybe(&value["bank_account"]),
            bank_branch_code: maybe(&value["bank_branch_code"]),
            logo: logo(logo_size),
            trading_name: maybe(&value["trading_name"]),
        }
    }

    /// Every document as ReportLab drew it, from `fixtures/documents.json`: the same strings,
    /// lines and boxes on the same pages, in the same fonts and colours and within a fiftieth of
    /// a point. `FO_DOCUMENTS` names a larger recording.
    #[test]
    fn documents_are_drawn_as_reportlab_drew_them() {
        let recorded = match std::env::var("FO_DOCUMENTS") {
            Ok(path) => std::fs::read_to_string(path).unwrap(),
            Err(_) => include_str!("fixtures/documents.json").to_owned(),
        };
        assert_document_recording(&recorded);
    }

    #[test]
    fn customer_document_glyphs_and_positions_match_reportlab() {
        assert_document_recording(include_str!("fixtures/documents-unicode.json"));
    }

    fn assert_document_recording(recorded: &str) {
        let cases: Vec<Value> = serde_json::from_str(recorded).unwrap();
        let (mut wrong, mut compared) = (Vec::new(), 0);
        for case in &cases {
            let name = text(&case["name"]);
            let template = DocumentTemplate::from_stored(&case["template"]).unwrap();
            let seller = seller(&case["seller"], &case["logo"]);
            let pdf = build(&data(&case["data"]), &template, &seller);
            if case["error"].is_string() {
                assert!(pdf.is_err(), "{name}: Python fails");
                continue;
            }
            let pdf = pdf.unwrap();
            if name.ends_with(" unicode") {
                let parsed = lopdf::Document::load_mem(&pdf).unwrap();
                let text = parsed.extract_text(&[1]).unwrap();
                for phrase in ["Synthetic Ωmega & Sons", "Synthetic printed α and ✓."] {
                    assert!(text.contains(phrase), "{name} lost {phrase}: {text}");
                }
                let fonts = parsed.get_page_fonts(parsed.get_pages()[&1]).unwrap();
                for font in fonts.values() {
                    let name = font.get(b"BaseFont").unwrap().as_name().unwrap();
                    if matches!(name, b"Symbol" | b"ZapfDingbats") {
                        assert!(
                            font.get(b"Encoding").is_err(),
                            "uses the native font encoding"
                        );
                    }
                }
            }
            let mine = drawn(&pdf);
            compared += compare(&name, &mine, &case["pages"], &mut wrong);
        }
        assert!(compared > 0);
        let shown: Vec<_> = wrong.iter().take(60).cloned().collect();
        assert!(
            wrong.is_empty(),
            "{} wrong of {compared}\n{}",
            wrong.len(),
            shown.join("\n")
        );
    }
}
