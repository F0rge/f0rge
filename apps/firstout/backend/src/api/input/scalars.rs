//! Numbers, IDs and dates as Pydantic 2.13 reads them, with its errors.
//!
//! Written from the sources of the versions the Python lock file runs: pydantic-core 2.46.5
//! (`input/shared.rs`), speedate 0.17.0 and uuid 1.23.0. The order of the checks decides which
//! reason a caller sees, so keep it. `tests/it/fixtures/pydantic_golden.json` holds the proof.

use bigdecimal::BigDecimal;
use chrono::{DateTime, Datelike, FixedOffset, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{DateInput, Fault};
use crate::domain::{error::Result, text::strip as python_strip};

/// A number, and the fault to report when the Rust type cannot hold it. The number is then
/// the nearest one that fits, so a field's own bounds still answer as they do in Python.
pub(super) type Fitted<T> = (T, Option<Fault>);

pub(super) fn fit<T>(
    (number, misfit): Fitted<T>,
    rule: &dyn Fn(T) -> Result<T, Fault>,
) -> Result<T, Fault> {
    let number = rule(number)?;
    misfit.map_or(Ok(number), Err)
}

fn too_large() -> Fault {
    Fault::new(
        "int_parsing_size",
        "Unable to parse input string as an integer, exceeded maximum size",
    )
}

/// `int`: narrowed to the field's type.
pub(super) fn whole<T: TryFrom<i128>>(
    value: &Value,
    raw_integer: Option<i128>,
    least: T,
    most: T,
) -> Result<Fitted<T>, Fault> {
    let number = match raw_integer {
        Some(number) => number,
        None => integer(value)?,
    };
    Ok(narrowed(number, least, most))
}

/// An integer wider than i128 is still above or below every typed bound.
/// The saturated integer cannot pass the later width check. Errors echo the exact token.
pub(super) fn raw_integer_for_bounds(text: &str) -> i128 {
    text.parse().unwrap_or_else(|_| {
        if text.starts_with('-') {
            i128::MIN
        } else {
            i128::MAX
        }
    })
}

/// `int` with `strict=True`: only a JSON integer, no text, float or boolean.
pub(super) fn strict_whole(value: &Value, raw_integer: Option<i128>) -> Result<Fitted<i64>, Fault> {
    raw_integer
        .or_else(|| json_integer(value))
        .map(|number| narrowed(number, i64::MIN, i64::MAX))
        .ok_or_else(|| Fault::new("int_type", "Input should be a valid integer"))
}

fn narrowed<T: TryFrom<i128>>(number: i128, least: T, most: T) -> Fitted<T> {
    match T::try_from(number) {
        Ok(number) => (number, None),
        Err(_) if number < 0 => (least, Some(too_large())),
        Err(_) => (most, Some(too_large())),
    }
}

fn json_integer(value: &Value) -> Option<i128> {
    let signed = value.as_i64().map(i128::from);
    signed.or_else(|| value.as_u64().map(i128::from))
}

/// Saturates: no field tells two numbers beyond `i128` apart.
fn integer(value: &Value) -> Result<i128, Fault> {
    if let Some(number) = json_integer(value) {
        return Ok(number);
    }
    match value {
        Value::Bool(flag) => Ok(i128::from(*flag)),
        Value::Number(number) => {
            let float = number.as_f64().unwrap_or(f64::INFINITY);
            if float.fract() != 0.0 {
                Err(Fault::new(
                    "int_from_float",
                    "Input should be a valid integer, got a number with a fractional part",
                ))
            } else if float.abs() < i64::MAX as f64 {
                Ok(float as i128)
            } else {
                Err(too_large())
            }
        }
        Value::String(text) => {
            if let Some(number) = plain_integer(text) {
                return number.ok_or_else(too_large);
            }
            tidy_integer(text)
                .and_then(|text| plain_integer(&text)?)
                .ok_or_else(|| {
                    Fault::new(
                        "int_parsing",
                        "Input should be a valid integer, unable to parse string as an integer",
                    )
                })
        }
        _ => Err(Fault::new("int_type", "Input should be a valid integer")),
    }
}

/// An optional minus and digits without a leading zero. `Some(None)`: longer than the 4,300
/// characters that the library reads.
fn plain_integer(text: &str) -> Option<Option<i128>> {
    let digits = text.strip_prefix('-').unwrap_or(text);
    let count = digits
        .bytes()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    if count == 0 || (count > 1 && digits.starts_with('0')) {
        return None;
    }
    if text.len() - digits.len() + count > 4300 {
        return Some(None);
    }
    let limit = if text.starts_with('-') {
        i128::MIN
    } else {
        i128::MAX
    };
    (count == digits.len()).then(|| Some(text.parse().unwrap_or(limit)))
}

/// Takes off what `int("...")` forgives: blanks around it, a plus, leading zeros, `.0` and
/// single underscores between digits. `clean_int_str` in pydantic-core.
fn tidy_integer(text: &str) -> Option<String> {
    let text = text.trim();
    let text = match text.strip_prefix('+') {
        Some(rest) if rest.starts_with('-') => return None,
        Some(rest) => rest,
        None => text,
    };
    let (sign, text) = match text.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", text),
    };
    if !text.starts_with(|first: char| first.is_ascii_digit()) {
        return None;
    }
    // "0_0" ends in a digit and is zero; "0_" ends in an underscore and is refused below.
    let significant = text.trim_start_matches(['0', '_']);
    let text = match significant.chars().next() {
        None => text.get(text.len() - 1..)?,
        Some('.') => text.get(text.len() - significant.len() - 1..)?,
        Some(_) => significant,
    };
    let text = match text.split_once('.') {
        Some((whole, zeros)) if !zeros.is_empty() && zeros.bytes().all(|byte| byte == b'0') => {
            whole
        }
        _ => text,
    };
    let misplaced = text.starts_with('_') || text.ends_with('_') || text.contains("__");
    (!misplaced).then(|| format!("{sign}{}", text.replace('_', "")))
}

