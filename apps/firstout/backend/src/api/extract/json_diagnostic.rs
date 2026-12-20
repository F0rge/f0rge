//! Match Python's JSON syntax diagnostics and numeric request tokens.

use std::collections::HashMap;

use serde_json::{Map, Number, Value, error::Error, value::RawValue};

use crate::api::input::WideIntegers;

pub(super) fn describe(text: &str, cause: &Error) -> (usize, &'static str) {
    let mut scan = Scan {
        bytes: text.as_bytes(),
        at: 0,
    };
    let fault = scan.value(0).err().or_else(|| {
        scan.whitespace();
        scan.peek().map(|_| (scan.at, "Extra data"))
    });
    let (at, reason) = fault.unwrap_or_else(|| {
        // Syntactically valid JSON can still exceed the value types Serde supports.
        let line = text
            .split_inclusive('\n')
            .take(cause.line().saturating_sub(1));
        let start = line.map(str::len).sum::<usize>();
        let column = cause.column().saturating_sub(usize::from(!cause.is_eof()));
        let at = (start + column).min(text.len());
        let reason = if cause.is_data() || cause.is_syntax() {
            "JSON value is not supported"
        } else {
            "Expecting value"
        };
        (at, reason)
    });
    (character_position(text, at), reason)
}

/// Repair numbers only for JSON inputs to this app's typed request readers.
/// Serde has already checked the complete syntax and the nesting limit.
pub(super) fn repair_numbers(text: &str, value: &mut Value) -> Result<Option<WideIntegers>, Fault> {
    fn has_float(value: &Value) -> bool {
        match value {
            Value::Number(number) => number.is_f64(),
            Value::Array(items) => items.iter().any(has_float),
            Value::Object(fields) => fields.values().any(has_float),
            _ => false,
        }
    }

    if !has_float(value) {
        return Ok(None);
    }
    let mut scan = Scan {
        bytes: text.as_bytes(),
        at: 0,
    };
    scan.repair_value(Some(value), 0)
        .map_err(|(at, reason)| (character_position(text, at), reason))
}

fn character_position(text: &str, at: usize) -> usize {
    // Python indexes Unicode code points. Even a Serde offset inside a code point
    // is safe to count by looking only at UTF-8 leading bytes.
    text.as_bytes()[..at]
        .iter()
        .filter(|&&byte| byte & 0xC0 != 0x80)
        .count()
}

