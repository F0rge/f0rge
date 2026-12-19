//! Instants as the Python stores and prints them, and the shop's calendar day.

use std::ops::Deref;

use chrono::{DateTime, NaiveDate, NaiveDateTime, SubsecRound, Timelike, Utc};
use chrono_tz::Africa::Johannesburg;
use serde::{Serialize, Serializer};
use utoipa::{
    PartialSchema, ToSchema,
    openapi::{
        ObjectBuilder, RefOr,
        schema::{KnownFormat, Schema, SchemaFormat, Type},
    },
};

/// A UTC instant without an offset: every `timestamp` column, Python's `datetime.utcnow()`.
///
/// Serialises like Pydantic: `2026-01-01T10:00:00`, with six fraction digits or none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Timestamp(NaiveDateTime);

impl Timestamp {
    /// Microseconds are the finest unit PostgreSQL and Python keep.
    pub fn new(value: NaiveDateTime) -> Self {
        Self(value.trunc_subsecs(6))
    }

    pub fn shop_date(self) -> NaiveDate {
        shop_date(self.0.and_utc())
    }

    /// Python's `str(datetime)` in persisted or reviewed fingerprints.
    pub(crate) fn python_text(self) -> String {
        self.to_string().replace('T', " ")
    }
}

impl Deref for Timestamp {
    type Target = NaiveDateTime;

    fn deref(&self) -> &NaiveDateTime {
        &self.0
    }
}

impl From<NaiveDateTime> for Timestamp {
    fn from(value: NaiveDateTime) -> Self {
        Self::new(value)
    }
}

impl From<DateTime<Utc>> for Timestamp {
    fn from(value: DateTime<Utc>) -> Self {
        Self::new(value.naive_utc())
    }
}

/// Python's `datetime.isoformat()`.
impl std::fmt::Display for Timestamp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let pattern = if self.0.nanosecond() == 0 {
            "%Y-%m-%dT%H:%M:%S"
        } else {
            "%Y-%m-%dT%H:%M:%S%.6f"
        };
        write!(f, "{}", self.0.format(pattern))
    }
}

impl Serialize for Timestamp {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

/// An instant from a `timestamptz` column or `datetime.now(timezone.utc)`: prints a `Z`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UtcTimestamp(pub DateTime<Utc>);

impl std::fmt::Display for UtcTimestamp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}Z", Timestamp::from(self.0))
    }
}

impl Serialize for UtcTimestamp {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

fn date_time_schema() -> RefOr<Schema> {
    ObjectBuilder::new()
        .schema_type(Type::String)
        .format(Some(SchemaFormat::KnownFormat(KnownFormat::DateTime)))
        .into()
}

impl PartialSchema for Timestamp {
    fn schema() -> RefOr<Schema> {
        date_time_schema()
    }
}

impl PartialSchema for UtcTimestamp {
    fn schema() -> RefOr<Schema> {
        date_time_schema()
    }
}

impl ToSchema for Timestamp {}
impl ToSchema for UtcTimestamp {}

/// The shop's calendar day for an instant, Python's `shop_date`.
pub fn shop_date(instant: DateTime<Utc>) -> NaiveDate {
    instant.with_timezone(&Johannesburg).date_naive()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> Timestamp {
        Timestamp::new(text.parse().unwrap())
    }

    #[test]
    fn prints_six_fraction_digits_or_none() {
        assert_eq!(at("2026-01-01T01:01:01").to_string(), "2026-01-01T01:01:01");
        assert_eq!(
            at("2026-01-01T01:01:01.123").to_string(),
            "2026-01-01T01:01:01.123000"
        );
        assert_eq!(
            UtcTimestamp(at("2026-01-01T00:00:00").and_utc()).to_string(),
            "2026-01-01T00:00:00Z"
        );
    }

    #[test]
    fn shop_today_rolls_over_at_midnight_in_johannesburg() {
        let day = |instant: &str| shop_date(instant.parse().unwrap()).to_string();
        assert_eq!(day("2026-12-10T21:59:59+00:00"), "2026-12-10");
        assert_eq!(day("2026-12-10T22:00:00+00:00"), "2026-12-11");
    }

    #[test]
    fn shop_date_treats_legacy_timestamp_without_offset_as_utc() {
        assert_eq!(
            at("2026-12-10T22:30:00").shop_date().to_string(),
            "2026-12-11"
        );
    }
}