/// A number as text. Underscores may stand between digits, but then no blanks around it.
pub(super) fn float(text: &str) -> Option<f64> {
    let misplaced = text.starts_with('_') || text.ends_with('_') || text.contains("__");
    let tidy = || (!misplaced).then(|| text.replace('_', ""));
    text.trim().parse().ok().or_else(|| tidy()?.parse().ok())
}

/// A finite decimal with its original digits and power of ten, before narrowing.
pub(super) struct ExactDecimal {
    digits: String,
    exponent: i64,
    negative: bool,
}

impl ExactDecimal {
    pub(super) fn spelling(&self) -> String {
        crate::domain::money::python_decimal_text(&self.digits, self.exponent, self.negative)
    }

    /// The landing form binds a PostgreSQL numeric directly. Bound intermediate
    /// coefficient and exponent work without rounding before the Python context
    /// or the database's declared scale comes into play.
    pub(super) fn wide_landing_value(&self) -> Result<BigDecimal, Fault> {
        const MAX_SCALE: i64 = 84;
        const MAX_WHOLE_DIGITS: u64 = 29;
        let (whole, places) = self.normalized_shape();
        if whole > MAX_WHOLE_DIGITS || places > MAX_SCALE as u64 {
            return Err(decimal_parsing());
        }

        let original_scale = -self.exponent;
        let scale = original_scale.clamp(-MAX_SCALE, MAX_SCALE);
        if self.digits.is_empty() {
            return Ok(BigDecimal::from(0).with_scale(scale));
        }
        // The shape check ensures any removed padding consists of zeroes.
        let padding = (original_scale - scale).max(0) as usize;
        let digits = self
            .digits
            .len()
            .checked_sub(padding)
            .and_then(|end| self.digits.get(..end))
            .ok_or_else(decimal_parsing)?;
        let sign = if self.negative { "-" } else { "" };
        format!("{sign}{digits}e{}", -scale)
            .parse()
            .map_err(|_| decimal_parsing())
    }

    pub(super) fn narrow(&self) -> Result<Decimal, Fault> {
        if self.digits.is_empty() {
            let places = u32::try_from(-self.exponent).ok().filter(|&n| n <= 28);
            let mut value = Decimal::new(0, places.unwrap_or_default());
            value.set_sign_negative(self.negative);
            return Ok(value);
        }

        // Discard only insignificant zeros when the original scale or coefficient cannot fit.
        let len = self.digits.len();
        let trim = (len as i64 - 29).max(-self.exponent - 28).max(0) as usize;
        let pack = |trim: usize| {
            let (digits, removed) = self.digits.split_at_checked(len.checked_sub(trim)?)?;
            let exponent = self.exponent + trim as i64;
            if !removed.bytes().all(|byte| byte == b'0') || !(-28..=28).contains(&exponent) {
                return None;
            }
            let coefficient = digits.parse::<i128>().ok()?;
            let mantissa = coefficient.checked_mul(10_i128.pow(exponent.max(0) as u32))?;
            let sign = if self.negative { -1 } else { 1 };
            Decimal::try_from_i128_with_scale(mantissa * sign, (-exponent).max(0) as u32).ok()
        };
        pack(trim)
            .or_else(|| pack(trim + 1))
            .ok_or_else(decimal_parsing)
    }

