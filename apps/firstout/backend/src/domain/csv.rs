//! One CSV writer for every export a person opens in a spreadsheet.

use chrono::NaiveDate;
use rust_decimal::Decimal;

/// A spreadsheet runs a cell starting with one of these as a formula.
const FORMULA_START: [char; 6] = ['=', '+', '-', '@', '\t', '\r'];

/// One cell. Typed text is made safe; numbers and dates are written as they are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cell {
    Text(String),
    Value(String),
}

impl From<&str> for Cell {
    fn from(text: &str) -> Self {
        Self::Text(text.to_owned())
    }
}

impl From<String> for Cell {
    fn from(text: String) -> Self {
        Self::Text(text)
    }
}

macro_rules! values {
    ($($name:ty),+) => {$(
        impl From<$name> for Cell {
            fn from(value: $name) -> Self {
                Self::Value(value.to_string())
            }
        }
    )+};
}

values!(i32, i64, usize, Decimal, NaiveDate, uuid::Uuid);

/// `None` is an empty cell.
impl<T: Into<Cell>> From<Option<T>> for Cell {
    fn from(value: Option<T>) -> Self {
        value.map_or_else(|| Self::Value(String::new()), Into::into)
    }
}

/// Prefixes an apostrophe to typed text a spreadsheet would read as a formula. Text that is
/// only a number, such as `-12.50`, stays.
pub fn safe_text(text: &str) -> String {
    if text.starts_with(FORMULA_START) && !is_plain_number(text) {
        format!("'{text}")
    } else {
        text.to_owned()
    }
}

/// `-?\d+(\.\d+)?`
fn is_plain_number(text: &str) -> bool {
    let digits = |part: &str| !part.is_empty() && part.chars().all(char::is_numeric);
    let number = text.strip_prefix('-').unwrap_or(text);
    match number.split_once('.') {
        Some((whole, fraction)) => digits(whole) && digits(fraction),
        None => digits(number),
    }
}

/// Builds a file in the format of Python's `csv.writer`: commas, `\r\n`, quotes where needed.
#[derive(Debug, Default)]
pub struct CsvWriter {
    text: String,
}

impl CsvWriter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn row(&mut self, cells: impl IntoIterator<Item = Cell>) {
        let cells: Vec<String> = cells
            .into_iter()
            .map(|cell| match cell {
                Cell::Text(text) => quoted(&safe_text(&text)),
                Cell::Value(text) => quoted(&text),
            })
            .collect();
        match cells.as_slice() {
            // A lone empty cell would read back as an empty row.
            [only] if only.is_empty() => self.text.push_str("\"\""),
            _ => self.text.push_str(&cells.join(",")),
        }
        self.text.push_str("\r\n");
    }

    pub fn finish(self) -> String {
        self.text
    }
}

fn quoted(text: &str) -> String {
    if text.contains([',', '"', '\r', '\n']) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_safe_cell_neutralises_formulas_but_keeps_numbers() {
        assert_eq!(
            safe_text("=HYPERLINK(\"http://x\",\"y\")"),
            "'=HYPERLINK(\"http://x\",\"y\")"
        );
        assert_eq!(safe_text("+27 82 000"), "'+27 82 000");
        assert_eq!(safe_text("@SUM(A1)"), "'@SUM(A1)");
        assert_eq!(safe_text("-cmd"), "'-cmd");
        assert_eq!(safe_text("\tX"), "'\tX");
        assert_eq!(safe_text("\rX"), "'\rX");
        assert_eq!(safe_text("-125.50"), "-125.50");
        assert_eq!(safe_text("12"), "12");
        let mut numbers = CsvWriter::new();
        numbers.row([Cell::from(-3), "x".into()]);
        assert_eq!(numbers.finish(), "-3,x\r\n");
        assert_eq!(safe_text("Rent = R10"), "Rent = R10");
    }

    /// The expected text is what Python's `csv.writer` gives for these rows.
    #[test]
    fn rows_are_written_as_python_writes_them() {
        let mut file = CsvWriter::new();
        let amount: Decimal = "2.50".parse().unwrap();
        file.row([
            Cell::from("a,b"),
            "q\"x".into(),
            "line\nbreak".into(),
            None::<String>.into(),
            amount.into(),
            "".into(),
            " x ".into(),
        ]);
        file.row([]);
        file.row([Cell::from("")]);
        file.row([Cell::from("x")]);
        assert_eq!(
            file.finish(),
            "\"a,b\",\"q\"\"x\",\"line\nbreak\",,2.50,, x \r\n\r\n\"\"\r\nx\r\n"
        );
    }
}
