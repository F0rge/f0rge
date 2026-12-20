//! Request validation with Pydantic's rules, messages and error shape.
//!
//! `FromInput` reads one value and records every fault it finds, so a 422 lists them all.
//! The `input!` macro writes the implementation for a request struct. It is optional: see
//! `Plain` for an ordinary serde struct with a `validate` function.

use chrono::{DateTime, FixedOffset, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc};
use rust_decimal::Decimal;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use utoipa::{
    PartialSchema, ToSchema, openapi,
    openapi::schema::{Schema, Type},
};
use uuid::Uuid;

use crate::domain::{
    email::normalize_email,
    error::{Error, Issue, Result},
    quantity::Quantity,
    text::strip as python_strip,
    text_enum::TextEnum,
};

/// Why one value was refused. The reader adds the location and the value itself.
#[derive(Debug, Clone)]
pub struct Fault {
    kind: &'static str,
    message: String,
    context: Option<Value>,
}

impl Fault {
    pub fn new(kind: &'static str, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            context: None,
        }
    }

    pub(super) fn with(mut self, context: Value) -> Self {
        self.context = Some(context);
        self
    }

    /// What a Python validator's `raise ValueError(message)` becomes.
    pub fn value_error(message: impl std::fmt::Display) -> Self {
        Self::new("value_error", format!("Value error, {message}")).with(json!({"error": {}}))
    }
}

/// Where the reader is, and what it has found wrong so far.
#[derive(Debug, Default)]
pub struct Reader {
    location: Vec<Value>,
    issues: Vec<Issue>,
    serialized: Option<CapturedInput>,
}

#[derive(Debug)]
pub(super) struct CapturedInput {
    pub(super) schema: Value,
    pub(super) receipt: Value,
}

impl Reader {
    /// MCP records only present fields, using the same typed decoder as the API.
    pub(super) fn capturing(input: Value) -> Self {
        Self {
            serialized: Some(CapturedInput {
                schema: input.clone(),
                receipt: input,
            }),
            ..Self::default()
        }
    }

    pub(super) fn serialized<T>(mut self, model: Option<T>) -> Result<CapturedInput> {
        let serialized = self.serialized.take();
        self.finish(model.zip(serialized).map(|(_, value)| value))
    }

    pub(super) fn capture_null(&mut self) {
        self.capture(&Value::Null, &Value::Null);
    }

    fn capture<T: McpScalar>(&mut self, value: &T, original: &Value) {
        if let Some(captured) = self.serialized.as_mut() {
            if let Some(slot) = captured_slot(&mut captured.schema, &self.location) {
                *slot = value.mcp_json();
            }
            if let Some(slot) = captured_slot(&mut captured.receipt, &self.location) {
                *slot = value.mcp_receipt(original);
            }
        }
    }

    /// Keep diagnostic paths in the caller's spelling. Rename the captured keys
    /// after every value has been read so differently spelt aliases stay last-wins.
    pub(super) fn uuid_entries<T: FromInput>(&mut self, value: &Value) -> Option<Vec<(Uuid, T)>> {
        let Some(object) = value.as_object() else {
            self.refuse(
                value,
                Fault::new("dict_type", "Input should be a valid dictionary"),
            );
            return None;
        };
        let mut entries = Vec::with_capacity(object.len());
        for (raw_key, value) in object {
            let item = self.within(raw_key.as_str(), |reader| {
                let key = reader.within("[key]", |reader| Uuid::read(&json!(raw_key), reader, &Ok));
                let item = T::read(value, reader, &Ok);
                Some((key?, item?))
            });
            entries.extend(item);
        }
        if entries.len() != object.len() {
            return None;
        }
        if let Some(captured) = self.serialized.as_mut() {
            for map in [&mut captured.schema, &mut captured.receipt] {
                if let Some(fields) =
                    captured_slot(map, &self.location).and_then(Value::as_object_mut)
                {
                    let original = std::mem::take(fields);
                    fields.extend(
                        original
                            .into_values()
                            .zip(&entries)
                            .map(|(value, (key, _))| (key.to_string(), value)),
                    );
                }
            }
        }
        Some(entries)
    }

    pub fn refuse(&mut self, input: &Value, fault: Fault) {
        self.issues.push(Issue {
            kind: fault.kind.to_owned(),
            loc: self.location.clone(),
            msg: fault.message,
            input: input.clone(),
            ctx: fault.context,
        });
    }

    /// Reads below `key`, which becomes part of the location of every fault.
    pub fn within<T>(&mut self, key: impl Into<Value>, read: impl FnOnce(&mut Self) -> T) -> T {
        self.location.push(key.into());
        let value = read(self);
        self.location.pop();
        value
    }

    /// `None` after recording the fault, else the value.
    fn take<T>(&mut self, input: &Value, result: Result<T, Fault>) -> Option<T> {
        result.map_err(|fault| self.refuse(input, fault)).ok()
    }

    /// The object a model reads its fields from.
    pub fn object<'v>(&mut self, value: &'v Value) -> Option<&'v Map<String, Value>> {
        let found = value.as_object();
        if found.is_none() {
            self.refuse(
                value,
                Fault::new(
                    "model_attributes_type",
                    "Input should be a valid dictionary or object to extract fields from",
                ),
            );
        }
        found
    }

    /// One field of `parent`: its value, its default, or a "missing" fault.
    pub fn field<T: FromInput>(
        &mut self,
        parent: &Value,
        name: &str,
        default: Option<T>,
        rule: &dyn Fn(T::Inner) -> Result<T::Inner, Fault>,
    ) -> Option<T> {
        let name = name.strip_prefix("r#").unwrap_or(name);
        match parent.get(name) {
            Some(value) => self.within(name, |reader| T::read(value, reader, rule)),
            None => default.or_else(T::absent).or_else(|| {
                self.within(name, |reader| {
                    reader.refuse(parent, Fault::new("missing", "Field required"));
                });
                None
            }),
        }
    }

    /// Pydantic's `extra="forbid"`.
    pub fn forbid_extra(&mut self, parent: &Map<String, Value>, known: &[&str]) {
        for (name, value) in parent {
            if !known
                .iter()
                .any(|field| field.trim_start_matches("r#") == name)
            {
                self.within(name.as_str(), |reader| {
                    reader.refuse(
                        value,
                        Fault::new("extra_forbidden", "Extra inputs are not permitted"),
                    );
                });
            }
        }
    }

    /// MCP closes every supplied model before a typed UUID map can merge aliases.
    pub fn forbid_mcp_extra(&mut self, parent: &Map<String, Value>, known: &[&str]) {
        if self.serialized.is_some() {
            self.forbid_extra(parent, known);
        }
    }

    /// Takes over another reader's faults after `adjust` has had a look at each.
    pub fn absorb(&mut self, other: Self, adjust: impl Fn(&mut Issue)) {
        let start = self.issues.len();
        self.issues.extend(other.issues);
        self.issues.iter_mut().skip(start).for_each(adjust);
    }

    pub(super) fn order_form_issues(&mut self, fields: &[&str]) {
        if !fields.is_empty() {
            self.issues.sort_by_key(|issue| {
                issue
                    .loc
                    .get(1)
                    .and_then(Value::as_str)
                    .and_then(|name| fields.iter().position(|field| *field == name))
                    .unwrap_or(fields.len())
            });
        }
    }

    pub fn is_clean(&self) -> bool {
        self.issues.is_empty()
    }

    pub fn finish<T>(self, value: Option<T>) -> Result<T> {
        match value {
            Some(value) if self.issues.is_empty() => Ok(value),
            _ => Err(Error::Invalid(self.issues)),
        }
    }
}