    /// Whole digits and places, ignoring insignificant zeros, without expanding the exponent.
    pub(super) fn normalized_shape(&self) -> (u64, u64) {
        let significant = self.digits.trim_end_matches('0');
        if significant.is_empty() {
            return (0, 0);
        }
        let whole = self.digits.len() as i64 + self.exponent;
        (
            whole.max(0) as u64,
            (significant.len() as i64 - whole).max(0) as u64,
        )
    }
}

impl super::Number for &ExactDecimal {
    fn compare(self, bound: i64) -> std::cmp::Ordering {
        use std::cmp::Ordering;
        if self.digits.is_empty() || bound == 0 || self.negative != bound.is_negative() {
            let sign = if self.digits.is_empty() {
                0
            } else if self.negative {
                -1
            } else {
                1
            };
            return sign.cmp(&bound.signum());
        }
        let bound = bound.unsigned_abs().to_string();
        let whole = self.digits.len() as i64 + self.exponent;
        let ordering = whole.cmp(&(bound.len() as i64)).then_with(|| {
            let padded = |byte: Option<u8>| byte.unwrap_or(b'0');
            self.digits
                .bytes()
                .map(Some)
                .chain(std::iter::repeat(None))
                .zip(bound.bytes().map(Some).chain(std::iter::repeat(None)))
                .take(self.digits.len().max(bound.len()))
                .map(|(left, right)| padded(left).cmp(&padded(right)))
                .find(|ordering| *ordering != Ordering::Equal)
                .unwrap_or(Ordering::Equal)
        });
        if self.negative {
            ordering.reverse()
        } else {
            ordering
        }
    }
}

fn decimal_parsing() -> Fault {
    Fault::new("decimal_parsing", "Input should be a valid decimal")
}

/// `Decimal(value)`, then as Pydantic refuses what is not finite.
pub(super) fn decimal(value: &Value) -> Result<ExactDecimal, Fault> {
    let text = match value {
        Value::Number(number) => number.to_string(),
        Value::String(text) => python_strip(text).replace('_', ""),
        _ => {
            return Err(Fault::new(
                "decimal_type",
                "Decimal input should be an integer, float, string or Decimal object",
            ));
        }
    };
    decimal_text(&text)
}

pub(super) fn decimal_text(text: &str) -> Result<ExactDecimal, Fault> {
    let wrong = decimal_parsing;
    let unsigned = text.strip_prefix(['+', '-']).unwrap_or(text);
    let lower = unsigned.to_ascii_lowercase();
    let digits_only = |text: &str| text.bytes().all(|byte| byte.is_ascii_digit());
    if ["inf", "infinity"].contains(&lower.as_str())
        || lower
            .strip_prefix('s')
            .unwrap_or(&lower)
            .strip_prefix("nan")
            .is_some_and(digits_only)
    {
        return Err(Fault::new(
            "finite_number",
            "Input should be a finite number",
        ));
    }

    let (mantissa, exponent) = match lower.split_once('e') {
        Some((mantissa, exponent)) => {
            let size = exponent.strip_prefix(['+', '-']).unwrap_or(exponent);
            if size.is_empty() || !digits_only(size) {
                return Err(wrong());
            }
            let exponent: i64 = exponent.parse().map_err(|_| wrong())?;
            // Python's own limit.
            if exponent.unsigned_abs() > 999_999_999_999_999_999 {
                return Err(wrong());
            }
            (mantissa, exponent)
        }
        None => (lower.as_str(), 0),
    };
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    if whole.len() + fraction.len() == 0 || !digits_only(whole) || !digits_only(fraction) {
        return Err(wrong());
    }

    let digits = format!("{whole}{fraction}");
    Ok(ExactDecimal {
        digits: digits.trim_start_matches('0').to_owned(),
        exponent: exponent - fraction.len() as i64,
        negative: text.starts_with('-'),
    })
}

