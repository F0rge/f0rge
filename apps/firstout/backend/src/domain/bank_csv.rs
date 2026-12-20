//! Bank statements exported as CSV by South African banks.

use std::num::NonZeroU64;

use bigdecimal::{BigDecimal, RoundingMode, Zero};
use chrono::NaiveDate;
use rust_decimal::Decimal;

use super::{
    csv_reader::{decode, find_column, is_blank, rows},
    error::{Error, Result},
    text::{is_space, strip},
};

const DATE_HEADERS: [&str; 4] = ["date", "transaction date", "posting date", "value date"];
const DESCRIPTION_HEADERS: [&str; 4] = [
    "description",
    "narrative",
    "details",
    "transaction description",
];
const REFERENCE_HEADERS: [&str; 3] = ["reference", "ref", "transaction reference"];
const AMOUNT_HEADERS: [&str; 3] = ["amount", "transaction amount", "signed amount"];
const DEBIT_HEADERS: [&str; 3] = ["debit", "debit amount", "money out"];
const CREDIT_HEADERS: [&str; 3] = ["credit", "credit amount", "money in"];

/// The decimals a PostgreSQL `numeric` can have.
const POSTGRES_DECIMALS: i64 = 16_383;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BankCsvLine {
    pub transaction_date: NaiveDate,
    pub description: String,
    pub reference: Option<String>,
    /// Money in is positive.
    pub amount_zar: Decimal,
}

/// The four legacy CSV layouts accept an unpadded month or day, and a single
/// space before a one-digit day. CPython's year and some day digits may be Unicode.
pub fn parse_date(value: &str) -> Result<NaiveDate> {
    use super::bank_python_chars::decimal_digit;

    let text = strip(value);
    ['-', '/']
        .into_iter()
        .find_map(|separator| {
            let mut parts = text.split(separator);
            let (first, month, last) = (parts.next()?, parts.next()?, parts.next()?);
            if parts.next().is_some() {
                return None;
            }
            let (year, day) = if first.chars().count() == 4 {
                (first, last)
            } else {
                (last, first)
            };
            if year.chars().count() != 4 || !(1..=2).contains(&month.len()) || !is_digits(month) {
                return None;
            }
            let year = year.chars().try_fold(0, |acc, digit| {
                Some(10 * acc + decimal_digit(digit)? as i32)
            })?;
            let mut digits = day.chars();
            let day = match (digits.next(), digits.next(), digits.next()) {
                (Some(' ' | '0'), Some(digit @ '1'..='9'), None)
                | (Some(digit @ '1'..='9'), None, None) => digit.to_digit(10)?,
                (Some(tens @ '1'..='2'), Some(units), None) => {
                    10 * tens.to_digit(10)? + decimal_digit(units)?
                }
                (Some('3'), Some(digit @ '0'..='1'), None) => 30 + digit.to_digit(10)?,
                _ => return None,
            };
            (year > 0)
                .then(|| NaiveDate::from_ymd_opt(year, month.parse().ok()?, day))
                .flatten()
        })
        .ok_or_else(|| Error::validation(format!("Unrecognised date format: {value}")))
}

/// An amount as people and banks write it: `1 000,50`, `1,000.50`, `R 12`, `-5`, `(5.00)`.
/// Rounded to cents, halves to even. `None` when the separators make no sense.
pub fn parse_amount(value: &str) -> Option<Decimal> {
    let literal = amount_literal(value)?;
    let mut amount = cents(&literal.parse().ok()?, RoundingMode::HalfEven);
    // Python keeps the sign of a zero, and the journal preview shows it.
    amount.set_sign_negative(literal.starts_with('-'));
    Some(amount)
}

/// Rounds every digit once: a `Decimal` would first round what is past its 28 places. The
/// largest `Decimal` stands for an amount past it, which no column holds.
fn cents(amount: &BigDecimal, rounding: RoundingMode) -> Decimal {
    Decimal::from_str_exact(&amount.with_scale_round(2, rounding).to_plain_string())
        .unwrap_or(Decimal::MAX)
}

fn amount_literal(value: &str) -> Option<String> {
    let text = strip(value).replace(['\u{a0}', '\u{202f}'], " ");
    let in_brackets = text
        .strip_prefix('(')
        .and_then(|inner| inner.strip_suffix(')'));
    let (negative, text) = match in_brackets {
        Some(inner) => (true, strip(inner)),
        None => match text.strip_prefix('-') {
            Some(rest) => (true, rest.trim_start_matches(is_space)),
            None => (
                false,
                text.strip_prefix('+')
                    .unwrap_or(&text)
                    .trim_start_matches(is_space),
            ),
        },
    };
    let text = text
        .strip_prefix('R')
        .unwrap_or(text)
        .trim_start_matches(is_space);
    let mut amount = plain_number(text)?;
    if negative {
        amount.insert(0, '-');
    }
    Some(amount)
}

