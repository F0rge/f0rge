//! Payroll journals exported as CSV by SimplePay.

use std::collections::BTreeMap;

use chrono::{Datelike, NaiveDate};
use rust_decimal::Decimal;
use serde::Serialize;
use utoipa::ToSchema;

use super::{
    bank_csv::{parse_amount, parse_date},
    csv_reader::{decode, find_column, is_blank, rows},
    error::{Error, Result},
    journals::is_one_sided,
    money::{HALF_EVEN, quantize},
    text::strip,
};

const DATE_HEADERS: [&str; 2] = ["date", "transaction date"];
const NARRATION_HEADERS: [&str; 3] = ["narration", "description", "memo"];
const ACCOUNT_HEADERS: [&str; 3] = ["account", "account code", "code"];
const DEBIT_HEADERS: [&str; 2] = ["debit", "debit amount"];
const CREDIT_HEADERS: [&str; 2] = ["credit", "credit amount"];

pub const DEFAULT_NARRATION: &str = "SimplePay import";
pub const SIMPLEPAY_SOURCE: &str = "import:simplepay";

/// A problem with one row of the file, or with the whole of it (row 0).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = JournalImportRowError)]
pub struct RowError {
    pub row: i64,
    pub message: String,
}

impl RowError {
    pub fn new(row: i64, message: impl Into<String>) -> Self {
        Self {
            row,
            message: message.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalCsvLine {
    pub row: i64,
    pub entry_date: Option<NaiveDate>,
    pub narration: String,
    pub account_code: String,
    pub debit_zar: Decimal,
    pub credit_zar: Decimal,
}

/// The rows of one date: one journal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalCsvGroup {
    pub entry_date: NaiveDate,
    pub narration: String,
    pub lines: Vec<JournalCsvLine>,
    pub debit_total: Decimal,
    pub credit_total: Decimal,
}

/// Adds cents up. Python starts from zero, so its total never is a negative zero.
fn total(amounts: impl Iterator<Item = Decimal>) -> Decimal {
    let mut total = quantize(amounts.sum(), 2, HALF_EVEN);
    if total.is_zero() {
        total.set_sign_positive(true);
    }
    total
}

impl JournalCsvGroup {
    fn new(entry_date: NaiveDate, lines: Vec<JournalCsvLine>) -> Self {
        Self {
            entry_date,
            narration: first_narration(&lines),
            debit_total: total(lines.iter().map(|line| line.debit_zar)),
            credit_total: total(lines.iter().map(|line| line.credit_zar)),
            lines,
        }
    }

    fn is_balanced(&self) -> bool {
        self.debit_total == self.credit_total
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalCsv {
    pub lines: Vec<JournalCsvLine>,
    /// Oldest first.
    pub groups: Vec<JournalCsvGroup>,
    pub errors: Vec<RowError>,
    /// The totals of the rows that are a debit or a credit.
    pub debit_total: Decimal,
    pub credit_total: Decimal,
    pub entry_date: Option<NaiveDate>,
    pub narration: String,
}

impl JournalCsv {
    pub fn is_balanced(&self) -> bool {
        self.lines.len() >= 2
            && self.debit_total == self.credit_total
            && self
                .groups
                .iter()
                .all(|group| group.is_balanced() && group.lines.len() >= 2)
    }
}

/// `1 Sep 2026`.
pub fn day_label(day: NaiveDate) -> String {
    format!("{} {}", day.day(), day.format("%b %Y"))
}

fn first_narration(lines: &[JournalCsvLine]) -> String {
    let named = lines.iter().find(|line| !line.narration.is_empty());
    named.map_or_else(
        || DEFAULT_NARRATION.to_owned(),
        |line| line.narration.clone(),
    )
}

struct Columns {
    date: usize,
    narration: usize,
    account: usize,
    debit: usize,
    credit: usize,
}

impl Columns {
    fn find(headers: &[String]) -> Result<Self> {
        let column = |aliases: &[&str], missing: &str| {
            find_column(headers, aliases).ok_or_else(|| Error::validation(missing))
        };
        const AMOUNTS: &str = "CSV must include Debit and Credit columns";
        Ok(Self {
            date: column(&DATE_HEADERS, "CSV must include a Date column")?,
            narration: column(&NARRATION_HEADERS, "CSV must include a Narration column")?,
            account: column(&ACCOUNT_HEADERS, "CSV must include an Account column")?,
            debit: column(&DEBIT_HEADERS, AMOUNTS)?,
            credit: column(&CREDIT_HEADERS, AMOUNTS)?,
        })
    }
}

/// Reads the file and lists every problem in it. Only a file without the needed columns, or
/// one that is not text, is refused outright.
pub fn parse_journal_csv(content: &[u8]) -> Result<JournalCsv> {
    let text = decode(content).ok_or_else(|| Error::validation("CSV file is unreadable"))?;
    let rows = rows(text)?;
    let (headers, rows) = rows
        .split_first()
        .ok_or_else(|| Error::validation("CSV file is empty"))?;
    let columns = Columns::find(headers)?;

    let (mut lines, mut errors) = (Vec::new(), Vec::new());
    for (row, number) in rows.iter().zip(2..) {
        if !is_blank(row) {
            lines.push(parse_row(number, row, &columns, &mut errors));
        }
    }
    // Python cannot round more than 28 digits to cents: it fails on such an amount or total.
    let largest = Decimal::from_i128_with_scale(10_i128.pow(28) - 1, 2);
    let mut room = [largest; 2];
    for line in &lines {
        for (room, amount) in room.iter_mut().zip([line.debit_zar, line.credit_zar]) {
            if amount.abs() > *room {
                return Err(Error::validation(format!(
                    "Row {}: the amount is too large",
                    line.row
                )));
            }
            *room -= amount.abs();
        }
    }
    let counted = || {
        lines
            .iter()
            .filter(|line| is_one_sided(line.debit_zar, line.credit_zar))
    };
    let mut parsed = JournalCsv {
        groups: group_by_date(&lines),
        debit_total: total(counted().map(|line| line.debit_zar)),
        credit_total: total(counted().map(|line| line.credit_zar)),
        entry_date: lines.iter().find_map(|line| line.entry_date),
        // A row that spells out the default does not count as a name for the file.
        narration: lines
            .iter()
            .map(|line| line.narration.as_str())
            .find(|text| !text.is_empty() && *text != DEFAULT_NARRATION)
            .unwrap_or(DEFAULT_NARRATION)
            .to_owned(),
        lines,
        errors,
    };
    let problems = whole_file_problems(&parsed);
    let problems = problems
        .into_iter()
        .map(|message| RowError::new(0, message));
    parsed.errors.extend(problems);
    Ok(parsed)
}

fn whole_file_problems(parsed: &JournalCsv) -> Vec<String> {
    let mut problems = Vec::new();
    if parsed.groups.len() > 1 {
        // A payroll file can hold several pay dates: one journal per date, each balanced.
        for group in &parsed.groups {
            let day = day_label(group.entry_date);
            if group.lines.len() < 2 {
                problems.push(format!("Rows dated {day} need at least two lines"));
            }
            if !group.is_balanced() {
                problems.push(format!("Rows dated {day} do not balance"));
            }
        }
        return problems;
    }
    if parsed.lines.len() < 2 {
        problems.push("Journal must have at least two lines".to_owned());
    }
    if parsed.debit_total != parsed.credit_total {
        problems.push("Journal entry must balance".to_owned());
    }
    problems
}

fn group_by_date(lines: &[JournalCsvLine]) -> Vec<JournalCsvGroup> {
    let mut by_date: BTreeMap<NaiveDate, Vec<JournalCsvLine>> = BTreeMap::new();
    for line in lines {
        if let Some(date) = line.entry_date {
            by_date.entry(date).or_default().push(line.clone());
        }
    }
    by_date
        .into_iter()
        .map(|(date, lines)| JournalCsvGroup::new(date, lines))
        .collect()
}

fn parse_row(
    number: i64,
    row: &[String],
    columns: &Columns,
    errors: &mut Vec<RowError>,
) -> JournalCsvLine {
    // A short row reads as blank cells.
    let cell = |column: usize| row.get(column).map_or("", |cell| strip(cell));
    let mut refuse = |message: String| errors.push(RowError::new(number, message));

    let date = cell(columns.date);
    let entry_date = if date.is_empty() {
        refuse("date is required".to_owned());
        None
    } else {
        parse_date(date)
            .map_err(|error| refuse(error.to_string()))
            .ok()
    };
    let account_code = cell(columns.account);
    if account_code.is_empty() {
        refuse("account code is required".to_owned());
    }
    let mut amount = |text: &str| {
        let value = if text.is_empty() {
            Decimal::ZERO
        } else {
            parse_amount(text).unwrap_or_else(|| {
                refuse(format!("Invalid amount: {text}"));
                Decimal::ZERO
            })
        };
        quantize(value, 2, HALF_EVEN)
    };
    let debit_zar = amount(cell(columns.debit));
    let credit_zar = amount(cell(columns.credit));
    if !is_one_sided(debit_zar, credit_zar) {
        refuse("Each line must be debit or credit, not both".to_owned());
    }
    JournalCsvLine {
        row: number,
        entry_date,
        narration: cell(columns.narration).to_owned(),
        account_code: account_code.to_owned(),
        debit_zar,
        credit_zar,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "Transaction Date,Memo,Code,Debit,Credit\n";

    fn parse(rows: &str) -> JournalCsv {
        parse_journal_csv(format!("{HEADER}{rows}").as_bytes()).unwrap()
    }

    fn problems(parsed: &JournalCsv) -> Vec<(i64, &str)> {
        let errors = parsed.errors.iter();
        errors
            .map(|error| (error.row, error.message.as_str()))
            .collect()
    }

    #[test]
    fn one_date_is_one_journal_named_by_the_first_narration() {
        let parsed = parse("01/09/2026,,5000,\"1 000,005\",\n\n2026-09-01,Pay,1100,,1000\n");
        assert_eq!(
            problems(&parsed),
            [
                (2, "Invalid amount: 1 000,005"),
                (2, "Each line must be debit or credit, not both"),
                (0, "Journal entry must balance")
            ]
        );
        assert_eq!(parsed.credit_total.to_string(), "1000.00");
        assert_eq!(parsed.debit_total.to_string(), "0.00");
        assert_eq!(parsed.narration, "Pay");
        assert_eq!(parsed.lines[1].row, 4);

        // Halves go to the even cent here, unlike in journals typed by hand.
        let parsed = parse("2026-09-01,,5000,10.005,\n2026-09-01,,1100,,10.00");
        assert_eq!(problems(&parsed), []);
        assert!(parsed.is_balanced());
        assert_eq!(parsed.groups[0].narration, DEFAULT_NARRATION);
    }

    #[test]
    fn amounts_and_totals_past_28_digits_are_refused() {
        let (most, half) = (
            format!("{}.99", "9".repeat(26)),
            format!("6{}", "0".repeat(25)),
        );
        let file = |rows: &str| parse_journal_csv(format!("{HEADER}{rows}").as_bytes());
        let parsed = file(&format!(
            "2026-09-01,,5000,{most},\n2026-09-01,,1100,,{most}\n"
        ));
        assert!(parsed.unwrap().is_balanced());
        for (rows, row) in [
            (format!("2026-09-01,,5000,1{},\n", "0".repeat(26)), 2),
            (format!("2026-09-01,,5000,,-{}\n", "9".repeat(200)), 2),
            (
                format!("2026-09-01,,5000,{half},\n2026-09-01,,5000,{half},\n"),
                3,
            ),
        ] {
            assert_eq!(
                file(&rows).unwrap_err().to_string(),
                format!("Row {row}: the amount is too large")
            );
        }
    }

    #[test]
    fn several_dates_are_judged_one_by_one() {
        let parsed = parse(
            "2026-10-31,Oct,5000,5,\n2026-09-01,Sep,5000,1,\n2026-09-01,Sep,1100,,2\n\
             2026-11-01,Nov,5000,1,\n2026-11-01,Nov,1100,,1\n",
        );
        assert_eq!(
            problems(&parsed),
            [
                (0, "Rows dated 1 Sep 2026 do not balance"),
                (0, "Rows dated 31 Oct 2026 need at least two lines"),
                (0, "Rows dated 31 Oct 2026 do not balance"),
            ]
        );
        assert!(!parsed.is_balanced());
        assert_eq!(parsed.entry_date, "2026-10-31".parse().ok());
        assert_eq!(parsed.narration, "Oct");
    }

    #[test]
    fn a_row_lists_all_its_problems_in_order() {
        let parsed = parse(",x\nsoon,x,5000,-1,1");
        assert_eq!(
            problems(&parsed),
            [
                (2, "date is required"),
                (2, "account code is required"),
                (2, "Each line must be debit or credit, not both"),
                (3, "Unrecognised date format: soon"),
                (3, "Each line must be debit or credit, not both"),
            ]
        );
    }

    #[test]
    fn a_file_without_the_columns_is_refused() {
        for (content, reason) in [
            (&b"\xff"[..], "CSV file is unreadable"),
            (b"", "CSV file is empty"),
            (b"Memo", "CSV must include a Date column"),
            (b"Date", "CSV must include a Narration column"),
            (b"Date,Memo", "CSV must include an Account column"),
            (
                b"Date,Memo,Code,Debit",
                "CSV must include Debit and Credit columns",
            ),
        ] {
            let error = parse_journal_csv(content).unwrap_err();
            assert_eq!(error.to_string(), reason);
        }
    }
}