pub(super) fn uuid(value: &Value) -> Result<Uuid, Fault> {
    let Some(text) = value.as_str() else {
        return Err(Fault::new(
            "uuid_type",
            "UUID input should be a string, bytes or UUID object",
        ));
    };
    // Our version of the library takes the prefix in capitals, Pydantic's does not.
    let shouted = text.len() == 45 && !text.starts_with("urn:uuid:");
    if let (Ok(id), false) = (Uuid::parse_str(text), shouted) {
        return Ok(id);
    }
    let reason = uuid_reason(text);
    Err(Fault::new(
        "uuid_parsing",
        format!("Input should be a valid UUID, {reason}"),
    )
    .with(json!({"error": reason})))
}

/// Why the text is not a UUID, in the words of the version Pydantic is built with.
fn uuid_reason(text: &str) -> String {
    let unwrapped = |text| {
        let braced = str::strip_prefix(text, '{').and_then(|rest| rest.strip_suffix('}'));
        (braced, text.strip_prefix("urn:uuid:"))
    };
    // Of the right length, the part inside is judged as if it had come alone.
    let text = match (text.len(), unwrapped(text)) {
        (38, (Some(id), _)) | (45, (_, Some(id))) => id,
        _ => text,
    };
    let (id, offset) = match unwrapped(text) {
        (Some(id), _) => (id, 1),
        (_, Some(id)) => (id, 9),
        _ => (text, 0),
    };
    let odd = id
        .char_indices()
        .find(|(_, ch)| !ch.is_ascii_hexdigit() && *ch != '-');
    if let Some((index, ch)) = odd {
        let place = index + offset + 1;
        return format!("invalid character: found `{ch}` at {place}");
    }
    let groups: Vec<usize> = id.split('-').map(str::len).collect();
    let length = text.len();
    if groups.len() == 1 && offset == 0 {
        return format!("invalid length: expected length 32 for simple format, found {length}");
    }
    if groups.len() != 5 {
        return format!("invalid group count: expected 5, found {}", groups.len());
    }
    let expected = [8, 4, 4, 4, 12];
    let wrong = (0..4).find(|group| groups.get(*group) != expected.get(*group));
    let (group, found) = match wrong {
        Some(group) => (group, groups.get(group).copied().unwrap_or_default()),
        // The library counts the last group from the end of the braces or after the prefix.
        None => (4, length - 24),
    };
    let wanted = expected.get(group).copied().unwrap_or_default();
    format!("invalid group length in group {group}: expected {wanted}, found {found}")
}

type Reason = &'static str;

const TOO_SHORT: Reason = "input is too short";
const EXTRA_CHARACTERS: Reason = "unexpected extra characters at the end of the input";
const TOO_LATE: Reason = "dates after 9999 are not supported as unix timestamps";
const TOO_EARLY: Reason = "dates before 0000 are not supported as unix timestamps";
const DATE_SEPARATOR: Reason = "invalid date separator, expected `-`";
const YEAR_ZERO: Reason = "year 0 is out of range";

/// `count` digits from `start`.
fn number(text: &[u8], start: usize, count: usize, wrong: Reason) -> Result<u32, Reason> {
    let digits = text.get(start..start + count).ok_or(wrong)?;
    digits.iter().try_fold(0, |total, byte| {
        if byte.is_ascii_digit() {
            Ok(total * 10 + u32::from(byte - b'0'))
        } else {
            Err(wrong)
        }
    })
}

fn in_range(value: u32, most: u32, wrong: Reason) -> Result<u32, Reason> {
    if value <= most { Ok(value) } else { Err(wrong) }
}

/// The `YYYY-MM-DD` a date and a time start with.
fn read_day(text: &[u8]) -> Result<NaiveDate, Reason> {
    if text.len() < 10 {
        return Err(TOO_SHORT);
    }
    let separator = |index: usize| match text.get(index) {
        Some(b'-') => Ok(()),
        _ => Err(DATE_SEPARATOR),
    };
    let year = number(text, 0, 4, "invalid character in year")?;
    separator(4)?;
    let month = number(text, 5, 2, "invalid character in month")?;
    separator(7)?;
    let day = number(text, 8, 2, "invalid character in day")?;
    if !(1..=12).contains(&month) {
        return Err("month value is outside expected range of 1-12");
    }
    NaiveDate::from_ymd_opt(year as i32, month, day).ok_or("day value is outside expected range")
}