fn captured_slot<'a>(mut slot: &'a mut Value, location: &[Value]) -> Option<&'a mut Value> {
    for key in location {
        slot = match key {
            Value::String(key) => slot.get_mut(key),
            Value::Number(index) => index
                .as_u64()
                .and_then(|index| slot.get_mut(index as usize)),
            _ => None,
        }?;
    }
    Some(slot)
}

pub type SchemaRef = openapi::RefOr<openapi::Schema>;

/// A type that can be read from JSON, a query string, a path or a form.
pub trait FromInput: Sized {
    /// What the rules of a field apply to: the value inside `Option` and `Patch`.
    type Inner;
    /// Lists collect every value of a repeated query or form key.
    const MANY: bool = false;

    /// The value of an absent field without a default. `None` means the field is required.
    fn absent() -> Option<Self> {
        None
    }

    /// How a field of this type appears in the OpenAPI document.
    fn schema_ref() -> SchemaRef;

    /// Adds the named schemas `schema_ref` refers to.
    fn collect_schemas(_schemas: &mut Vec<(String, SchemaRef)>) {}

    fn read(
        value: &Value,
        reader: &mut Reader,
        rule: &dyn Fn(Self::Inner) -> Result<Self::Inner, Fault>,
    ) -> Option<Self>;
}

/// A PATCH field: left out, or given (as `null` or a value). Python's `model_fields_set`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Patch<T> {
    #[default]
    Unset,
    Set(Option<T>),
}

impl<T> Patch<T> {
    /// `Some(None)` clears the field.
    pub fn into_option(self) -> Option<Option<T>> {
        match self {
            Self::Unset => None,
            Self::Set(value) => Some(value),
        }
    }
}

impl<T: FromInput> FromInput for Option<T> {
    type Inner = T::Inner;
    const MANY: bool = T::MANY;

    fn schema_ref() -> SchemaRef {
        let null = openapi::ObjectBuilder::new().schema_type(Type::Null);
        openapi::schema::AnyOfBuilder::new()
            .item(T::schema_ref())
            .item(null)
            .into()
    }

    fn collect_schemas(schemas: &mut Vec<(String, SchemaRef)>) {
        T::collect_schemas(schemas);
    }

    fn read(
        value: &Value,
        reader: &mut Reader,
        rule: &dyn Fn(Self::Inner) -> Result<Self::Inner, Fault>,
    ) -> Option<Self> {
        if value.is_null() {
            Some(None)
        } else {
            T::read(value, reader, rule).map(Some)
        }
    }
}

impl<T: FromInput> FromInput for Patch<T> {
    type Inner = T::Inner;

    fn absent() -> Option<Self> {
        Some(Self::Unset)
    }

    fn schema_ref() -> SchemaRef {
        Option::<T>::schema_ref()
    }

    fn collect_schemas(schemas: &mut Vec<(String, SchemaRef)>) {
        T::collect_schemas(schemas);
    }

    fn read(
        value: &Value,
        reader: &mut Reader,
        rule: &dyn Fn(Self::Inner) -> Result<Self::Inner, Fault>,
    ) -> Option<Self> {
        Option::<T>::read(value, reader, rule).map(Self::Set)
    }
}

impl<T: FromInput> FromInput for Vec<T> {
    type Inner = Self;
    const MANY: bool = true;

    fn schema_ref() -> SchemaRef {
        openapi::ArrayBuilder::new().items(T::schema_ref()).into()
    }

    fn collect_schemas(schemas: &mut Vec<(String, SchemaRef)>) {
        T::collect_schemas(schemas);
    }

    fn read(
        value: &Value,
        reader: &mut Reader,
        rule: &dyn Fn(Self) -> Result<Self, Fault>,
    ) -> Option<Self> {
        let Value::Array(items) = value else {
            reader.refuse(
                value,
                Fault::new("list_type", "Input should be a valid list"),
            );
            return None;
        };
        let read: Vec<Option<T>> = items
            .iter()
            .enumerate()
            .map(|(index, item)| reader.within(index, |reader| T::read(item, reader, &Ok)))
            .collect();
        let list = read.into_iter().collect::<Option<Self>>()?;
        reader.take(value, rule(list))
    }
}

