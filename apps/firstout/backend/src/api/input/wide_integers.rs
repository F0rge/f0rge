//! Exact JSON integer tokens that cannot live in a serde_json Number.

use std::collections::HashMap;

use serde::{
    Serialize, Serializer,
    ser::{SerializeMap, SerializeSeq},
};
use serde_json::{
    Value,
    value::{RawValue, to_raw_value},
};

#[derive(Debug)]
pub(in crate::api) enum WideIntegers {
    Integer(Box<RawValue>),
    Object(HashMap<String, Self>),
    Array(HashMap<usize, Self>),
}

impl WideIntegers {
    pub(super) fn at(&self, path: &[Value]) -> Option<&Self> {
        path.iter().try_fold(self, |current, part| match current {
            Self::Object(children) => children.get(part.as_str()?),
            Self::Array(children) => children.get(&usize::try_from(part.as_u64()?).ok()?),
            Self::Integer(_) => None,
        })
    }

    pub(super) fn integer(&self) -> Option<&str> {
        match self {
            Self::Integer(raw) => Some(raw.get()),
            _ => None,
        }
    }

    pub(super) fn echo(&self, value: &Value) -> Option<Box<RawValue>> {
        to_raw_value(&Echo {
            value,
            wide: Some(self),
        })
        .ok()
    }
}

struct Echo<'a> {
    value: &'a Value,
    wide: Option<&'a WideIntegers>,
}

impl Serialize for Echo<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match (self.value, self.wide) {
            (Value::Number(_), Some(WideIntegers::Integer(raw))) => raw.serialize(serializer),
            (Value::Object(fields), Some(WideIntegers::Object(wide))) => {
                let mut output = serializer.serialize_map(Some(fields.len()))?;
                for (key, value) in fields {
                    output.serialize_entry(
                        key,
                        &Echo {
                            value,
                            wide: wide.get(key),
                        },
                    )?;
                }
                output.end()
            }
            (Value::Array(items), Some(WideIntegers::Array(wide))) => {
                let mut output = serializer.serialize_seq(Some(items.len()))?;
                for (index, value) in items.iter().enumerate() {
                    output.serialize_element(&Echo {
                        value,
                        wide: wide.get(&index),
                    })?;
                }
                output.end()
            }
            (value, _) => value.serialize(serializer),
        }
    }
}