fn read_only_day(text: &[u8]) -> Result<NaiveDate, Reason> {
    let day = read_day(text)?;
    if text.len() > 10 {
        return Err(EXTRA_CHARACTERS);
    }
    Ok(day)
}

/// A day, a separator, `HH:MM`, `:SS`, a fraction cut to microseconds, and an offset.
fn read_moment(text: &[u8]) -> Result<DateInput, Reason> {
    let day = read_day(text)?;
    if !matches!(text.get(10), Some(b'T' | b't' | b' ' | b'_')) {
        return Err("invalid datetime separator, expected `T`, `t`, `_` or space");
    }
    if text.len() < 16 {
        return Err(TOO_SHORT);
    }
    let hour = number(text, 11, 2, "invalid character in hour")?;
    if text.get(13) != Some(&b':') {
        return Err("invalid time separator, expected `:`");
    }
    let minute = number(text, 14, 2, "invalid character in minute")?;
    in_range(hour, 23, "hour value is outside expected range of 0-23")?;
    in_range(minute, 59, "minute value is outside expected range of 0-59")?;
    let (mut second, mut micros, mut at) = (0, 0, 16);
    if text.get(at) == Some(&b':') {
        second = number(text, 17, 2, "invalid character in second")?;
        in_range(second, 59, "second value is outside expected range of 0-59")?;
        at = 19;
        if matches!(text.get(at), Some(b'.' | b',')) {
            let fraction = text.iter().skip(at + 1);
            let digits: Vec<u32> = fraction
                .take_while(|byte| byte.is_ascii_digit())
                .map(|byte| u32::from(byte - b'0'))
                .collect();
            if digits.is_empty() {
                return Err("second fraction digits missing after `.`");
            }
            let padded = digits.iter().chain(std::iter::repeat(&0)).take(6);
            micros = padded.fold(0, |total, digit| total * 10 + digit);
            at += 1 + digits.len();
        }
    }
    let time = NaiveTime::from_hms_micro_opt(hour, minute, second, micros)
        .ok_or("invalid character in hour")?;
    let naive = day.and_time(time);
    let zone = text.get(at..).unwrap_or_default();
    Ok(match read_offset(zone)? {
        None => DateInput::Naive(naive),
        Some(offset) => DateInput::Aware(aware(naive, offset)),
    })
}

/// Nothing, `Z`, `+02:00` or `+0200`.
fn read_offset(zone: &[u8]) -> Result<Option<FixedOffset>, Reason> {
    let (sign, rest) = match zone {
        [] => return Ok(None),
        [b'Z' | b'z'] => return Ok(FixedOffset::east_opt(0)),
        [b'Z' | b'z', ..] => return Err(EXTRA_CHARACTERS),
        [b'+', rest @ ..] => (1, rest),
        // ISO 8601 also writes the minus as U+2212.
        [b'-', rest @ ..] | [0xe2, 0x88, 0x92, rest @ ..] => (-1, rest),
        _ => return Err("invalid timezone sign"),
    };
    let hours = number(rest, 0, 2, "invalid timezone hour")?;
    let start = if rest.get(2) == Some(&b':') { 3 } else { 2 };
    let minutes = number(rest, start, 2, "invalid timezone minute")?;
    in_range(
        minutes,
        59,
        "timezone minute value is outside expected range of 0-59",
    )?;
    in_range(hours, 23, "timezone offset must be less than 24 hours")?;
    if rest.len() > start + 2 {
        return Err(EXTRA_CHARACTERS);
    }
    Ok(FixedOffset::east_opt(
        sign * (hours * 3600 + minutes * 60) as i32,
    ))
}

fn aware(naive: NaiveDateTime, offset: FixedOffset) -> DateTime<FixedOffset> {
    let utc = naive - chrono::Duration::seconds(i64::from(offset.local_minus_utc()));
    offset.from_utc_datetime(&utc)
}

/// More than this is milliseconds: 11 October 2603 in seconds, 20 August 1970 in milliseconds.
const MOST_SECONDS: i64 = 20_000_000_000;