/// A type read by one function from one JSON value.
macro_rules! leaf {
    ($($(#[$meta:meta])* $name:ty, $schema:expr => $parse:expr;)+) => {$(
        $(#[$meta])*
        impl FromInput for $name {
            type Inner = Self;

            fn schema_ref() -> SchemaRef {
                $schema
            }

            fn read(
                value: &Value,
                reader: &mut Reader,
                rule: &dyn Fn(Self) -> Result<Self, Fault>,
            ) -> Option<Self> {
                let parse: fn(&Value) -> Result<Self, Fault> = $parse;
                let parsed = parse(value).and_then(rule);
                let parsed = reader.take(value, parsed)?;
                reader.capture(&parsed, value);
                Some(parsed)
            }
        }
    )+};
}

// Most leaves already serialize in the form Pydantic uses in JSON mode.
trait McpScalar {
    fn mcp_json(&self) -> Value;

    fn mcp_receipt(&self, _original: &Value) -> Value {
        self.mcp_json()
    }
}

macro_rules! serialized_leaf {
    ($($kind:ty),+ $(,)?) => {$(
        impl McpScalar for $kind {
            fn mcp_json(&self) -> Value { json!(self) }
        }
    )+};
}

serialized_leaf!(
    String, bool, i32, i64, f64, Quantity, Uuid, NaiveDate,
    Map<String, Value>, Value,
);

impl McpScalar for Decimal {
    fn mcp_json(&self) -> Value {
        json!(self)
    }

    fn mcp_receipt(&self, original: &Value) -> Value {
        scientific_decimal_text(original).map_or_else(|| json!(self), Value::String)
    }
}

fn scientific_decimal_text(original: &Value) -> Option<String> {
    let number = original.as_number().map(ToString::to_string);
    let text = original.as_str().or(number.as_deref())?.trim();
    let sign = if text.starts_with('-') { "-" } else { "" };
    let unsigned = text.trim_start_matches(['+', '-']);
    let (mantissa, exponent) = if let Some((mantissa, exponent)) = unsigned.split_once(['e', 'E']) {
        (mantissa, exponent.parse::<i32>().ok()?)
    } else {
        (unsigned, 0)
    };
    let places = mantissa.split_once('.').map_or(0, |(_, fraction)| {
        fraction.bytes().filter(u8::is_ascii_digit).count()
    });
    let exponent = exponent.checked_sub(i32::try_from(places).ok()?)?;
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let digits = digits.trim_start_matches('0');
    let digits = if digits.is_empty() { "0" } else { digits };
    let adjusted = exponent.checked_add(i32::try_from(digits.len() - 1).ok()?)?;
    if exponent <= 0 && adjusted >= -6 {
        return None;
    }
    let (first, rest) = digits.split_at(1);
    let point = if rest.is_empty() { "" } else { "." };
    Some(format!("{sign}{first}{point}{rest}E{adjusted:+}"))
}

impl McpScalar for StrictInt {
    fn mcp_json(&self) -> Value {
        json!(self.0)
    }
}

impl McpScalar for Email {
    fn mcp_json(&self) -> Value {
        json!(self.0)
    }
}

impl McpScalar for DateInput {
    fn mcp_json(&self) -> Value {
        use crate::domain::time::Timestamp;
        match self {
            Self::Naive(date) => json!(Timestamp::from(*date)),
            Self::Aware(date) if date.offset().local_minus_utc() == 0 => {
                json!(format!("{}Z", Timestamp::from(date.naive_local())))
            }
            Self::Aware(date) => json!(format!(
                "{}{}",
                Timestamp::from(date.naive_local()),
                date.offset()
            )),
        }
    }
}

fn simple(kind: Type, format: Option<&str>) -> SchemaRef {
    openapi::ObjectBuilder::new()
        .schema_type(kind)
        .format(format.map(|name| openapi::SchemaFormat::Custom(name.to_owned())))
        .into()
}

/// The schema shows numbers or decimal text. The decoder also accepts scientific notation.
fn decimal_schema() -> SchemaRef {
    openapi::schema::AnyOfBuilder::new()
        .item(simple(Type::Number, None))
        .item(
            openapi::ObjectBuilder::new()
                .schema_type(Type::String)
                .format(Some(openapi::SchemaFormat::Custom("decimal".into())))
                .pattern(Some(decimal_pattern(None))),
        )
        .into()
}

fn decimal_pattern(precision: Option<(u32, u32)>) -> String {
    let prefix = r"^(?!^[-+.]*$)[+-]?0*";
    let Some((max_digits, places)) = precision else {
        return format!(r"{prefix}\d*\.?\d*$");
    };
    let whole = max_digits - places;
    let digits_and_point = max_digits + 1;
    // Lead and trailing zeros are ignored when measuring precision. Anchor the
    // integer alternative too, since JSON Schema patterns otherwise match prefixes.
    format!(
        r"{prefix}(?:\d{{0,{whole}}}|(?=[\d.]{{1,{digits_and_point}}}0*$)\d{{0,{whole}}}\.\d{{0,{places}}}0*$)$"
    )
}

const QUANTITY_DIGITS: u32 = 14;
const QUANTITY_PLACES: u32 = 4;

fn quantity_schema() -> SchemaRef {
    let mut schema = decimal_schema();
    InputConstraint::DecimalPrecision(QUANTITY_DIGITS, QUANTITY_PLACES).apply(&mut schema);
    schema
}

leaf! {
    String, simple(Type::String, None) => |value| text(value).map(str::to_owned);
    bool, simple(Type::Boolean, None) => boolean;
    i32, simple(Type::Integer, None) => |value| integer(value).and_then(|number| i32::try_from(number).map_err(|_| too_large()));
    i64, simple(Type::Integer, None) => integer;
    StrictInt, simple(Type::Integer, None) => |value| {
        value.as_i64().map(StrictInt).ok_or_else(|| Fault::new("int_type", "Input should be a valid integer"))
    };
    f64, simple(Type::Number, None) => float;
    Decimal, decimal_schema() => decimal;
    /// Columns are numeric(14, 4), and Python checks it on every quantity that comes in.
    Quantity, quantity_schema() => |value| decimal(value)
        .and_then(digits(QUANTITY_DIGITS, QUANTITY_PLACES))
        .map(Quantity);
    Uuid, simple(Type::String, Some("uuid")) => uuid;
    NaiveDate, simple(Type::String, Some("date")) => date;
    DateInput, simple(Type::String, Some("date-time")) => date_time;
    Email, simple(Type::String, Some("email")) => |value| {
        normalize_email(python_strip(text(value)?)).map(Email).map_err(|reason| {
            Fault::new("value_error", format!("value is not a valid email address: {reason}"))
                .with(json!({"reason": reason}))
        })
    };
    /// `dict[str, Any]`
    Map<String, Value>, simple(Type::Object, None) => |value| {
        value.as_object().cloned().ok_or_else(|| Fault::new("dict_type", "Input should be a valid dictionary"))
    };
    /// `Any`
    Value, openapi::ObjectBuilder::new().schema_type(openapi::schema::SchemaType::AnyValue).into() => |value| Ok(value.clone());
}

fn text_enum_schema<T: TextEnum>() -> SchemaRef {
    openapi::ObjectBuilder::new()
        .schema_type(Type::String)
        .enum_values(Some(T::ALL.iter().map(|item| item.as_str())))
        .into()
}

impl<T: TextEnum> FromInput for T {
    type Inner = Self;

    /// As FastAPI: a `Literal` is written in place, an enum has a name. A parameter cannot add
    /// the named schema to the document; some response must, as in Python.
    fn schema_ref() -> SchemaRef {
        if T::IS_LITERAL {
            text_enum_schema::<T>()
        } else {
            openapi::Ref::from_schema_name(T::NAME).into()
        }
    }

    fn collect_schemas(schemas: &mut Vec<(String, SchemaRef)>) {
        if !T::IS_LITERAL {
            schemas.push((T::NAME.to_owned(), text_enum_schema::<T>()));
        }
    }

    fn read(
        value: &Value,
        reader: &mut Reader,
        rule: &dyn Fn(Self) -> Result<Self, Fault>,
    ) -> Option<Self> {
        let parsed = value.as_str().and_then(T::parse).ok_or_else(|| {
            let quoted: Vec<String> = T::ALL
                .iter()
                .map(|item| format!("'{}'", item.as_str()))
                .collect();
            let expected = match quoted.split_last() {
                Some((last, rest)) if !rest.is_empty() => format!("{} or {last}", rest.join(", ")),
                _ => quoted.concat(),
            };
            let kind = if T::IS_LITERAL {
                "literal_error"
            } else {
                "enum"
            };
            Fault::new(kind, format!("Input should be {expected}"))
                .with(json!({"expected": expected}))
        });
        reader.take(value, parsed.and_then(rule))
    }
}

/// `Field(strict=True)` on an integer: only a JSON integer, no text, float or boolean.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StrictInt(pub i64);

/// Pydantic's `EmailStr`: checked, with the domain in lower case.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Email(pub String);

/// Python's `datetime` field: the offset is kept when the caller sent one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DateInput {
    Naive(NaiveDateTime),
    Aware(DateTime<FixedOffset>),
}

impl DateInput {
    /// The instant, reading a value without an offset as UTC.
    pub fn to_utc(self) -> DateTime<Utc> {
        match self {
            Self::Naive(value) => value.and_utc(),
            Self::Aware(value) => value.to_utc(),
        }
    }
}

fn text(value: &Value) -> Result<&str, Fault> {
    value
        .as_str()
        .ok_or_else(|| Fault::new("string_type", "Input should be a valid string"))
}

fn boolean(value: &Value) -> Result<bool, Fault> {
    let parsed = match value {
        Value::Bool(flag) => Some(*flag),
        Value::Number(number) => match number.as_f64() {
            Some(0.0) => Some(false),
            Some(1.0) => Some(true),
            _ => None,
        },
        Value::String(text) => match text.to_ascii_lowercase().as_str() {
            "1" | "true" | "t" | "yes" | "y" | "on" => Some(true),
            "0" | "false" | "f" | "no" | "n" | "off" => Some(false),
            _ => None,
        },
        _ => return Err(Fault::new("bool_type", "Input should be a valid boolean")),
    };
    parsed.ok_or_else(|| {
        Fault::new(
            "bool_parsing",
            "Input should be a valid boolean, unable to interpret input",
        )
    })
}

fn too_large() -> Fault {
    Fault::new(
        "int_parsing_size",
        "Unable to parse input string as an integer, exceeded maximum size",
    )
}

fn integer(value: &Value) -> Result<i64, Fault> {
    match value {
        Value::Bool(flag) => Ok(i64::from(*flag)),
        Value::Number(number) => {
            if let Some(whole) = number.as_i64() {
                return Ok(whole);
            }
            let float = number.as_f64().unwrap_or(f64::INFINITY);
            if float.fract() != 0.0 {
                return Err(Fault::new(
                    "int_from_float",
                    "Input should be a valid integer, got a number with a fractional part",
                ));
            }
            number
                .to_string()
                .trim_end_matches(".0")
                .parse()
                .map_err(|_| too_large())
        }
        Value::String(text) => {
            let digits = text.trim().replace('_', "");
            let whole = match digits.split_once('.') {
                Some((whole, zeros))
                    if !zeros.is_empty() && zeros.bytes().all(|byte| byte == b'0') =>
                {
                    whole
                }
                _ => &digits,
            };
            whole.parse::<i64>().map_err(|cause| match cause.kind() {
                std::num::IntErrorKind::PosOverflow | std::num::IntErrorKind::NegOverflow => {
                    too_large()
                }
                _ => Fault::new(
                    "int_parsing",
                    "Input should be a valid integer, unable to parse string as an integer",
                ),
            })
        }
        _ => Err(Fault::new("int_type", "Input should be a valid integer")),
    }
}

fn float(value: &Value) -> Result<f64, Fault> {
    let parsed = match value {
        Value::Bool(flag) => Some(f64::from(u8::from(*flag))),
        Value::Number(number) => number.as_f64(),
        Value::String(text) => text.trim().parse().ok(),
        _ => return Err(Fault::new("float_type", "Input should be a valid number")),
    };
    parsed.ok_or_else(|| {
        Fault::new(
            "float_parsing",
            "Input should be a valid number, unable to parse string as a number",
        )
    })
}

fn decimal(value: &Value) -> Result<Decimal, Fault> {
    let text = match value {
        Value::Number(number) => number.to_string(),
        Value::String(text) => text.trim().to_owned(),
        _ => {
            return Err(Fault::new(
                "decimal_type",
                "Decimal input should be an integer, float, string or Decimal object",
            ));
        }
    };
    let unsigned = text.trim_start_matches(['+', '-']).to_ascii_lowercase();
    if ["nan", "snan", "inf", "infinity"].contains(&unsigned.as_str()) {
        return Err(Fault::new(
            "finite_number",
            "Input should be a finite number",
        ));
    }
    // ponytail: rust_decimal keeps 28 digits, Python has no limit. Columns hold at most 18.
    let parsed = if unsigned.contains('e') {
        Decimal::from_scientific(&text)
    } else {
        Decimal::from_str_exact(&text)
    };
    parsed.map_err(|_| Fault::new("decimal_parsing", "Input should be a valid decimal"))
}

fn uuid(value: &Value) -> Result<Uuid, Fault> {
    let Some(text) = value.as_str() else {
        return Err(Fault::new(
            "uuid_type",
            "UUID input should be a string, bytes or UUID object",
        ));
    };
    Uuid::parse_str(text).map_err(|cause| {
        // The library Pydantic uses, but this version counts characters from zero.
        let text = cause.to_string();
        let reason = match text.rsplit_once(" at ") {
            Some((what, index)) => match index.parse::<usize>() {
                Ok(index) => format!("{what} at {}", index + 1),
                Err(_) => text,
            },
            None => text,
        };
        Fault::new(
            "uuid_parsing",
            format!("Input should be a valid UUID, {reason}"),
        )
        .with(json!({"error": reason}))
    })
}

fn part(text: &str, range: std::ops::Range<usize>, name: &str) -> Result<u32, String> {
    let digits = text.get(range).ok_or("input is too short")?;
    if !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(format!("invalid character in {name}"));
    }
    digits
        .parse()
        .map_err(|_| format!("invalid character in {name}"))
}