/// The digits with a decimal point, when the text is a number with a point or else one with a
/// decimal comma. `1,000` is a thousand.
fn plain_number(text: &str) -> Option<String> {
    let (whole, fraction) = match text.split_once('.') {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (text, None),
    };
    let is_whole = |whole: &str, separator: char| {
        is_digits(whole) || is_grouped(whole, ' ') || is_grouped(whole, separator)
    };
    if is_whole(whole, ',') && fraction.is_none_or(is_digits) {
        return Some(text.replace([' ', ','], ""));
    }
    let (whole, fraction) = text.rsplit_once(',')?;
    if is_whole(whole, '.') && is_digits(fraction) && fraction.len() <= 2 {
        return Some(format!("{}.{fraction}", whole.replace([' ', '.'], "")));
    }
    None
}

fn is_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

/// `1 000 000`: at least two groups, all but the first of exactly three digits.
fn is_grouped(text: &str, separator: char) -> bool {
    let mut groups = text.split(separator);
    let first = groups.next().unwrap_or_default();
    let mut rest = groups.peekable();
    is_digits(first)
        && first.len() <= 3
        && rest.peek().is_some()
        && rest.all(|group| is_digits(group) && group.len() == 3)
}

fn row_amount(value: &str, row: usize) -> Result<BigDecimal> {
    amount_literal(value)
        .and_then(|literal| literal.parse().ok())
        .ok_or_else(|| {
            Error::validation(format!("Row {row}: invalid amount {}", python_repr(value)))
        })
}

// Python constructs the operands exactly. Only the subtraction rounds to the
// 28-significant-digit context. A signed Amount column bypasses this step.
fn statement_net(credit: BigDecimal, debit: BigDecimal) -> BigDecimal {
    const PRECISION: NonZeroU64 = NonZeroU64::new(28).unwrap();
    let net = credit - debit;
    if net.digits() > PRECISION.get() {
        net.with_precision_round(PRECISION, RoundingMode::HalfEven)
    } else {
        net
    }
}

/// Text in quotes as Python's `repr` shows it.
fn python_repr(text: &str) -> String {
    let quote = if text.contains('\'') && !text.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut shown = String::from(quote);
    for ch in text.chars() {
        match ch {
            '\\' => shown.push_str("\\\\"),
            '\n' => shown.push_str("\\n"),
            '\r' => shown.push_str("\\r"),
            '\t' => shown.push_str("\\t"),
            '"' | '\'' if ch != quote => shown.push(ch),
            // Rust and Python call the same characters printable.
            _ if ch.escape_debug().count() == 1 => shown.push(ch),
            '"' | '\'' => shown.extend(['\\', ch]),
            _ => shown.push_str(&match u32::from(ch) {
                code @ 0..=0xff => format!("\\x{code:02x}"),
                code @ 0x100..=0xffff => format!("\\u{code:04x}"),
                code => format!("\\U{code:08x}"),
            }),
        }
    }
    shown.push(quote);
    shown
}