fn from_seconds(stamp: i64, micros: u32) -> Result<DateTime<Utc>, Reason> {
    let (seconds, extra) = if stamp.unsigned_abs() <= MOST_SECONDS.unsigned_abs() {
        (stamp, 0)
    } else {
        (stamp.div_euclid(1000), stamp.rem_euclid(1000) * 1000)
    };
    let micros = i64::from(micros) + extra;
    let seconds = seconds + micros / 1_000_000;
    if seconds < -62_167_219_200 {
        return Err(TOO_EARLY);
    }
    if seconds > 253_402_300_799 {
        return Err(TOO_LATE);
    }
    let nanos = (micros % 1_000_000 * 1000) as u32;
    DateTime::from_timestamp(seconds, nanos).ok_or(TOO_LATE)
}

/// A JSON number. Below zero the fraction is added to the second before: -6.25 is -6.75.
fn from_number(number: &serde_json::Number) -> Result<DateTime<Utc>, Reason> {
    if let Some(stamp) = number.as_i64() {
        return from_seconds(stamp, 0);
    }
    let stamp = number.as_f64().ok_or(TOO_LATE)?;
    let scale = if stamp.abs() <= MOST_SECONDS as f64 {
        1e6
    } else {
        1e3
    };
    let micros = (stamp.fract().abs() * scale).round() as u32;
    from_seconds(stamp.floor() as i64, micros)
}