/// `YYYY-MM-DD`, with the reason in Pydantic's words.
fn parse_date(text: &str) -> Result<NaiveDate, String> {
    if text.len() < 10 {
        return Err("input is too short".into());
    }
    let year = part(text, 0..4, "year")?;
    let separator = |index: usize| text.as_bytes().get(index) == Some(&b'-');
    if !separator(4) || !separator(7) {
        return Err("invalid date separator, expected `-`".into());
    }
    let (month, day) = (part(text, 5..7, "month")?, part(text, 8..10, "day")?);
    if !(1..=12).contains(&month) {
        return Err("month value is outside expected range of 1-12".into());
    }
    i32::try_from(year)
        .ok()
        .and_then(|year| NaiveDate::from_ymd_opt(year, month, day))
        .ok_or_else(|| "day value is outside expected range".into())
}

fn parse_date_time(text: &str) -> Result<DateInput, String> {
    let day = parse_date(text)?;
    let Some(rest) = text.get(10..).filter(|rest| !rest.is_empty()) else {
        return Ok(DateInput::Naive(day.and_time(NaiveTime::MIN)));
    };
    let Some(clock) = rest.strip_prefix(['T', 't', ' ', '_']) else {
        return Err("invalid datetime separator, expected `T`, `t`, `_` or space".into());
    };
    let split = clock.find(['Z', 'z', '+', '-']).unwrap_or(clock.len());
    let (clock, zone) = clock.split_at(split);
    let time = ["%H:%M:%S%.f", "%H:%M"]
        .iter()
        .find_map(|format| NaiveTime::parse_from_str(clock, format).ok())
        .ok_or("invalid character in hour")?;
    let naive = day.and_time(time);
    let offset = match zone {
        "" => return Ok(DateInput::Naive(naive)),
        "Z" | "z" => FixedOffset::east_opt(0),
        zone => parse_offset(zone),
    };
    offset
        .and_then(|offset| offset.from_local_datetime(&naive).single())
        .map(DateInput::Aware)
        .ok_or_else(|| "invalid timezone offset".into())
}