type Fault = (usize, &'static str);

struct Scan<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Scan<'_> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    fn take(&mut self, literal: &[u8]) -> bool {
        if self.bytes[self.at..].starts_with(literal) {
            self.at += literal.len();
            true
        } else {
            false
        }
    }

    fn whitespace(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
    }

    fn value(&mut self, depth: usize) -> Result<(), Fault> {
        self.whitespace();
        // A rejected request must not be able to exhaust the diagnostic scanner's stack.
        if depth >= 128 && matches!(self.peek(), Some(b'{' | b'[')) {
            return Err((self.at, "JSON nesting is too deep"));
        }
        match self.peek() {
            Some(b'{') => self.container(b'}', depth + 1),
            Some(b'[') => self.container(b']', depth + 1),
            Some(b'"') => self.string(),
            _ => {
                // Python accepts these non-finite constants, so they are not the
                // location of a later syntax fault in the same document.
                if [
                    b"null".as_slice(),
                    b"true",
                    b"false",
                    b"NaN",
                    b"Infinity",
                    b"-Infinity",
                ]
                .into_iter()
                .any(|literal| self.take(literal))
                    || self.number()
                {
                    Ok(())
                } else {
                    Err((self.at, "Expecting value"))
                }
            }
        }
    }

    fn repair_value(
        &mut self,
        value: Option<&mut Value>,
        depth: usize,
    ) -> Result<Option<WideIntegers>, Fault> {
        self.whitespace();
        match self.peek() {
            Some(b'{') if depth < 128 => {
                self.repair_object(value.and_then(Value::as_object_mut), depth + 1)
            }
            Some(b'[') if depth < 128 => {
                self.repair_array(value.and_then(Value::as_array_mut), depth + 1)
            }
            Some(b'-' | b'0'..=b'9') => self.repair_number(value),
            _ => self.value(depth).map(|()| None),
        }
    }

    fn repair_object(
        &mut self,
        mut values: Option<&mut Map<String, Value>>,
        depth: usize,
    ) -> Result<Option<WideIntegers>, Fault> {
        self.at += 1;
        self.whitespace();
        let mut wide = HashMap::new();
        if self.take(b"}") {
            return Ok(None);
        }
        loop {
            let start = self.at;
            self.string()?;
            let key = serde_json::from_slice::<String>(&self.bytes[start..self.at])
                .map_err(|_| (start, "Invalid property name"))?;
            self.whitespace();
            if !self.take(b":") {
                return Err((self.at, "Expecting ':' delimiter"));
            }
            let value = values.as_mut().and_then(|values| values.get_mut(&key));
            if let Some(child) = self.repair_value(value, depth)? {
                wide.insert(key, child);
            } else {
                // Both decoders use the last member with a given name.
                wide.remove(&key);
            }
            self.whitespace();
            if self.take(b"}") {
                return Ok((!wide.is_empty()).then_some(WideIntegers::Object(wide)));
            }
            if !self.take(b",") {
                return Err((self.at, "Expecting ',' delimiter"));
            }
            self.whitespace();
        }
    }

    fn repair_array(
        &mut self,
        mut values: Option<&mut Vec<Value>>,
        depth: usize,
    ) -> Result<Option<WideIntegers>, Fault> {
        self.at += 1;
        self.whitespace();
        let mut wide = HashMap::new();
        if self.take(b"]") {
            return Ok(None);
        }
        let mut index = 0;
        loop {
            let value = values.as_mut().and_then(|values| values.get_mut(index));
            if let Some(child) = self.repair_value(value, depth)? {
                wide.insert(index, child);
            }
            self.whitespace();
            if self.take(b"]") {
                return Ok((!wide.is_empty()).then_some(WideIntegers::Array(wide)));
            }
            if !self.take(b",") {
                return Err((self.at, "Expecting ',' delimiter"));
            }
            index += 1;
        }
    }

    fn repair_number(&mut self, value: Option<&mut Value>) -> Result<Option<WideIntegers>, Fault> {
        let start = self.at;
        if !self.number() {
            return Err((start, "Expecting value"));
        }
        let fault = (start, "JSON value is not supported");
        let text = std::str::from_utf8(&self.bytes[start..self.at]).map_err(|_| fault)?;
        let integer = !text.contains(['.', 'e', 'E']);
        if integer {
            let native = if text.starts_with('-') {
                text.parse::<i64>().ok().map(Number::from)
            } else {
                text.parse::<u64>().ok().map(Number::from)
            };
            if let Some(native) = native {
                // In Python -0 is an integer zero; -0.0 remains a float.
                if let Some(value @ Value::Number(_)) = value {
                    *value = Value::Number(native);
                }
                return Ok(None);
            }
        }
        if let Some(value @ Value::Number(_)) = value {
            let number = text
                .parse::<f64>()
                .ok()
                .and_then(Number::from_f64)
                .ok_or(fault)?;
            *value = Value::Number(number);
        }
        if integer {
            let raw = RawValue::from_string(text.to_owned()).map_err(|_| fault)?;
            Ok(Some(WideIntegers::Integer(raw)))
        } else {
            Ok(None)
        }
    }

    fn container(&mut self, closing: u8, depth: usize) -> Result<(), Fault> {
        self.at += 1;
        self.whitespace();
        if self.take(&[closing]) {
            return Ok(());
        }
        loop {
            if closing == b'}' {
                if self.peek() != Some(b'"') {
                    return Err((self.at, "Expecting property name enclosed in double quotes"));
                }
                self.string()?;
                self.whitespace();
                if !self.take(b":") {
                    return Err((self.at, "Expecting ':' delimiter"));
                }
            }
            self.value(depth)?;
            self.whitespace();
            if self.take(&[closing]) {
                return Ok(());
            }
            if !self.take(b",") {
                return Err((self.at, "Expecting ',' delimiter"));
            }
            self.whitespace();
        }
    }

    fn string(&mut self) -> Result<(), Fault> {
        let start = self.at;
        self.at += 1;
        while let Some(byte) = self.peek() {
            self.at += 1;
            match byte {
                b'"' => return Ok(()),
                0..=0x1F => return Err((self.at - 1, "Invalid control character at")),
                b'\\' => match self.peek() {
                    Some(b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't') => self.at += 1,
                    Some(b'u') => {
                        // Python reports an invalid escape if it reaches EOF at
                        // the fourth digit, since the string has no following byte.
                        let with_next = self.bytes.get(self.at + 1..self.at + 6);
                        if !with_next
                            .is_some_and(|bytes| bytes[..4].iter().all(u8::is_ascii_hexdigit))
                        {
                            return Err((self.at, r"Invalid \uXXXX escape"));
                        }
                        self.at += 5;
                    }
                    Some(_) => return Err((self.at - 1, r"Invalid \escape")),
                    None => break,
                },
                _ => {}
            }
        }
        Err((start, "Unterminated string starting at"))
    }

    fn digits(&mut self) -> bool {
        let start = self.at;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.at += 1;
        }
        self.at != start
    }

    fn number(&mut self) -> bool {
        let start = self.at;
        self.take(b"-");
        if !self.take(b"0") && !self.digits() {
            self.at = start;
            return false;
        }
        let integer_end = self.at;
        if self.take(b".") && !self.digits() {
            self.at = integer_end;
        }
        let significand_end = self.at;
        if self.take(b"e") || self.take(b"E") {
            if !self.take(b"-") {
                self.take(b"+");
            }
            if !self.digits() {
                self.at = significand_end;
            }
        }
        true
    }
}