/// Unix time written as text. `None` when the text is not a number.
fn from_text(text: &str) -> Option<Result<DateTime<Utc>, Reason>> {
    let (negative, digits) = match text.strip_prefix('-') {
        Some(digits) => (true, digits),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let mut total: i64 = 0;
    for byte in digits.bytes() {
        if byte == b'.' {
            let stamp: f64 = text.parse().ok()?;
            if stamp.is_infinite() {
                return Some(Err("numeric times may not exceed 86,399 seconds"));
            }
            let seconds = if stamp.abs() > MOST_SECONDS as f64 {
                stamp / 1000.0
            } else {
                stamp
            };
            let micros = ((seconds - seconds.floor()) * 1e6).round() as u32;
            return Some(from_seconds(seconds.floor() as i64, micros));
        }
        if !byte.is_ascii_digit() {
            return None;
        }
        total = total.wrapping_mul(10).wrapping_add(i64::from(byte - b'0'));
        // The library looks for an overflow only in the sign of the running total.
        if total < 0 {
            return None;
        }
    }
    let stamp = if negative { -total } else { total };
    (!digits.is_empty()).then(|| from_seconds(stamp, 0))
}

/// Python's dates start at year 1. The library's start at year 0, so this is found last.
fn year_zero(kind: &'static str, what: &str) -> Fault {
    Fault::new(kind, format!("Input should be a valid {what}, {YEAR_ZERO}"))
        .with(json!({"error": YEAR_ZERO}))
}

pub(super) fn date_time(value: &Value) -> Result<DateInput, Fault> {
    let refused = |kind, what, reason: Reason| {
        Fault::new(kind, format!("Input should be a valid {what}, {reason}"))
            .with(json!({"error": reason}))
    };
    let utc = |instant: DateTime<Utc>| DateInput::Aware(instant.fixed_offset());
    let found = match value {
        Value::Number(number) => from_number(number)
            .map(utc)
            .map_err(|reason| refused("datetime_parsing", "datetime", reason)),
        // A date is tried last, so after a good day everything else is too much.
        Value::String(text) => read_moment(text.as_bytes())
            .or_else(|_| match from_text(text) {
                Some(Ok(instant)) => Ok(utc(instant)),
                Some(Err(reason)) if !text.contains('.') => Err(reason),
                _ => read_only_day(text.as_bytes())
                    .map(|day| DateInput::Naive(day.and_time(NaiveTime::MIN))),
            })
            .map_err(|reason| refused("datetime_from_date_parsing", "datetime or date", reason)),
        _ => Err(Fault::new(
            "datetime_type",
            "Input should be a valid datetime",
        )),
    }?;
    if found.local().year() == 0 {
        return Err(year_zero("datetime_parsing", "datetime"));
    }
    Ok(found)
}

pub(super) fn date(value: &Value) -> Result<NaiveDate, Fault> {
    let instant = match value {
        Value::Number(number) => from_number(number).map(|instant| instant.naive_utc()),
        Value::String(text) => read_only_day(text.as_bytes())
            .map(|day| day.and_time(NaiveTime::MIN))
            .or_else(|_| read_moment(text.as_bytes()).map(DateInput::local))
            .or_else(|reason| {
                from_text(text).map_or(Err(reason), |instant| Ok(instant?.naive_utc()))
            }),
        _ => return Err(Fault::new("date_type", "Input should be a valid date")),
    };
    let instant = instant.map_err(|reason| {
        Fault::new(
            "date_from_datetime_parsing",
            format!("Input should be a valid date or datetime, {reason}"),
        )
        .with(json!({"error": reason}))
    })?;
    if instant.time() != NaiveTime::MIN {
        return Err(Fault::new(
            "date_from_datetime_inexact",
            "Datetimes provided to dates should have zero time - e.g. be exact dates",
        ));
    }
    if instant.year() == 0 {
        return Err(year_zero("date_parsing", "date in the format YYYY-MM-DD"));
    }
    Ok(instant.date())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where the Rust types end. Python has no limit here.
    #[test]
    fn numbers_past_the_types_meet_the_fields_rules_first() {
        let read = |text: &str| {
            decimal(&json!(text))
                .unwrap_or_else(|_| panic!("{text}"))
                .narrow()
        };
        assert_eq!(read("79228162514264337593543950335").unwrap(), Decimal::MAX);
        assert_eq!(read("1e-28").unwrap(), Decimal::new(1, 28));
        assert_eq!(
            read("0.01000000000000000000000000000").unwrap().to_string(),
            "0.0100000000000000000000000000"
        );
        for text in [
            "79228162514264337593543950336",
            "-1e40",
            "1e-40",
            "-1e-90",
            "0.01000000000000000000000000001",
            "0.33333333333333333333333333333333",
            "1e-999999999999999999",
            "1e+999999999999999999",
        ] {
            assert_eq!(
                read(text).err().map(|fault| fault.kind),
                Some("decimal_parsing"),
                "{text}"
            );
        }

        let whole = |value| whole(&value, None, i64::MIN, i64::MAX).unwrap_or_else(|_| panic!());
        assert_eq!(whole(json!(i64::MAX)).0, i64::MAX);
        assert!(whole(json!(i64::MAX)).1.is_none());
        for value in [
            json!(9_223_372_036_854_775_808_u64),
            json!("9223372036854775808"),
        ] {
            let (number, misfit) = whole(value);
            assert_eq!(number, i64::MAX);
            assert_eq!(misfit.map(|fault| fault.kind), Some("int_parsing_size"));
        }
    }

    /// Too long for the golden file. Recorded from Pydantic as the cases there.
    #[test]
    fn wide_landing_forms_keep_exact_padding_within_the_numeric_scale_limit() {
        let read = |text| decimal(&text).unwrap().wide_landing_value();
        let padded = json!(format!("1{}e-200", "0".repeat(200)));
        let wide = read(padded).unwrap();
        assert_eq!(wide, BigDecimal::from(1));
        assert_eq!(wide.fractional_digit_count(), 200);

        for (text, scale) in [("1e-85", 85), ("1.000000e-84", 90), ("1e-16383", 16_383)] {
            let value = read(json!(text)).unwrap();
            assert_eq!(value.fractional_digit_count(), scale, "{text}");
        }
        for text in [
            "1e-16384",
            "1.000000e-16378",
            "1e-999999999999999999",
            "1e+999999999999999999",
        ] {
            assert_eq!(
                read(json!(text)).unwrap_err().kind,
                "decimal_parsing",
                "{text}"
            );
        }
        let zero = read(json!("0e-999999999999999999")).unwrap();
        assert_eq!(zero, BigDecimal::from(0));
    }

    #[test]
    fn integers_as_text_stop_at_4300_characters() {
        let kind = |text: String| integer(&json!(text)).map_err(|fault| fault.kind);
        let nines = |count| "9".repeat(count);
        assert_eq!(kind(nines(4300)).ok(), Some(i128::MAX));
        assert_eq!(kind(format!("-{}", nines(4299))).ok(), Some(i128::MIN));
        assert_eq!(kind(format!("{}5", "0".repeat(4301))).ok(), Some(5));
        for (text, expected) in [
            (nines(4301), "int_parsing_size"),
            (format!("-{}", nines(4300)), "int_parsing_size"),
            (format!("{}x", nines(4301)), "int_parsing_size"),
            (format!("{}x", nines(4300)), "int_parsing"),
            (format!(" {}", nines(4301)), "int_parsing"),
        ] {
            assert_eq!(kind(text).err(), Some(expected));
        }
    }
}