/// `+02:00`, `+0200` or `+02`.
fn parse_offset(zone: &str) -> Option<FixedOffset> {
    let (sign, digits) = zone.split_at_checked(1)?;
    let digits = digits.replace(':', "");
    let hours: i32 = digits.get(0..2)?.parse().ok()?;
    let minutes: i32 = digits.get(2..4).map_or(Some(0), |text| text.parse().ok())?;
    let seconds = hours * 3600 + minutes * 60;
    FixedOffset::east_opt(if sign == "-" { -seconds } else { seconds })
}

/// Unix seconds, or milliseconds when the number is too large for seconds.
fn from_unix(number: f64) -> Option<DateTime<Utc>> {
    let seconds = if number.abs() > 2e10 {
        number / 1000.0
    } else {
        number
    };
    // A number out of range saturates, and then gives `None`.
    let micros = (seconds * 1e6).round() as i64;
    DateTime::from_timestamp_micros(micros)
}

fn date_time(value: &Value) -> Result<DateInput, Fault> {
    let fault = |reason: &str| {
        Fault::new(
            "datetime_from_date_parsing",
            format!("Input should be a valid datetime or date, {reason}"),
        )
        .with(json!({"error": reason}))
    };
    match value {
        Value::Number(number) => number
            .as_f64()
            .and_then(from_unix)
            .map(|instant| DateInput::Aware(instant.fixed_offset()))
            .ok_or_else(|| fault("dates after 9999 are not supported as unix timestamps")),
        Value::String(text) => parse_date_time(text.trim()).map_err(|reason| fault(&reason)),
        _ => Err(Fault::new(
            "datetime_type",
            "Input should be a valid datetime",
        )),
    }
}

fn date(value: &Value) -> Result<NaiveDate, Fault> {
    let fault = |reason: &str| {
        Fault::new(
            "date_from_datetime_parsing",
            format!("Input should be a valid date or datetime, {reason}"),
        )
        .with(json!({"error": reason}))
    };
    let instant = match value {
        Value::Number(number) => number
            .as_f64()
            .and_then(from_unix)
            .map(|instant| instant.naive_utc())
            .ok_or_else(|| fault("dates after 9999 are not supported as unix timestamps"))?,
        Value::String(text) => {
            match parse_date_time(text.trim()).map_err(|reason| fault(&reason))? {
                DateInput::Naive(value) => value,
                DateInput::Aware(value) => value.naive_local(),
            }
        }
        _ => return Err(Fault::new("date_type", "Input should be a valid date")),
    };
    if instant.time() != NaiveTime::MIN {
        return Err(Fault::new(
            "date_from_datetime_inexact",
            "Datetimes provided to dates should have zero time - e.g. be exact dates",
        ));
    }
    Ok(instant.date())
}

// Field rules, named after Pydantic's `Field` arguments. Each returns a function that
// passes the value on or says what is wrong with it.

pub trait Length {
    fn length(&self) -> usize;
    /// A string counts characters, a list counts items.
    const IS_LIST: bool;
}

impl Length for String {
    const IS_LIST: bool = false;
    fn length(&self) -> usize {
        self.chars().count()
    }
}

impl<T> Length for Vec<T> {
    const IS_LIST: bool = true;
    fn length(&self) -> usize {
        self.len()
    }
}

pub fn min_length<T: Length>(least: usize) -> impl Fn(T) -> Result<T, Fault> {
    move |value| {
        let length = value.length();
        if length >= least {
            return Ok(value);
        }
        let end = if least == 1 { "" } else { "s" };
        Err(if T::IS_LIST {
            Fault::new(
                "too_short",
                format!(
                    "List should have at least {least} item{end} after validation, not {length}"
                ),
            )
            .with(json!({"field_type": "List", "min_length": least, "actual_length": length}))
        } else {
            Fault::new(
                "string_too_short",
                format!("String should have at least {least} character{end}"),
            )
            .with(json!({"min_length": least}))
        })
    }
}

pub fn max_length<T: Length>(most: usize) -> impl Fn(T) -> Result<T, Fault> {
    move |value| {
        let length = value.length();
        if length <= most {
            return Ok(value);
        }
        let end = if most == 1 { "" } else { "s" };
        Err(if T::IS_LIST {
            Fault::new(
                "too_long",
                format!("List should have at most {most} item{end} after validation, not {length}"),
            )
            .with(json!({"field_type": "List", "max_length": most, "actual_length": length}))
        } else {
            Fault::new(
                "string_too_long",
                format!("String should have at most {most} character{end}"),
            )
            .with(json!({"max_length": most}))
        })
    }
}

/// Numbers a bound applies to. Bounds are written as whole numbers.
pub trait Number: Copy {
    fn compare(self, bound: i64) -> std::cmp::Ordering;
}

impl Number for i32 {
    fn compare(self, bound: i64) -> std::cmp::Ordering {
        i64::from(self).cmp(&bound)
    }
}

impl Number for i64 {
    fn compare(self, bound: i64) -> std::cmp::Ordering {
        self.cmp(&bound)
    }
}

impl Number for StrictInt {
    fn compare(self, bound: i64) -> std::cmp::Ordering {
        self.0.cmp(&bound)
    }
}

impl Number for Decimal {
    fn compare(self, bound: i64) -> std::cmp::Ordering {
        self.cmp(&Self::from(bound))
    }
}

impl Number for Quantity {
    fn compare(self, bound: i64) -> std::cmp::Ordering {
        self.0.compare(bound)
    }
}

macro_rules! bounds {
    ($($name:ident, $kind:literal, $words:literal, $test:ident;)+) => {$(
        pub fn $name<T: Number>(bound: i64) -> impl Fn(T) -> Result<T, Fault> {
            move |value| {
                if value.compare(bound).$test() {
                    return Ok(value);
                }
                Err(Fault::new($kind, format!("Input should be {} {bound}", $words))
                    .with(json!({stringify!($name): bound})))
            }
        }
    )+};
}

bounds! {
    ge, "greater_than_equal", "greater than or equal to", is_ge;
    gt, "greater_than", "greater than", is_gt;
    le, "less_than_equal", "less than or equal to", is_le;
    lt, "less_than", "less than", is_lt;
}

pub trait AsDecimal: Copy {
    fn as_decimal(self) -> Decimal;
}

impl AsDecimal for Decimal {
    fn as_decimal(self) -> Decimal {
        self
    }
}

impl AsDecimal for Quantity {
    fn as_decimal(self) -> Decimal {
        self.0
    }
}

/// `Field(max_digits=…, decimal_places=…)`. List it before the bounds, as Pydantic checks it.
pub fn digits<T: AsDecimal>(
    max_digits: u32,
    decimal_places: u32,
) -> impl Fn(T) -> Result<T, Fault> {
    move |value| {
        let end = |count: u32| if count == 1 { "" } else { "s" };
        // Trailing zeros count: "1.230" has three places. Pydantic ignores them.
        let number = value.as_decimal().normalize();
        let places = number.scale();
        let total = number
            .mantissa()
            .unsigned_abs()
            .checked_ilog10()
            .map_or(0, |log| log + 1)
            .max(places);
        let whole = total - places;
        if total > max_digits {
            return Err(Fault::new(
                "decimal_max_digits",
                format!(
                    "Decimal input should have no more than {max_digits} digit{} in total",
                    end(max_digits)
                ),
            )
            .with(json!({"max_digits": max_digits})));
        }
        if places > decimal_places {
            return Err(Fault::new(
                "decimal_max_places",
                format!(
                    "Decimal input should have no more than {decimal_places} decimal place{}",
                    end(decimal_places)
                ),
            )
            .with(json!({"decimal_places": decimal_places})));
        }
        let most = max_digits - decimal_places;
        if whole > most {
            return Err(Fault::new(
                "decimal_whole_digits",
                format!(
                    "Decimal input should have no more than {most} digit{} before the decimal point",
                    end(most)
                ),
            )
            .with(json!({"whole_digits": most})));
        }
        Ok(value)
    }
}

