//! How a business prints its customer documents: tax invoice, quote, credit note, receipt.

use super::text::strip;
use std::ops::RangeInclusive;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;

pub const LOGO_HEIGHTS: RangeInclusive<i32> = 40..=120;
pub const MAX_FOOTER: usize = 500;
pub const MAX_TITLE: usize = 60;
pub const MAX_NUMBER_LABEL: usize = 40;
pub const MAX_TERMS: usize = 2000;

/// A `text_enum!` that can be read back from the saved template.
macro_rules! choice {
    ($(pub enum $name:ident { $($variant:ident = $text:literal),+ $(,)? })+) => {$(
        crate::text_enum! { pub enum $name: Literal { $($variant = $text),+ } }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(source: D) -> Result<Self, D::Error> {
                let text = String::deserialize(source)?;
                crate::domain::text_enum::TextEnum::parse(&text)
                    .ok_or_else(|| serde::de::Error::custom("unknown choice"))
            }
        }
    )+};
}

choice! {
    pub enum DocumentKind {
        Invoice = "invoice",
        Quote = "quote",
        CreditNote = "credit_note",
        Receipt = "receipt",
    }
    pub enum SectionKey {
        Parties = "parties",
        Lines = "lines",
        Totals = "totals",
        Notes = "notes",
        Payments = "payments",
        Bank = "bank",
        Terms = "terms",
    }
    pub enum LogoPosition { Left = "left", Centre = "centre", Right = "right" }
    pub enum DocumentFont { Sans = "sans", Serif = "serif", Mono = "mono" }
    pub enum Density { Comfortable = "comfortable", Compact = "compact" }
    pub enum TableHeader { Band = "band", Lines = "lines", Solid = "solid" }
}

