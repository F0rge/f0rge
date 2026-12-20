//! Request validation with Pydantic's rules, messages and error shape.
//!
//! `FromInput` reads one value and records every fault it finds, so a 422 lists them all.
//! The `input!` macro writes the implementation for a request struct. It is optional: see
//! `Plain` for an ordinary serde struct with a `validate` function.

use bigdecimal::BigDecimal;
use chrono::{DateTime, FixedOffset, NaiveDate, NaiveDateTime, Utc};
use rust_decimal::Decimal;
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};
use utoipa::{
    PartialSchema, ToSchema, openapi,
    openapi::schema::{Schema, Type},
};
use uuid::Uuid;

use crate::domain::{
    email::normalize_email,
    error::{Error, Issue, IssueInput, Result},
    quantity::Quantity,
    text::strip as python_strip,
    text_enum::TextEnum,
};

mod scalars;
mod wide_integers;
pub(super) use wide_integers::WideIntegers;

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
    /// The time of the request, where `extract::At` gives one to a rule that needs it.
    pub now: DateTime<Utc>,
    location: Vec<Value>,
    issues: Vec<Issue>,
    wide_integers: Option<WideIntegers>,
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
        self.capture_form(value, || value.mcp_receipt(original));
    }

    fn capture_form<T: McpScalar>(&mut self, value: &T, receipt: impl FnOnce() -> Value) {
        if let Some(captured) = self.serialized.as_mut() {
            if let Some(slot) = captured_slot(&mut captured.schema, &self.location) {
                *slot = value.mcp_json();
            }
            if let Some(slot) = captured_slot(&mut captured.receipt, &self.location) {
                *slot = receipt();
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

    pub(super) fn with_body<T>(
        &mut self,
        integers: Option<WideIntegers>,
        read: impl FnOnce(&mut Self) -> T,
    ) -> T {
        self.wide_integers = integers;
        let result = self.within("body", read);
        self.wide_integers = None;
        result
    }

    fn wide_at(&self, missing_field: bool) -> Option<&WideIntegers> {
        let path = self.location.get(1..)?;
        let path = if missing_field {
            path.split_last()?.1
        } else {
            path
        };
        self.wide_integers.as_ref()?.at(path)
    }

    fn raw_integer(&self) -> Option<&str> {
        self.wide_at(false)?.integer()
    }

    fn decimal(&self, value: &Value) -> Result<scalars::ExactDecimal, Fault> {
        match self.raw_integer() {
            Some(text) => scalars::decimal_text(text),
            None => scalars::decimal(value),
        }
    }

    pub fn refuse(&mut self, input: &Value, fault: Fault) {
        let exact = self
            .wide_at(fault.kind == "missing")
            .and_then(|wide| wide.echo(input));
        self.issues.push(Issue {
            kind: fault.kind.to_owned(),
            loc: self.location.clone(),
            msg: fault.message,
            input: exact.map_or_else(|| input.clone().into(), IssueInput::Exact),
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
        self.field_checked(parent, name, default, &[], rule)
    }

    #[doc(hidden)]
    pub fn field_checked<T: FromInput>(
        &mut self,
        parent: &Value,
        name: &str,
        default: Option<T>,
        constraints: &[Option<InputConstraint>],
        rule: &dyn Fn(T::Inner) -> Result<T::Inner, Fault>,
    ) -> Option<T> {
        let name = name.strip_prefix("r#").unwrap_or(name);
        match parent.get(name) {
            Some(value) => self.within(name, |reader| {
                T::read_checked(value, reader, constraints, rule)
            }),
            None => default.or_else(T::absent).or_else(|| {
                self.within(name, |reader| {
                    reader.refuse(parent, Fault::new("missing", "Field required"));
                });
                None
            }),
        }
    }

    /// Pydantic counts a list before it looks at the items: one too many is the only fault.
    /// Too few is found after them, by the rule. A field read by hand with `max_length` asks
    /// this first; `input!` does.
    pub fn has_too_many<T: FromInput>(
        &mut self,
        parent: &Value,
        name: &str,
        most: Option<usize>,
    ) -> bool {
        let name = name.strip_prefix("r#").unwrap_or(name);
        let (true, Some(most), Some(list)) = (T::MANY, most, parent.get(name)) else {
            return false;
        };
        let length = list.as_array().map_or(0, Vec::len);
        if length > most {
            self.within(name, |reader| {
                reader.refuse(list, too_many_items(most, length))
            });
        }
        length > most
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

    /// How many faults there are. A model with a new one is not checked any further.
    pub fn count(&self) -> usize {
        self.issues.len()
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

    /// A literal default as Pydantic writes it in the document. Null defaults are omitted.
    fn documented(&self) -> Value {
        Value::Null
    }

    /// Adds the named schemas `schema_ref` refers to.
    fn collect_schemas(_schemas: &mut Vec<(String, SchemaRef)>) {}

    fn read(
        value: &Value,
        reader: &mut Reader,
        rule: &dyn Fn(Self::Inner) -> Result<Self::Inner, Fault>,
    ) -> Option<Self>;

    #[doc(hidden)]
    fn read_checked(
        value: &Value,
        reader: &mut Reader,
        _constraints: &[Option<InputConstraint>],
        rule: &dyn Fn(Self::Inner) -> Result<Self::Inner, Fault>,
    ) -> Option<Self> {
        Self::read(value, reader, rule)
    }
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

    fn documented(&self) -> Value {
        self.as_ref().map_or(Value::Null, T::documented)
    }

    fn collect_schemas(schemas: &mut Vec<(String, SchemaRef)>) {
        T::collect_schemas(schemas);
    }

    fn read(
        value: &Value,
        reader: &mut Reader,
        rule: &dyn Fn(Self::Inner) -> Result<Self::Inner, Fault>,
    ) -> Option<Self> {
        Self::read_checked(value, reader, &[], rule)
    }

    fn read_checked(
        value: &Value,
        reader: &mut Reader,
        constraints: &[Option<InputConstraint>],
        rule: &dyn Fn(Self::Inner) -> Result<Self::Inner, Fault>,
    ) -> Option<Self> {
        if value.is_null() {
            Some(None)
        } else {
            T::read_checked(value, reader, constraints, rule).map(Some)
        }
    }
}

impl<T: FromInput> FromInput for Patch<T> {
    type Inner = T::Inner;
    const MANY: bool = T::MANY;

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
        Self::read_checked(value, reader, &[], rule)
    }

    fn read_checked(
        value: &Value,
        reader: &mut Reader,
        constraints: &[Option<InputConstraint>],
        rule: &dyn Fn(Self::Inner) -> Result<Self::Inner, Fault>,
    ) -> Option<Self> {
        Option::<T>::read_checked(value, reader, constraints, rule).map(Self::Set)
    }
}

impl<T: FromInput> FromInput for Vec<T> {
    type Inner = Self;
    const MANY: bool = true;

    fn schema_ref() -> SchemaRef {
        openapi::ArrayBuilder::new().items(T::schema_ref()).into()
    }

    fn documented(&self) -> Value {
        self.iter().map(T::documented).collect()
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
    ($($(#[$meta:meta])* $name:ty, $schema:expr => $parse:expr;)+) => {
        number! {$(
            $(#[$meta])*
            $name, $schema => |value, _integer| {
                let parse: fn(&Value) -> Result<$name, Fault> = $parse;
                parse(value).map(|parsed| (parsed, None))
            };
        )+}
    };
}

/// The same for a number that the Rust type may be too small for.
macro_rules! number {
    ($($(#[$meta:meta])* $name:ty, $schema:expr => $parse:expr;)+) => {$(
        $(#[$meta])*
        impl FromInput for $name {
            type Inner = Self;

            fn schema_ref() -> SchemaRef {
                $schema
            }

            fn documented(&self) -> Value {
                json!(self)
            }

            fn read(
                value: &Value,
                reader: &mut Reader,
                rule: &dyn Fn(Self) -> Result<Self, Fault>,
            ) -> Option<Self> {
                Self::read_checked(value, reader, &[], rule)
            }

            fn read_checked(
                value: &Value,
                reader: &mut Reader,
                constraints: &[Option<InputConstraint>],
                rule: &dyn Fn(Self) -> Result<Self, Fault>,
            ) -> Option<Self> {
                let parse: fn(&Value, Option<i128>) -> Result<scalars::Fitted<Self>, Fault> = $parse;
                let integer = reader.raw_integer().map(scalars::raw_integer_for_bounds);
                let parsed = integer.map_or(Ok(()), |number| check_numeric_bounds(number, constraints))
                    .and_then(|()| parse(value, integer))
                    .and_then(|number| scalars::fit(number, rule));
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
    // Pydantic's own text. Its first alternative has no end, so the pattern also lets a longer
    // number through, and "1e-2", which the decoder reads.
    format!(
        r"{prefix}(?:\d{{0,{whole}}}|(?=[\d.]{{1,{digits_and_point}}}0*$)\d{{0,{whole}}}\.\d{{0,{places}}}0*$)"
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
    f64, simple(Type::Number, None) => float;
    Uuid, simple(Type::String, Some("uuid")) => scalars::uuid;
    NaiveDate, simple(Type::String, Some("date")) => scalars::date;
    DateInput, simple(Type::String, Some("date-time")) => scalars::date_time;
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

number! {
    i32, simple(Type::Integer, None) => |value, integer| scalars::whole(value, integer, i32::MIN, i32::MAX);
    i64, simple(Type::Integer, None) => |value, integer| scalars::whole(value, integer, i64::MIN, i64::MAX);
    StrictInt, simple(Type::Integer, None) => |value, integer| {
        scalars::strict_whole(value, integer).map(|(number, misfit)| (StrictInt(number), misfit))
    };
}

/// Apply precision to the exact coefficient first. An unfitted value never reaches a typed
/// rule or a handler. Built-in bounds still have priority over a representation error.
fn fit_decimal(
    exact: &scalars::ExactDecimal,
    precision: Option<(u32, u32)>,
    constraints: &[Option<InputConstraint>],
) -> Result<Decimal, Fault> {
    let check_precision = |digits, places| {
        let (whole, scale) = exact.normalized_shape();
        check_decimal_digits(whole, scale, digits, places)
    };
    if let Some((digits, places)) = precision {
        check_precision(digits, places)?;
    }
    for constraint in constraints.iter().flatten() {
        if let InputConstraint::DecimalPrecision(digits, places) = *constraint {
            check_precision(digits, places)?;
        }
    }
    match exact.narrow() {
        Ok(number) => Ok(number),
        Err(error) => {
            check_numeric_bounds(exact, constraints)?;
            Err(error)
        }
    }
}

fn check_numeric_bounds<T: Number + Copy>(
    value: T,
    constraints: &[Option<InputConstraint>],
) -> Result<(), Fault> {
    for constraint in constraints.iter().flatten() {
        match *constraint {
            InputConstraint::Minimum(bound) => ge(bound)(value)?,
            InputConstraint::ExclusiveMinimum(bound) => gt(bound)(value)?,
            InputConstraint::Maximum(bound) => le(bound)(value)?,
            InputConstraint::ExclusiveMaximum(bound) => lt(bound)(value)?,
            _ => value,
        };
    }
    Ok(())
}

macro_rules! decimal_input {
    ($name:ty, $schema:expr, $precision:expr, $wrap:expr, $receipt:expr) => {
        impl FromInput for $name {
            type Inner = Self;

            fn schema_ref() -> SchemaRef {
                $schema
            }

            fn documented(&self) -> Value {
                json!(self)
            }

            fn read(
                value: &Value,
                reader: &mut Reader,
                rule: &dyn Fn(Self) -> Result<Self, Fault>,
            ) -> Option<Self> {
                Self::read_checked(value, reader, &[], rule)
            }

            fn read_checked(
                value: &Value,
                reader: &mut Reader,
                constraints: &[Option<InputConstraint>],
                rule: &dyn Fn(Self) -> Result<Self, Fault>,
            ) -> Option<Self> {
                let parsed = reader.decimal(value).and_then(|exact| {
                    let fitted = fit_decimal(&exact, $precision, constraints)?;
                    let typed = rule(($wrap)(fitted))?;
                    Ok((typed, exact))
                });
                let (typed, exact) = reader.take(value, parsed)?;
                reader.capture_form(&typed, || ($receipt)(&typed, &exact));
                Some(typed)
            }
        }
    };
}

decimal_input!(
    Decimal,
    decimal_schema(),
    None,
    std::convert::identity,
    |_: &Decimal, exact: &scalars::ExactDecimal| json!(exact.spelling())
);
decimal_input!(
    Quantity,
    quantity_schema(),
    Some((QUANTITY_DIGITS, QUANTITY_PLACES)),
    Quantity,
    |quantity: &Quantity, exact: &scalars::ExactDecimal| {
        if quantity.0.is_zero() && exact.spelling().starts_with('-') {
            json!(-0.0)
        } else {
            json!(quantity)
        }
    }
);

/// A decimal needed both for arithmetic and for a mutation response that echoes its spelling.
#[derive(Debug)]
pub struct SpelledDecimal {
    pub value: Decimal,
    pub text: String,
}

impl FromInput for SpelledDecimal {
    type Inner = Decimal;

    fn schema_ref() -> SchemaRef {
        decimal_schema()
    }

    fn read(
        value: &Value,
        reader: &mut Reader,
        rule: &dyn Fn(Decimal) -> Result<Decimal, Fault>,
    ) -> Option<Self> {
        Self::read_checked(value, reader, &[], rule)
    }

    fn read_checked(
        value: &Value,
        reader: &mut Reader,
        constraints: &[Option<InputConstraint>],
        rule: &dyn Fn(Decimal) -> Result<Decimal, Fault>,
    ) -> Option<Self> {
        let parsed = reader.decimal(value).and_then(|exact| {
            let value = rule(fit_decimal(&exact, None, constraints)?)?;
            Ok(Self {
                value,
                text: exact.spelling(),
            })
        });
        let parsed = reader.take(value, parsed)?;
        reader.capture_form(&parsed.value, || json!(parsed.text));
        Some(parsed)
    }
}

/// A landing form amount for wide FX and allocation calculations.
#[derive(Debug)]
pub struct LandingFormDecimal {
    pub value: BigDecimal,
    pub text: String,
}

impl FromInput for LandingFormDecimal {
    type Inner = Self;

    fn schema_ref() -> SchemaRef {
        decimal_schema()
    }

    fn read(
        value: &Value,
        reader: &mut Reader,
        rule: &dyn Fn(Self) -> Result<Self, Fault>,
    ) -> Option<Self> {
        let parsed = reader.decimal(value).and_then(|exact| {
            rule(Self {
                value: exact.wide_landing_value()?,
                text: exact.spelling(),
            })
        });
        reader.take(value, parsed)
    }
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

    fn documented(&self) -> Value {
        json!(self.as_str())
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct StrictInt(pub i64);

/// Pydantic's `EmailStr`: checked, with the domain in lower case.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Email(pub String);

/// Python's `datetime` field: the offset is kept when the caller sent one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(untagged)]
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

    /// The time as written, without the offset.
    pub fn local(self) -> NaiveDateTime {
        match self {
            Self::Naive(value) => value,
            Self::Aware(value) => value.naive_local(),
        }
    }
}

fn text(value: &Value) -> Result<&str, Fault> {
    value
        .as_str()
        .ok_or_else(|| Fault::new("string_type", "Input should be a valid string"))
}

fn boolean(value: &Value) -> Result<bool, Fault> {
    let wrong_type = || Fault::new("bool_type", "Input should be a valid boolean");
    let parsed = match value {
        Value::Bool(flag) => Some(*flag),
        Value::Number(number) => match number.as_f64() {
            Some(0.0) => Some(false),
            Some(1.0) => Some(true),
            // Other whole numbers are unreadable; Python does not try a fraction or a huge one.
            Some(float) if float.fract() == 0.0 && float.abs() < i64::MAX as f64 => None,
            _ => return Err(wrong_type()),
        },
        Value::String(text) => match text.to_ascii_lowercase().as_str() {
            "1" | "true" | "t" | "yes" | "y" | "on" => Some(true),
            "0" | "false" | "f" | "no" | "n" | "off" => Some(false),
            _ => None,
        },
        _ => return Err(wrong_type()),
    };
    parsed.ok_or_else(|| {
        Fault::new(
            "bool_parsing",
            "Input should be a valid boolean, unable to interpret input",
        )
    })
}

fn float(value: &Value) -> Result<f64, Fault> {
    let parsed = match value {
        Value::Bool(flag) => Some(f64::from(u8::from(*flag))),
        Value::Number(number) => number.as_f64(),
        Value::String(text) => scalars::float(text),
        _ => return Err(Fault::new("float_type", "Input should be a valid number")),
    };
    parsed.ok_or_else(|| {
        Fault::new(
            "float_parsing",
            "Input should be a valid number, unable to parse string as a number",
        )
    })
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

fn too_many_items(most: usize, length: usize) -> Fault {
    let end = if most == 1 { "" } else { "s" };
    Fault::new(
        "too_long",
        format!("List should have at most {most} item{end} after validation, not {length}"),
    )
    .with(json!({"field_type": "List", "max_length": most, "actual_length": length}))
}

pub fn max_length<T: Length>(most: usize) -> impl Fn(T) -> Result<T, Fault> {
    move |value| {
        let length = value.length();
        if length <= most {
            return Ok(value);
        }
        let end = if most == 1 { "" } else { "s" };
        Err(if T::IS_LIST {
            too_many_items(most, length)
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

impl Number for i128 {
    fn compare(self, bound: i64) -> std::cmp::Ordering {
        self.cmp(&i128::from(bound))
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
        let number = value.as_decimal().normalize();
        let places = number.scale();
        let whole = number
            .mantissa()
            .unsigned_abs()
            .checked_ilog10()
            .map_or(0, |log| log + 1)
            .saturating_sub(places);
        check_decimal_digits(whole.into(), places.into(), max_digits, decimal_places)?;
        Ok(value)
    }
}

fn check_decimal_digits(
    whole: u64,
    places: u64,
    max_digits: u32,
    decimal_places: u32,
) -> Result<(), Fault> {
    let end = |count: u32| if count == 1 { "" } else { "s" };
    if whole + places > u64::from(max_digits) {
        return Err(Fault::new(
            "decimal_max_digits",
            format!(
                "Decimal input should have no more than {max_digits} digit{} in total",
                end(max_digits)
            ),
        )
        .with(json!({"max_digits": max_digits})));
    }
    if places > u64::from(decimal_places) {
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
    if whole > u64::from(most) {
        return Err(Fault::new(
            "decimal_whole_digits",
            format!(
                "Decimal input should have no more than {most} digit{} before the decimal point",
                end(most)
            ),
        )
        .with(json!({"whole_digits": most})));
    }
    Ok(())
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
    pub fn new<T: FromInput>(name: &'static str, default: Option<T>, factory: bool) -> Self {
        let required = default.is_none() && T::absent().is_none();
        let mut schema = T::schema_ref();
        if let Some(default) = default
            .filter(|_| !factory)
            .map(|value| value.documented())
            .filter(|value| !value.is_null())
        {
            let place = match &mut schema {
                openapi::RefOr::Ref(named) => Some(&mut named.default),
                openapi::RefOr::T(Schema::Object(object)) => Some(&mut object.default),
                openapi::RefOr::T(Schema::Array(array)) => Some(&mut array.default),
                openapi::RefOr::T(Schema::AnyOf(choice)) => Some(&mut choice.default),
                openapi::RefOr::T(_) => None,
            };
            if let Some(place) = place {
                *place = Some(default);
            }
        }
        Self {
            name: name.strip_prefix("r#").unwrap_or(name),
            required,
            schema,
        }
    }

    #[doc(hidden)]
    pub fn constrain(mut self, constraints: &[Option<InputConstraint>]) -> Self {
        for constraint in constraints.iter().flatten() {
            constraint.apply(&mut self.schema);
        }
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
/// `= value` is the default; without one the field is required. Use `= value => factory` for
/// a Pydantic default factory, whose result is omitted from OpenAPI. `[rule, ...]` are functions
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
                $field_vis:vis $field:ident : $type:ty $(= $default:expr $(=> $factory:ident)?)? $(, $rules:tt)? ;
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
                    let default: Option<$type> = None;
                    $(let default = default.or_else(|| Some($default));)?
                    let field = $crate::api::input::InputField::new(
                        stringify!($field),
                        default,
                        $crate::input!(@factory $($($factory)?)?),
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

            fn documented(&self) -> serde_json::Value {
                [$({
                    let name = stringify!($field);
                    let name = name.strip_prefix("r#").unwrap_or(name);
                    (name.to_owned(), $crate::api::input::FromInput::documented(&self.$field))
                }),*].into_iter().collect::<serde_json::Map<String, serde_json::Value>>().into()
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
                let before = reader.count();
                $(
                    let default: Option<$type> = None;
                    $(let default = default.or_else(|| Some($default));)?
                    let most: Option<usize> = $crate::input!(@most $($rules)?);
                    let $field = if reader.has_too_many::<$type>(value, stringify!($field), most) {
                        None
                    } else {
                        reader.field_checked::<$type>(
                            value, stringify!($field), default, $crate::input!(@field_constraints $($rules)?), &|item| {
                            $crate::input!(@validate item $($rules)?)
                        })
                    };
                )*
                $crate::input!(@options reader, _fields, [$(stringify!($field)),*], $($options)*);
                // Pydantic runs a model's own check only when every field was accepted.
                if reader.count() > before {
                    return None;
                }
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
    (@factory) => { false };
    (@factory factory) => { true };
    (@most) => { None };
    (@most [$($rules:tt)*]) => { $crate::input!(@most_of $($rules)*) };
    (@most_of) => { None };
    (@most_of max_length($most:expr) $(, $($rest:tt)*)?) => { Some($most) };
    (@most_of $rule:expr $(, $($rest:tt)*)?) => { $crate::input!(@most_of $($($rest)*)?) };
    (@strict strict $($rest:tt)*) => { true };
    (@strict $($rest:tt)*) => { false };
    (@field_schema $field:ident $($rules:tt)?) => { $field.constrain($crate::input!(@field_constraints $($rules)?)) };
    (@field_constraints) => { &[] };
    (@field_constraints [$($rules:tt)*]) => { $crate::input!(@collect_constraints [] $($rules)*) };
    (@collect_constraints [$($known:expr,)*]) => { &[$($known,)*] };
    (@collect_constraints [$($known:expr,)*] $rule:ident($($arg:expr),* $(,)?) $(, $($rest:tt)*)?) => {
        $crate::input!(@collect_constraints [$($known,)* $crate::input!(@constraint $rule($($arg),*)),] $($($rest)*)?)
    };
    (@collect_constraints [$($known:expr,)*] $rule:expr $(, $($rest:tt)*)?) => {
        $crate::input!(@collect_constraints [$($known,)*] $($($rest)*)?)
    };
    (@constraint min_length($arg:expr)) => { Some($crate::api::input::InputConstraint::MinLength($arg)) };
    (@constraint max_length($arg:expr)) => { Some($crate::api::input::InputConstraint::MaxLength($arg)) };
    (@constraint ge($arg:expr)) => { Some($crate::api::input::InputConstraint::Minimum($arg)) };
    (@constraint gt($arg:expr)) => { Some($crate::api::input::InputConstraint::ExclusiveMinimum($arg)) };
    (@constraint le($arg:expr)) => { Some($crate::api::input::InputConstraint::Maximum($arg)) };
    (@constraint lt($arg:expr)) => { Some($crate::api::input::InputConstraint::ExclusiveMaximum($arg)) };
    (@constraint digits($digits:expr, $places:expr)) => { Some($crate::api::input::InputConstraint::DecimalPrecision($digits, $places)) };
    (@constraint matches_pattern($pattern:expr, $matcher:expr)) => { Some($crate::api::input::InputConstraint::Pattern($pattern)) };
    (@constraint $rule:ident($($arg:expr),*)) => { None };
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
            n: i64 = 5;
            w: i32 = 5, [ge(-3), le(999)];
            sw: StrictInt = StrictInt(5), [ge(-3), le(999)];
            b: bool = true;
            f: f64 = 1.0;
            d: Decimal = Decimal::ONE, [digits(5, 2), le(999), gt(0)];
            d1: Decimal = Decimal::ONE, [digits(5, 1)];
            d0: Decimal = Decimal::ONE;
            dg: Decimal = Decimal::ONE, [gt(0)];
            q: Quantity = Quantity(Decimal::ONE);
            u: Option<Uuid> = None;
            dt: Option<DateInput> = None;
            da: Option<NaiveDate> = None;
            k: Three = Three::A;
            k2: Two = Two::A;
            l: Vec<i64> = vec![1, 2], [min_length(2), max_length(3)];
            l1: Vec<i64> = vec![1], [min_length(1), max_length(1)];
            ol: Option<Vec<i64>> = None, [min_length(1), max_length(2)];
            subs: Vec<Sub> = vec![], [max_length(2)];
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

    /// Whether the field holds what Pydantic made of the same value. `None`: not a scalar.
    fn holds(model: &Model, field: &str, expected: &Value) -> Option<bool> {
        let text = expected.as_str().unwrap_or_default();
        let decimal = |got: Decimal| {
            // Python keeps the exponent of "1E+2" and any number of places.
            let want = Decimal::from_scientific(text)
                .or_else(|_| text.parse())
                .unwrap_or_default();
            got.normalize() == want.normalize()
                && (want.is_zero() || got.is_sign_negative() == want.is_sign_negative())
                && (text.contains('E') || got.scale() == want.scale())
        };
        Some(match field {
            "i" => json!(model.i) == *expected,
            "n" => json!(model.n) == *expected,
            "w" => json!(model.w) == *expected,
            "si" => json!(model.si.0) == *expected,
            "sw" => json!(model.sw.0) == *expected,
            "b" => json!(model.b) == *expected,
            "f" => Some(model.f) == expected.as_f64(),
            "d" => decimal(model.d),
            "d0" => decimal(model.d0),
            "dg" => decimal(model.dg),
            "q" => decimal(model.q.0),
            "u" => model.u == text.parse().ok(),
            "da" => model.da == text.parse().ok(),
            "dt" => match model.dt {
                Some(DateInput::Naive(got)) => Ok(got) == text.parse(),
                Some(DateInput::Aware(got)) => {
                    let want = DateTime::parse_from_rfc3339(text).unwrap();
                    got == want && got.offset() == want.offset()
                }
                None => expected.is_null(),
            },
            _ => return None,
        })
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
                Ok(model) => {
                    let field = case["field"].as_str().unwrap();
                    if let Some(expected) = case.get("ok")
                        && holds(&model, field, expected) == Some(false)
                    {
                        wrong.push(format!("{body}\n  got  {model:?}\n  want {expected}"));
                    }
                    Value::Null
                }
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
    fn decimal_rules_precede_narrowing_without_substituting_a_value() {
        input! {
            #[derive(Debug)]
            struct DecimalPatch {
                amount: Patch<Decimal>, [le(1)];
            }
        }
        for (field, value, kind) in [
            ("dg", "1e-40", "decimal_parsing"),
            ("dg", "-1e-40", "greater_than"),
            ("d", "0.01000000000000000000000000001", "decimal_max_digits"),
            ("d0", "0.01000000000000000000000000001", "decimal_parsing"),
        ] {
            let fault = issues::<Model>(&json!({field: value}));
            assert_eq!(fault[0]["loc"], json!(["body", field]));
            assert_eq!(fault[0]["input"], value);
            assert_eq!(fault[0]["type"], kind);
        }
        let value = "1.00000000000000000000000000001";
        assert_eq!(
            read::<DecimalPatch>(&json!({"amount": "1.0"}))
                .unwrap()
                .amount,
            Patch::Set(Some(Decimal::ONE))
        );
        assert_eq!(
            issues::<DecimalPatch>(&json!({"amount": value})),
            json!([{
                "type": "less_than_equal", "loc": ["body", "amount"],
                "msg": "Input should be less than or equal to 1", "input": value,
                "ctx": {"le": 1}
            }])
        );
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

    /// Recorded from Pydantic: the check runs only when every field was accepted.
    #[test]
    fn an_undeclared_field_is_reported_without_the_model_check() {
        fn never(_: &Inner) -> Result<(), Fault> {
            Err(Fault::value_error("inner bad"))
        }
        fn nothing(_: &Outer) -> Result<(), Fault> {
            Err(Fault::value_error("outer bad"))
        }
        input! {
            #[derive(Debug)]
            #[allow(dead_code)]
            struct Inner {
                a: i64 = 1;
            }
            strict check never
        }
        input! {
            #[derive(Debug)]
            #[allow(dead_code)]
            struct Outer {
                inner: Vec<Inner> = vec![];
            }
            strict check nothing
        }
        let faults = |body: Value| -> Vec<Value> {
            let found = issues::<Outer>(&body);
            let found = found.as_array().unwrap().iter();
            found
                .map(|issue| json!([issue["type"], issue["loc"]]))
                .collect()
        };
        assert_eq!(faults(json!({})), [json!(["value_error", ["body"]])]);
        assert_eq!(
            faults(json!({"x": 1})),
            [json!(["extra_forbidden", ["body", "x"]])]
        );
        assert_eq!(
            faults(json!({"inner": [{"x": 1}, {}], "y": 2})),
            [
                json!(["extra_forbidden", ["body", "inner", 0, "x"]]),
                json!(["value_error", ["body", "inner", 1]]),
                json!(["extra_forbidden", ["body", "y"]]),
            ]
        );
    }

    /// As the golden file has it for `l`, `ol` and `subs`.
    #[test]
    fn a_patched_list_is_counted_before_its_items() {
        input! {
            #[derive(Debug)]
            #[allow(dead_code)]
            struct Change {
                ids: Patch<Vec<i64>>, [max_length(2)];
            }
        }
        let kinds = |ids: Value| -> Vec<Value> {
            let found = issues::<Change>(&json!({"ids": ids}));
            let found = found.as_array().unwrap().iter();
            found.map(|issue| issue["type"].clone()).collect()
        };
        assert_eq!(kinds(json!(["x", "y", "z"])), ["too_long"]);
        assert_eq!(kinds(json!(["x", "y"])), ["int_parsing", "int_parsing"]);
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