/// `Field(pattern=…)`. `matches` is the pattern written as a test; `pattern` is for the message.
pub fn pattern(
    value: String,
    pattern: &str,
    matches: impl Fn(&str) -> bool,
) -> Result<String, Fault> {
    if matches(&value) {
        return Ok(value);
    }
    Err(Fault::new(
        "string_pattern_mismatch",
        format!("String should match pattern '{pattern}'"),
    )
    .with(json!({"pattern": pattern})))
}

/// A reusable pattern rule whose expression is also included in the input schema.
pub fn matches_pattern(
    expression: &'static str,
    matches: impl Fn(&str) -> bool,
) -> impl Fn(String) -> Result<String, Fault> {
    move |value| pattern(value, expression, &matches)
}

/// `StringConstraints(strip_whitespace=True)`. List it first.
pub fn strip() -> impl Fn(String) -> Result<String, Fault> {
    |value| Ok(value.trim().to_owned())
}

/// The parts of field validation that JSON Schema can describe.
#[doc(hidden)]
pub enum InputConstraint {
    MinLength(usize),
    MaxLength(usize),
    Minimum(i64),
    ExclusiveMinimum(i64),
    Maximum(i64),
    ExclusiveMaximum(i64),
    DecimalPrecision(u32, u32),
    Pattern(&'static str),
}

impl InputConstraint {
    fn apply(&self, schema: &mut SchemaRef) {
        use openapi::schema::SchemaType;

        let openapi::RefOr::T(schema) = schema else {
            return;
        };
        match schema {
            Schema::AnyOf(variants) => variants.items.iter_mut().for_each(|item| self.apply(item)),
            Schema::Array(array) => match self {
                Self::MinLength(length) => array.min_items = Some(*length),
                Self::MaxLength(length) => array.max_items = Some(*length),
                _ => {}
            },
            Schema::Object(object) => match (&object.schema_type, self) {
                (SchemaType::Type(Type::String), Self::MinLength(length)) => {
                    object.min_length = Some(*length)
                }
                (SchemaType::Type(Type::String), Self::MaxLength(length)) => {
                    object.max_length = Some(*length)
                }
                (SchemaType::Type(Type::String), Self::Pattern(pattern)) => {
                    object.pattern = Some((*pattern).into())
                }
                (SchemaType::Type(Type::String), Self::DecimalPrecision(max_digits, places)) => {
                    object.pattern = Some(decimal_pattern(Some((*max_digits, *places))))
                }
                (SchemaType::Type(Type::Number | Type::Integer), rule) => match rule {
                    Self::Minimum(value) => object.minimum = Some((*value).into()),
                    Self::ExclusiveMinimum(value) => {
                        object.exclusive_minimum = Some((*value).into())
                    }
                    Self::Maximum(value) => object.maximum = Some((*value).into()),
                    Self::ExclusiveMaximum(value) => {
                        object.exclusive_maximum = Some((*value).into())
                    }
                    Self::DecimalPrecision(_, places) => {
                        object.multiple_of = Some(10f64.powf(-f64::from(*places)).into())
                    }
                    _ => {}
                },
                _ => {}
            },
            _ => {}
        }
    }
}

/// A field of an `input!` struct as the OpenAPI document shows it.
pub struct InputField {
    name: &'static str,
    required: bool,
    schema: SchemaRef,
}

impl InputField {
    pub fn new<T: FromInput>(name: &'static str, has_default: bool) -> Self {
        Self {
            name: name.strip_prefix("r#").unwrap_or(name),
            required: !has_default && T::absent().is_none(),
            schema: T::schema_ref(),
        }
    }