/// Reads a statement. The columns are found by name; amounts come signed in one column or as
/// a debit and a credit.
///
/// Text that is not UTF-8 is an internal error, as in Python, where nothing catches it.
pub fn parse_bank_csv(content: &[u8]) -> Result<Vec<BankCsvLine>> {
    let text = decode(content).ok_or_else(|| Error::internal("The bank CSV is not UTF-8"))?;
    let rows = rows(text)?;
    let (headers, rows) = rows
        .split_first()
        .ok_or_else(|| Error::validation("CSV file is empty"))?;
    let column = |aliases: &[&str]| find_column(headers, aliases);
    let date =
        column(&DATE_HEADERS).ok_or_else(|| Error::validation("CSV must include a Date column"))?;
    let description = column(&DESCRIPTION_HEADERS)
        .ok_or_else(|| Error::validation("CSV must include a Description column"))?;
    let reference = column(&REFERENCE_HEADERS);
    let (amount, debit, credit) = (
        column(&AMOUNT_HEADERS),
        column(&DEBIT_HEADERS),
        column(&CREDIT_HEADERS),
    );
    if amount.is_none() && (debit.is_none() || credit.is_none()) {
        return Err(Error::validation(
            "CSV must include either a signed Amount column or Debit and Credit columns",
        ));
    }
    let last = [
        Some(date),
        Some(description),
        reference,
        amount,
        debit,
        credit,
    ]
    .into_iter()
    .flatten()
    .max()
    .unwrap_or_default();

    let mut lines = Vec::new();
    for (row, number) in rows.iter().zip(2..) {
        if is_blank(row) {
            continue;
        }
        // Some bank exports end every row with a comma. Only real extra cells are an error:
        // an unquoted "1000,50" splits into two cells and would otherwise be read as 1000.
        let mut row = row.as_slice();
        while let [rest @ .., cell] = row
            && row.len() > headers.len()
            && strip(cell).is_empty()
        {
            row = rest;
        }
        if row.len() > headers.len() {
            return Err(Error::validation(format!(
                "Row {number}: too many columns: {}",
                row.join(", ")
            )));
        }
        if row.len() <= last {
            return Err(Error::validation(format!(
                "Row {number}: not enough columns"
            )));
        }
        let cell = |column: usize| row.get(column).map(String::as_str).unwrap_or_default();

        let transaction_date = parse_date(cell(date))?;
        let description = strip(cell(description));
        if description.is_empty() {
            return Err(Error::validation(format!(
                "Row {number}: description is required"
            )));
        }
        let reference = reference
            .map(|column| strip(cell(column)))
            .filter(|text| !text.is_empty());
        let side = |column: Option<usize>| match column.map(cell) {
            Some(text) if !strip(text).is_empty() => row_amount(text, number),
            _ => Ok(BigDecimal::zero()),
        };
        let amount_zar = match amount {
            Some(column) => row_amount(cell(column), number)?,
            None => {
                let (debit, credit) = (side(debit)?, side(credit)?);
                if debit > BigDecimal::zero() && credit > BigDecimal::zero() {
                    return Err(Error::validation(format!(
                        "Row {number}: both debit and credit are set"
                    )));
                }
                statement_net(credit, debit)
            }
        };
        if amount_zar.is_zero() {
            return Err(Error::validation(format!(
                "Row {number}: amount must be non-zero"
            )));
        }
        // Python fails to save such an amount: its database driver cannot send it.
        if amount_zar.fractional_digit_count() > POSTGRES_DECIMALS {
            return Err(Error::validation(format!(
                "Row {number}: the amount has too many decimals"
            )));
        }
        // The replay key and the numeric(14,2) column both round halves up. An amount too
        // large stays too large for the column: as in Python, the rows after it are read
        // first and then saving the statement fails.
        let amount_zar = cents(&amount_zar, RoundingMode::HalfUp);
        lines.push(BankCsvLine {
            transaction_date,
            description: description.to_owned(),
            reference: reference.map(str::to_owned),
            amount_zar,
        });
    }
    if lines.is_empty() {
        return Err(Error::validation("CSV contains no transaction rows"));
    }
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refusal(csv: &str) -> String {
        parse_bank_csv(csv.as_bytes()).unwrap_err().to_string()
    }

    #[test]
    fn test_bank_amount_formats() {
        for (text, amount) in [
            ("1 000,50", "1000.50"),
            ("1000,50", "1000.50"),
            ("1000,5", "1000.50"),
            ("1.000,50", "1000.50"),
            ("R 1 000,50", "1000.50"),
            ("-1 000,50", "-1000.50"),
            ("(1 000,50)", "-1000.50"),
            ("1\u{202f}000,50", "1000.50"),
            ("1,000.50", "1000.50"),
            ("1,000,000.00", "1000000.00"),
            ("1000.50", "1000.50"),
            ("1 000.50", "1000.50"),
            ("1,000", "1000"),
        ] {
            let expected: BigDecimal = amount.parse().unwrap();
            assert_eq!(parse_amount(text), amount.parse().ok(), "{text:?}");
            assert_eq!(row_amount(text, 2).unwrap(), expected, "{text:?}");
        }
    }

    #[test]
    fn test_invalid_bank_amount_identifies_row_and_text() {
        for text in [
            "1 00,50", "1,23,456", "1000,001", "1.00,50", "NaN", "Infinity", "1e3", "(-100)",
        ] {
            assert_eq!(
                row_amount(text, 3).unwrap_err().to_string(),
                format!("Row 3: invalid amount '{text}'")
            );
        }
    }

    #[test]
    fn test_trailing_empty_cells_are_ignored_but_a_split_amount_is_refused() {
        let lines =
            parse_bank_csv(b"Date,Description,Amount\n2026-12-01,Bank fee,-5.00,,\n").unwrap();
        let amounts: Vec<String> = lines
            .iter()
            .map(|line| line.amount_zar.to_string())
            .collect();
        assert_eq!(amounts, ["-5.00"]);
        let refused = refusal("Date,Description,Amount\n2026-12-01,Deposit,1000,50\n");
        assert!(refused.starts_with("Row 2: too many columns"), "{refused}");
    }

    #[test]
    fn debit_and_credit_columns_make_one_signed_amount() {
        let lines = parse_bank_csv(
            b"\xef\xbb\xbfPosting Date,Details,Ref,Money out,Money in\n\
              01/12/2026, Rent ,,\"1 200,00\",\n\n3-12-2026,Deposit,INV-1,,50\n",
        )
        .unwrap();
        let shown: Vec<String> = lines.iter().map(|line| format!("{line:?}")).collect();
        assert_eq!(
            shown,
            [
                r#"BankCsvLine { transaction_date: 2026-12-01, description: "Rent", reference: None, amount_zar: -1200.00 }"#,
                r#"BankCsvLine { transaction_date: 2026-12-03, description: "Deposit", reference: Some("INV-1"), amount_zar: 50.00 }"#,
            ]
        );
    }

    /// Python answers 500 from 16 384 decimals on, for a difference after rounding it to 28 digits.
    #[test]
    fn decimals_postgres_cannot_keep_are_refused() {
        let parse = |csv: String| parse_bank_csv(csv.as_bytes()).map(|lines| lines[0].amount_zar);
        let signed = |cell: &str| parse(format!("Date,Details,Amount\n2026-12-01,Fee,{cell}\n"));
        let sides = |cell: &str| {
            parse(format!(
                "Date,Details,Debit,Credit\n2026-12-01,Fee,,{cell}\n"
            ))
        };
        let one = |places: usize| format!("1.{}", "0".repeat(places));
        assert_eq!(signed(&one(16_383)).unwrap(), Decimal::ONE);
        assert_eq!(sides(&one(16_384)).unwrap(), Decimal::ONE);
        for refused in [
            signed(&one(16_384)),
            sides(&format!("0.{}1", "0".repeat(16_383))),
        ] {
            assert_eq!(
                refused.unwrap_err().to_string(),
                "Row 2: the amount has too many decimals"
            );
        }
    }

    #[test]
    fn unusable_statements_say_why() {
        for (csv, reason) in [
            ("", "CSV file is empty"),
            ("Description,Amount\n", "CSV must include a Date column"),
            ("Date,Amount\n", "CSV must include a Description column"),
            (
                "Date,Details,Debit\n",
                "CSV must include either a signed Amount column or Debit and Credit columns",
            ),
            (
                "Date,Details,Amount\n,,\n",
                "CSV contains no transaction rows",
            ),
            (
                "Date,Details,Amount\n2026-01-01,x\n",
                "Row 2: not enough columns",
            ),
            (
                "Date,Details,Amount\n2026-01-01, ,1\n",
                "Row 2: description is required",
            ),
            (
                "Date,Details,Amount\n\n2026-01-01,x,0\n",
                "Row 3: amount must be non-zero",
            ),
            (
                "Date,Details,Amount\n1 Jan,x,1\n",
                "Unrecognised date format: 1 Jan",
            ),
            (
                "Date,Details,Debit,Credit\n2026-01-01,x,1,1\n",
                "Row 2: both debit and credit are set",
            ),
        ] {
            assert_eq!(refusal(csv), reason, "{csv:?}");
        }
        assert!(matches!(parse_bank_csv(b"\xff"), Err(Error::Internal(_))));
    }

    /// Python's `strptime` with the four formats.
    #[test]
    fn dates_need_a_four_digit_year() {
        for text in ["2026-9-1", " 01/09/2026 ", "1-9-2026", "2026/09/01"] {
            assert_eq!(
                parse_date(text).unwrap().to_string(),
                "2026-09-01",
                "{text}"
            );
        }
        for text in [
            "01/09/26",
            "2026-13-01",
            "2026-02-30",
            "0000-01-01",
            "2026-001-01",
            "01/09-2026",
            "20260901",
            "+026-01-01",
        ] {
            assert!(parse_date(text).is_err(), "{text}");
        }
    }

    /// Expected values from Python.
    #[test]
    fn text_is_quoted_like_python() {
        for (text, shown) in [
            ("1\u{202f}00", r"'1\u202f00'"),
            ("a'b", "\"a'b\""),
            ("a'b\"c", "'a\\'b\"c'"),
            ("\t\\é", r"'\t\\é'"),
            ("\u{7f}\u{200b}", r"'\x7f\u200b'"),
        ] {
            assert_eq!(python_repr(text), shown);
        }
    }
}