const SECTIONS: [SectionKey; 7] = [
    SectionKey::Parties,
    SectionKey::Lines,
    SectionKey::Totals,
    SectionKey::Notes,
    SectionKey::Payments,
    SectionKey::Bank,
    SectionKey::Terms,
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct DocumentSection {
    pub key: SectionKey,
    #[serde(default = "yes")]
    pub visible: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct DocumentColumns {
    pub sku_ref: bool,
    pub discount: bool,
    pub line_vat: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct DocumentWording {
    pub title: String,
    pub number_label: String,
    #[serde(default)]
    pub terms: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct DocumentWordingSet {
    pub invoice: DocumentWording,
    pub quote: DocumentWording,
    pub credit_note: DocumentWording,
    pub receipt: DocumentWording,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct DocumentTemplate {
    pub logo_position: LogoPosition,
    /// In screen pixels of a page preview about 820 pixels wide.
    pub logo_height: i32,
    /// `#rrggbb`, lower case.
    pub accent_colour: String,
    pub font: DocumentFont,
    pub density: Density,
    pub table_header: TableHeader,
    /// Every section once, in printing order.
    pub sections: Vec<DocumentSection>,
    pub columns: DocumentColumns,
    pub wording: DocumentWordingSet,
    pub footer: String,
    pub show_trading_name: bool,
    pub paid_stamp: bool,
}

fn yes() -> bool {
    true
}

impl Default for DocumentColumns {
    fn default() -> Self {
        Self {
            sku_ref: true,
            discount: true,
            line_vat: true,
        }
    }
}

impl DocumentWording {
    fn new(title: &str, number_label: &str, terms: &str) -> Self {
        Self {
            title: title.into(),
            number_label: number_label.into(),
            terms: terms.into(),
        }
    }
}

impl Default for DocumentWordingSet {
    fn default() -> Self {
        Self {
            invoice: DocumentWording::new(
                "Tax invoice",
                "Invoice no.",
                "Payment is due by the due date shown.",
            ),
            quote: DocumentWording::new(
                "Quote",
                "Quote no.",
                "Prices are valid until the date shown and subject to stock availability.",
            ),
            credit_note: DocumentWording::new(
                "Credit note",
                "Credit note no.",
                "This credit note reduces the amount owing on the original tax invoice.",
            ),
            receipt: DocumentWording::new("Payment receipt", "Receipt no.", ""),
        }
    }
}

impl DocumentWordingSet {
    pub fn of(&self, kind: DocumentKind) -> &DocumentWording {
        match kind {
            DocumentKind::Invoice => &self.invoice,
            DocumentKind::Quote => &self.quote,
            DocumentKind::CreditNote => &self.credit_note,
            DocumentKind::Receipt => &self.receipt,
        }
    }
}

impl Default for DocumentTemplate {
    fn default() -> Self {
        Self {
            logo_position: LogoPosition::Right,
            logo_height: 72,
            accent_colour: DEFAULT_ACCENT.into(),
            font: DocumentFont::Sans,
            density: Density::Comfortable,
            table_header: TableHeader::Band,
            sections: with_missing_sections(Vec::new()),
            columns: DocumentColumns::default(),
            wording: DocumentWordingSet::default(),
            footer: "Thank you for your business.".into(),
            show_trading_name: false,
            paid_stamp: true,
        }
    }
}

pub const DEFAULT_ACCENT: &str = "#161616";

impl DocumentTemplate {
    /// The saved template. Keys of another release are ignored; `None` when a value is one
    /// this release refuses: a bad template must never stop a document from printing.
    pub fn from_stored(stored: &Value) -> Option<Self> {
        let mut template = Self::deserialize(stored).ok()?;
        template.accent_colour = template.accent_colour.to_lowercase();
        for wording in [
            &mut template.wording.invoice,
            &mut template.wording.quote,
            &mut template.wording.credit_note,
            &mut template.wording.receipt,
        ] {
            let within = |text: &str, most: usize| (1..=most).contains(&text.chars().count());
            let is_valid = within(&wording.title, MAX_TITLE)
                && within(&wording.number_label, MAX_NUMBER_LABEL)
                && wording.terms.chars().count() <= MAX_TERMS;
            wording.title = not_blank(&wording.title)?;
            wording.number_label = not_blank(&wording.number_label)?;
            if !is_valid {
                return None;
            }
        }
        let keys: Vec<SectionKey> = template
            .sections
            .iter()
            .map(|section| section.key)
            .collect();
        let is_valid = LOGO_HEIGHTS.contains(&template.logo_height)
            && is_colour(&template.accent_colour)
            && template.footer.chars().count() <= MAX_FOOTER
            && each_section_once(&keys);
        template.sections = with_missing_sections(template.sections);
        is_valid.then_some(template)
    }
}

pub fn is_colour(text: &str) -> bool {
    text.strip_prefix('#').is_some_and(|digits| {
        digits.len() == 6 && digits.bytes().all(|byte| byte.is_ascii_hexdigit())
    })
}

/// The text without its outer blanks, or `None` when nothing is left.
pub fn not_blank(text: &str) -> Option<String> {
    Some(strip(text).to_owned()).filter(|text| !text.is_empty())
}

pub fn each_section_once(keys: &[SectionKey]) -> bool {
    let count = |key| keys.iter().filter(|other| **other == key).count();
    SECTIONS.into_iter().all(|key| count(key) <= 1)
}

/// A section added in a later release shows, at the end, in templates saved before it.
pub fn with_missing_sections(mut sections: Vec<DocumentSection>) -> Vec<DocumentSection> {
    for key in SECTIONS {
        if !sections.iter().any(|section| section.key == key) {
            sections.push(DocumentSection { key, visible: true });
        }
    }
    sections
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_saved_template_is_read_leniently_but_never_with_a_bad_value() {
        let saved = serde_json::to_value(DocumentTemplate::default()).unwrap();
        let with = |name: &str, value: Value| {
            let mut changed = saved.clone();
            changed[name] = value;
            DocumentTemplate::from_stored(&changed)
        };
        assert_eq!(
            with("watermark", json!("x")),
            Some(DocumentTemplate::default())
        );
        assert_eq!(
            DocumentTemplate::from_stored(&json!({})),
            Some(DocumentTemplate::default())
        );
        let short = with("sections", json!([{"key": "terms", "visible": false}])).unwrap();
        assert_eq!(short.sections.len(), 7);
        assert_eq!(short.sections[0].key, SectionKey::Terms);
        assert!(!short.sections[0].visible && short.sections[1].visible);
        assert_eq!(
            with("accent_colour", json!("#0F62FE"))
                .unwrap()
                .accent_colour,
            "#0f62fe"
        );
        for (name, bad) in [
            ("logo_height", json!(5000)),
            ("accent_colour", json!("blue")),
            ("font", json!("comic")),
            ("footer", json!("x".repeat(501))),
            ("sections", json!([{"key": "lines"}, {"key": "lines"}])),
            (
                "wording",
                json!({"quote": {"title": " ", "number_label": "No"}}),
            ),
            ("wording", json!({"quote": {"title": "x"}})),
        ] {
            assert_eq!(with(name, bad.clone()), None, "{name} {bad}");
        }
    }
}