    #[doc(hidden)]
    pub fn constrain(mut self, constraint: InputConstraint) -> Self {
        constraint.apply(&mut self.schema);
        self
    }
}

/// The schema name of a request model. One that is also a response has Pydantic's `-Input` name:
/// `DocumentTemplateInput` is `DocumentTemplate-Input` in the document.
pub fn model_name(name: &'static str) -> String {
    match name.strip_suffix("Input") {
        Some(model) => format!("{model}-Input"),
        None => name.to_owned(),
    }
}

/// Marks request models, whose optional fields stay optional in `api::finish_document`.
pub const REQUEST_MODEL: &str = "x-request-model";

pub fn model_schema(fields: Vec<InputField>, strict: bool) -> SchemaRef {
    let mark = openapi::extensions::ExtensionsBuilder::new()
        .add(REQUEST_MODEL, true)
        .build();
    let mut model = openapi::ObjectBuilder::new().extensions(Some(mark));
    if strict {
        model = model
            .additional_properties(Some(openapi::schema::AdditionalProperties::FreeForm(false)));
    }
    for field in fields {
        if field.required {
            model = model.required(field.name);
        }
        model = model.property(field.name, field.schema);
    }
    model.into()
}

pub fn model_parameters(
    fields: Vec<InputField>,
    place: Option<openapi::path::ParameterIn>,
) -> Vec<openapi::path::Parameter> {
    let parameter = |field: InputField| {
        openapi::path::ParameterBuilder::new()
            .name(field.name)
            .parameter_in(place.clone().unwrap_or(openapi::path::ParameterIn::Query))
            .required(if field.required {
                openapi::Required::True
            } else {
                openapi::Required::False
            })
            .schema(Some(field.schema))
            .build()
    };
    fields.into_iter().map(parameter).collect()
}

/// Declares a request model: the struct, its `FromInput` and its OpenAPI schema.
///
/// ```ignore
/// input! {
///     #[derive(Debug)]
///     pub struct LocationUpdate {
///         pub name: Option<String> = None, [min_length(1)];
///         pub is_archived: Option<bool> = None;
///     }
/// }
/// ```
///
/// `= value` is the default; without one the field is required. `[rule, ...]` are functions
/// from this module or your own `fn(T) -> Result<T, Fault>`, applied inside `Option` and
/// `Patch`. Write `strict` after the braces for `extra="forbid"`, and `check function` for a
/// `@model_validator(mode="after")`: `fn(&Self) -> Result<(), Fault>`.
#[macro_export]
macro_rules! input {
    (
        $(#[$meta:meta])*
        $vis:vis struct $name:ident {
            $(
                $(#[$field_meta:meta])*
                $field_vis:vis $field:ident : $type:ty $(= $default:expr)? $(, $rules:tt)? ;
            )*
        }
        $($options:tt)*
    ) => {
        $(#[$meta])*
        $vis struct $name {
            $($(#[$field_meta])* $field_vis $field: $type),*
        }

        impl utoipa::PartialSchema for $name {
            fn schema() -> $crate::api::input::SchemaRef {
                $crate::api::input::model_schema(Self::input_fields(), $crate::input!(@strict $($options)*))
            }
        }

        impl utoipa::ToSchema for $name {
            fn name() -> std::borrow::Cow<'static, str> {
                $crate::api::input::model_name(stringify!($name)).into()
            }

            fn schemas(schemas: &mut Vec<(String, $crate::api::input::SchemaRef)>) {
                let _ = &schemas; // Unused by a form with files only.
                $(<$type as $crate::api::input::FromInput>::collect_schemas(schemas);)*
            }
        }

        impl utoipa::IntoParams for $name {
            fn into_params(
                place: impl Fn() -> Option<utoipa::openapi::path::ParameterIn>,
            ) -> Vec<utoipa::openapi::path::Parameter> {
                $crate::api::input::model_parameters(Self::input_fields(), place())
            }
        }

        impl $name {
            fn input_fields() -> Vec<$crate::api::input::InputField> {
                vec![$({
                    let field = $crate::api::input::InputField::new::<$type>(
                        stringify!($field),
                        $crate::input!(@has_default $($default)?),
                    );
                    $crate::input!(@field_schema field $($rules)?)
                }),*]
            }
        }

        impl $crate::api::extract::FromPairs for $name {
            const MANY_FIELDS: &'static [(&'static str, bool)] =
                &[$((stringify!($field), <$type as $crate::api::input::FromInput>::MANY)),*];
        }

        impl $crate::api::input::FromInput for $name {
            type Inner = Self;

            fn schema_ref() -> $crate::api::input::SchemaRef {
                utoipa::openapi::Ref::from_schema_name($crate::api::input::model_name(stringify!($name))).into()
            }

            fn collect_schemas(schemas: &mut Vec<(String, $crate::api::input::SchemaRef)>) {
                schemas.push(($crate::api::input::model_name(stringify!($name)), <Self as utoipa::PartialSchema>::schema()));
                <Self as utoipa::ToSchema>::schemas(schemas);
            }

            fn read(
                value: &serde_json::Value,
                reader: &mut $crate::api::input::Reader,
                rule: &dyn Fn(Self) -> Result<Self, $crate::api::input::Fault>,
            ) -> Option<Self> {
                let _fields = reader.object(value)?;
                $(
                    let default: Option<$type> = None;
                    $(let default = default.or_else(|| Some($default));)?
                    let $field = reader.field::<$type>(value, stringify!($field), default, &|item| {
                        $crate::input!(@validate item $($rules)?)
                    });
                )*
                $crate::input!(@options reader, _fields, [$(stringify!($field)),*], $($options)*);
                let model = Self { $($field: $field?),* };
                $crate::input!(@check reader, value, model, $($options)*);
                match rule(model) {
                    Ok(model) => Some(model),
                    Err(fault) => {
                        reader.refuse(value, fault);
                        None
                    }
                }
            }
        }
    };
    (@validate $item:ident) => { Ok($item) };
    (@validate $item:ident [$($rule:expr),+ $(,)?]) => {{
        $(let $item = ($rule)($item)?;)+
        Ok($item)
    }};
    (@strict strict $($rest:tt)*) => { true };
    (@strict $($rest:tt)*) => { false };
    (@field_schema $field:ident) => { $field };
    (@field_schema $field:ident [$($rules:tt)*]) => { $crate::input!(@schema_rules $field; $($rules)*) };
    (@schema_rules $field:expr;) => { $field };
    (@schema_rules $field:expr; $rule:ident($($arg:expr),* $(,)?) $(, $($rest:tt)*)?) => {
        $crate::input!(@schema_rules $crate::input!(@constraint $field; $rule($($arg),*)); $($($rest)*)?)
    };
    (@schema_rules $field:expr; $rule:expr $(, $($rest:tt)*)?) => {
        $crate::input!(@schema_rules $field; $($($rest)*)?)
    };
    (@constraint $field:expr; min_length($arg:expr)) => { $field.constrain($crate::api::input::InputConstraint::MinLength($arg)) };
    (@constraint $field:expr; max_length($arg:expr)) => { $field.constrain($crate::api::input::InputConstraint::MaxLength($arg)) };
    (@constraint $field:expr; ge($arg:expr)) => { $field.constrain($crate::api::input::InputConstraint::Minimum($arg)) };
    (@constraint $field:expr; gt($arg:expr)) => { $field.constrain($crate::api::input::InputConstraint::ExclusiveMinimum($arg)) };
    (@constraint $field:expr; le($arg:expr)) => { $field.constrain($crate::api::input::InputConstraint::Maximum($arg)) };
    (@constraint $field:expr; lt($arg:expr)) => { $field.constrain($crate::api::input::InputConstraint::ExclusiveMaximum($arg)) };
    (@constraint $field:expr; digits($digits:expr, $places:expr)) => { $field.constrain($crate::api::input::InputConstraint::DecimalPrecision($digits, $places)) };
    (@constraint $field:expr; matches_pattern($pattern:expr, $matcher:expr)) => { $field.constrain($crate::api::input::InputConstraint::Pattern($pattern)) };
    (@constraint $field:expr; $rule:ident($($arg:expr),*)) => { $field };
    (@has_default) => { false };
    (@has_default $default:expr) => { true };
    (@options $reader:ident, $fields:ident, $known:expr, strict $($rest:tt)*) => {
        $reader.forbid_extra($fields, &$known);
    };
    (@options $reader:ident, $fields:ident, $known:expr, $($rest:tt)*) => {
        $reader.forbid_mcp_extra($fields, &$known);
    };
    (@check $reader:ident, $value:ident, $model:ident, strict $($rest:tt)*) => {
        $crate::input!(@check $reader, $value, $model, $($rest)*);
    };
    (@check $reader:ident, $value:ident, $model:ident, check $check:expr) => {
        if let Err(fault) = $check(&$model) {
            $reader.refuse($value, fault);
            return None;
        }
    };
    (@check $reader:ident, $value:ident, $model:ident,) => {};
}

/// An ordinary serde struct as a request model, for models the macro does not fit.
///
/// A serde error becomes one 422 entry at the body: less precise than `input!`.
#[derive(Debug, Clone)]
pub struct Plain<T>(pub T);

pub trait Validate: DeserializeOwned {
    /// Record faults with `reader.within("field", |reader| reader.refuse(...))`.
    fn validate(&self, _reader: &mut Reader) {}
}

impl<T: Validate + ToSchema> FromInput for Plain<T> {
    type Inner = Self;

    fn schema_ref() -> SchemaRef {
        openapi::Ref::from_schema_name(T::name()).into()
    }

    fn collect_schemas(schemas: &mut Vec<(String, SchemaRef)>) {
        schemas.push((T::name().into_owned(), T::schema()));
        T::schemas(schemas);
    }

    fn read(
        value: &Value,
        reader: &mut Reader,
        rule: &dyn Fn(Self) -> Result<Self, Fault>,
    ) -> Option<Self> {
        let parsed = match serde_json::from_value::<T>(value.clone()) {
            Ok(parsed) => parsed,
            Err(cause) => {
                reader.refuse(value, Fault::value_error(cause));
                return None;
            }
        };
        let before = reader.issues.len();
        parsed.validate(reader);
        if reader.issues.len() > before {
            return None;
        }
        reader.take(value, rule(Self(parsed)))
    }
}

impl<T: PartialSchema> PartialSchema for Plain<T> {
    fn schema() -> openapi::RefOr<openapi::Schema> {
        T::schema()
    }
}

impl<T: ToSchema> ToSchema for Plain<T> {
    fn name() -> std::borrow::Cow<'static, str> {
        T::name()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text_enum;

    text_enum! { enum Three { A = "a", B = "b", C = "c" } }
    text_enum! { enum Two { A = "a", B = "b" } }
    text_enum! { enum XOrY: Literal { X = "x", Y = "y" } }

    input! {
        #[derive(Debug)]
        #[allow(dead_code)]
        struct Sub {
            x: i64, [ge(1)];
        }
    }

    fn is_v(value: String) -> Result<String, Fault> {
        if value == "v" {
            Ok(value)
        } else {
            Err(Fault::value_error("bad v"))
        }
    }

    fn lowercase(value: String) -> Result<String, Fault> {
        pattern(value, "^[a-z]+$", |text| {
            !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_lowercase())
        })
    }

    input! {
        #[derive(Debug)]
        #[allow(dead_code)]
        struct Model {
            s: String = "ok".into(), [min_length(2), max_length(4)];
            s1: String = "o".into(), [min_length(1), max_length(1)];
            i: i64 = 5, [ge(1), le(9)];
            i2: i64 = 5, [gt(1), lt(9)];
            si: StrictInt = StrictInt(5);
            b: bool = true;
            f: f64 = 1.0;
            d: Decimal = Decimal::ONE, [digits(5, 2), le(999), gt(0)];
            d1: Decimal = Decimal::ONE, [digits(5, 1)];
            d0: Decimal = Decimal::ONE;
            u: Option<Uuid> = None;
            dt: Option<DateInput> = None;
            da: Option<NaiveDate> = None;
            k: Three = Three::A;
            k2: Two = Two::A;
            l: Vec<i64> = vec![1, 2], [min_length(2), max_length(3)];
            l1: Vec<i64> = vec![1], [min_length(1), max_length(1)];
            subs: Vec<Sub> = vec![];
            sub: Option<Sub> = None;
            e: Email = Email("a@b.com".into());
            lit: XOrY = XOrY::X;
            obj: Map<String, Value> = Map::new();
            pat: String = "ab".into(), [lowercase];
            v: String = "v".into(), [is_v];
        }
        strict
    }

    fn read<T: FromInput<Inner = T>>(value: &Value) -> Result<T> {
        let mut reader = Reader::default();
        let model = reader.within("body", |reader| T::read(value, reader, &Ok));
        reader.finish(model)
    }

    fn issues<T: FromInput<Inner = T> + std::fmt::Debug>(value: &Value) -> Value {
        match read::<T>(value) {
            Err(Error::Invalid(issues)) => serde_json::to_value(issues).unwrap(),
            other => panic!("expected a 422, got {other:?}"),
        }
    }

    /// Every case was recorded from Pydantic 2.13 and FastAPI (the Python lock file's versions).
    #[test]
    fn refuses_what_pydantic_refuses_in_the_same_words() {
        let golden: Vec<Value> =
            serde_json::from_str(include_str!("../../tests/it/fixtures/pydantic_golden.json"))
                .unwrap();
        let mut wrong = Vec::new();
        for case in &golden {
            let body = json!({case["field"].as_str().unwrap(): case["value"]});
            let got = match read::<Model>(&body) {
                Ok(_) => Value::Null,
                Err(Error::Invalid(issues)) => serde_json::to_value(issues).unwrap(),
                Err(other) => panic!("{other}"),
            };
            let expected = case.get("detail").cloned().unwrap_or_default();
            if got != expected {
                wrong.push(format!("{body}\n  got  {got}\n  want {expected}"));
            }
        }
        assert!(
            wrong.is_empty(),
            "{} of {}\n{}",
            wrong.len(),
            golden.len(),
            wrong.join("\n")
        );
    }

    #[test]
    fn lists_every_fault_in_field_order() {
        let got = issues::<Model>(&json!({"i": 0, "s": "a", "zz": 1}));
        let kinds: Vec<&str> = got
            .as_array()
            .unwrap()
            .iter()
            .map(|issue| issue["type"].as_str().unwrap())
            .collect();
        assert_eq!(
            kinds,
            ["string_too_short", "greater_than_equal", "extra_forbidden"]
        );
        assert_eq!(issues::<Sub>(&json!({}))[0]["loc"], json!(["body", "x"]));
    }

    #[test]
    fn quantities_hold_ten_whole_digits_and_four_places() {
        input! {
            #[derive(Debug)]
            #[allow(dead_code)]
            struct Line {
                qty: Quantity;
            }
        }
        assert!(read::<Line>(&json!({"qty": "9999999999.9999"})).is_ok());
        for (value, kind) in [
            (json!(1.00001), "decimal_max_places"),
            (json!("12345678901"), "decimal_whole_digits"),
        ] {
            assert_eq!(issues::<Line>(&json!({"qty": value}))[0]["type"], kind);
        }
    }

    #[test]
    fn patch_fields_know_whether_they_were_sent() {
        input! {
            #[derive(Debug)]
            struct Change {
                name: Patch<String>, [min_length(1)];
            }
        }
        let name = |body: Value| read::<Change>(&body).unwrap().name;
        assert_eq!(name(json!({})), Patch::Unset);
        assert_eq!(name(json!({"name": null})), Patch::Set(None));
        assert_eq!(name(json!({"name": "a"})), Patch::Set(Some("a".into())));
        assert_eq!(
            issues::<Change>(&json!({"name": ""}))[0]["type"],
            "string_too_short"
        );
    }

    #[test]
    fn a_model_check_and_a_plain_serde_model_report_at_the_body() {
        fn not_one(model: &Pair) -> Result<(), Fault> {
            if model.a == 1 {
                Err(Fault::value_error("model bad"))
            } else {
                Ok(())
            }
        }
        input! {
            #[derive(Debug)]
            struct Pair {
                a: i64;
            }
            check not_one
        }
        let got = issues::<Pair>(&json!({"a": 1}));
        assert_eq!(
            got,
            json!([{"type": "value_error", "loc": ["body"], "msg": "Value error, model bad", "input": {"a": 1}, "ctx": {"error": {}}}])
        );

        #[derive(Debug, serde::Deserialize, ToSchema)]
        struct Loose {
            a: i64,
        }
        impl Validate for Loose {
            fn validate(&self, reader: &mut Reader) {
                if self.a == 1 {
                    reader.within("a", |reader| {
                        reader.refuse(&json!(1), Fault::value_error("not one"))
                    });
                }
            }
        }
        assert_eq!(
            issues::<Plain<Loose>>(&json!({"a": 1}))[0]["loc"],
            json!(["body", "a"])
        );
        assert_eq!(
            issues::<Plain<Loose>>(&json!({}))[0]["loc"],
            json!(["body"])
        );
    }
}
