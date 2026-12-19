//! Comparing a PDF with a recording of the one Python drew. For tests.

use serde_json::{Value, json};

use super::{Font, string_width};
use crate::domain::document_template::is_colour;

/// What was drawn on each page, as the recorder of the Python documents writes it.
pub fn drawn(pdf: &[u8]) -> Vec<Vec<Value>> {
    let pdf = lopdf::Document::load_mem(pdf).unwrap();
    let page = |id: lopdf::ObjectId| {
        let fonts = pdf.get_page_fonts(id).unwrap();
        let content = lopdf::content::Content::decode(&pdf.get_page_content(id)).unwrap();
        let (mut font, mut size, mut at, mut spacing) = (String::new(), 0.0, (0.0, 0.0), 0.0);
        let (mut fill, mut stroke, mut weight) = (String::new(), String::new(), 0.0);
        let (mut path, mut found) = (Vec::new(), Vec::new());
        for one in content.operations {
            let floats = one
                .operands
                .iter()
                .filter_map(|value| value.as_float().ok());
            let numbers: Vec<f64> = floats.map(f64::from).collect();
            let hex = || {
                let parts = numbers.iter().map(|part| (part * 255.0).round() as u8);
                parts.fold("#".to_owned(), |text, part| format!("{text}{part:02x}"))
            };
            match one.operator.as_str() {
                "Tf" => {
                    let name = fonts[one.operands[0].as_name().unwrap()];
                    let name = name.get(b"BaseFont").and_then(lopdf::Object::as_name);
                    font = String::from_utf8(name.unwrap().to_vec()).unwrap();
                    size = numbers[0];
                }
                "Td" => at = (numbers[0], numbers[1]),
                "Tm" => at = (numbers[4], numbers[5]),
                "Tw" => spacing = numbers[0],
                "rg" => fill = hex(),
                "RG" => stroke = hex(),
                "w" => weight = numbers[0],
                "m" => path = numbers,
                "l" => path.extend(numbers),
                "re" => found.push(json!(["rect", numbers, fill])),
                "S" => found.push(json!(["line", path, weight, stroke])),
                "cm" => {
                    let [wide, _, _, high, x, y] = numbers[..] else {
                        panic!("not a matrix: {numbers:?}")
                    };
                    found.push(json!(["image", [x, y, wide, high]]));
                }
                "Tj" | "TJ" => {
                    let string = match &one.operands[0] {
                        lopdf::Object::Array(parts) => parts
                            .iter()
                            .filter_map(|item| item.as_str().ok())
                            .flatten()
                            .copied()
                            .collect(),
                        string => string.as_str().unwrap().to_vec(),
                    };
                    let string: String = string.into_iter().map(printpdf::win_ansi_char).collect();
                    let visible = string.trim_matches(' ');
                    if !visible.trim().is_empty() {
                        let leading = string.len() - string.trim_start_matches(' ').len();
                        let blank = Font::from_id(&font)
                            .map_or(0.0, |font| string_width(" ", font, size as f32));
                        let x = at.0 + f64::from(blank) * leading as f64 + spacing * leading as f64;
                        found.push(json!(["text", x, at.1, font, size, fill, spacing, visible]));
                    }
                }
                _ => {}
            }
        }
        found
    };
    pdf.get_pages().into_values().map(page).collect()
}

/// The numbers and the words of one drawn thing. A colour counts as numbers: the recorder
/// may round a half the other way.
fn parts(item: &Value) -> (Vec<f64>, Vec<String>) {
    let (mut numbers, mut words) = (Vec::new(), Vec::new());
    for part in item.as_array().unwrap() {
        match part {
            Value::Array(inner) => numbers.extend(inner.iter().filter_map(Value::as_f64)),
            Value::Number(number) => numbers.extend(number.as_f64()),
            Value::String(colour) if is_colour(colour) => {
                let part = |at: usize| u32::from_str_radix(&colour[at..at + 2], 16).unwrap();
                numbers.extend([1, 3, 5].map(|at| f64::from(part(at)) / 100.0));
            }
            other => words.push(other.as_str().unwrap_or_default().to_owned()),
        }
    }
    (numbers, words)
}

/// Adds what is missing, extra or elsewhere to `wrong`. Returns how many things were compared.
/// Positions may differ by a fiftieth of a point; the order on a page does not count.
pub fn compare(name: &str, mine: &[Vec<Value>], pages: &Value, wrong: &mut Vec<String>) -> usize {
    let pages = pages.as_array().unwrap();
    if mine.len() != pages.len() {
        wrong.push(format!("{name}: {} pages for {}", mine.len(), pages.len()));
        return 0;
    }
    let mut compared = 0;
    for (number, (mine, page)) in mine.iter().zip(pages).enumerate() {
        let mut mine: Vec<_> = mine.iter().map(parts).collect();
        for item in page.as_array().unwrap().iter().map(parts) {
            compared += 1;
            let near = |(a, b): (&f64, &f64)| (a - b).abs() < 0.02;
            let same = |other: &(Vec<f64>, Vec<String>)| {
                other.1 == item.1
                    && other.0.len() == item.0.len()
                    && other.0.iter().zip(&item.0).all(near)
            };
            match mine.iter().position(same) {
                Some(index) => drop(mine.remove(index)),
                None => wrong.push(format!("{name} page {}: no {item:?}", number + 1)),
            }
        }
        let extra = |item| format!("{name} page {}: extra {item:?}", number + 1);
        wrong.extend(mine.iter().map(extra));
    }
    compared
}
