//! Decodes a raw document into its model and, when that fails, describes
//! the failure without the offending value.
//!
//! serde's messages quote values (`invalid type: string "…", expected i64`),
//! so they are never kept: the category is built from the JSON path, the
//! type of the raw node found there, and a closed set of facts read from the
//! message's fixed parts.

use std::fmt;

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use serde_path_to_error::Segment;

use super::safe::{JsonType, SafePath};

/// Why a document did not decode, with no value in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Category {
    /// A field the model requires is absent (the path names it).
    MissingField,
    /// The model requires a value where the response has `null`.
    NullNotAllowed,
    /// The response has a different JSON type than the model expects.
    TypeMismatch { got: JsonType, expected: Expected },
    /// A string the model parses (a date, a date-time) was rejected.
    UnparseableString,
    /// A number does not fit the model's integer type.
    OutOfRange,
    /// Anything else; no detail is kept.
    Other,
}

impl fmt::Display for Category {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingField => f.write_str("missing field"),
            Self::NullNotAllowed => f.write_str("null where a value is required"),
            Self::TypeMismatch { got, expected } => {
                write!(f, "type mismatch: got {got}, expected {expected}")
            }
            Self::UnparseableString => {
                f.write_str("unparseable string (the model expects a date or date-time)")
            }
            Self::OutOfRange => f.write_str("number out of range for the model's integer type"),
            Self::Other => f.write_str("rejected for another reason"),
        }
    }
}

/// What the model expected, read from the fixed end of serde's message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Expected {
    Integer,
    Number,
    String,
    Boolean,
    Array,
    Object,
    Other,
}

impl Expected {
    fn from_serde(expected: &str) -> Self {
        match expected {
            "i8" | "i16" | "i32" | "i64" | "u8" | "u16" | "u32" | "u64" => Self::Integer,
            "f32" | "f64" => Self::Number,
            "a string" => Self::String,
            "a boolean" => Self::Boolean,
            "a sequence" => Self::Array,
            "a map" => Self::Object,
            e if e.starts_with("struct ") => Self::Object,
            // jiff's visitors, such as "a timestamp string".
            e if e.ends_with(" string") => Self::String,
            _ => Self::Other,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Integer => "integer",
            Self::Number => "number",
            Self::String => "string",
            Self::Boolean => "boolean",
            Self::Array => "array",
            Self::Object => "object",
            Self::Other => "another type",
        }
    }
}

impl fmt::Display for Expected {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Where and why a document did not decode.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Failure {
    pub path: SafePath,
    pub category: Category,
}

/// Decodes `raw` into `T`.
pub fn decode<T: DeserializeOwned>(raw: &Value) -> Result<T, Failure> {
    serde_path_to_error::deserialize(raw).map_err(|error| {
        let segments: Vec<&Segment> = error.path().iter().collect();
        // Only read, never kept: see `classify`.
        let message = error.inner().to_string();
        classify(raw, &segments, &message)
    })
}

const MISSING_FIELD: &str = "missing field `";
const INVALID_TYPE: &str = "invalid type: ";
const INVALID_VALUE: &str = "invalid value: ";
const EXPECTED: &str = ", expected ";

/// Builds the failure from the raw node at `segments` and the fixed parts of
/// serde's `message`. Nothing of `message` is copied out except a field name
/// that passes [`SafePath::key`] and the closed [`Expected`] set.
fn classify(raw: &Value, segments: &[&Segment], message: &str) -> Failure {
    let (path, node) = follow(raw, segments);
    if let Some(rest) = message.strip_prefix(MISSING_FIELD) {
        // serde's missing-field message names a field of the model, which
        // comes from the code, not from the response.
        let name = rest.split('`').next().unwrap_or_default();
        return Failure {
            path: path.key(name),
            category: Category::MissingField,
        };
    }
    let category = match node.map(JsonType::of) {
        Some(JsonType::Null) => Category::NullNotAllowed,
        Some(got) if message.starts_with(INVALID_TYPE) => {
            // The value is quoted before the last ", expected "; what follows
            // it is the visitor's fixed description.
            let expected = message
                .rsplit_once(EXPECTED)
                .map_or(Expected::Other, |(_, expected)| {
                    Expected::from_serde(expected)
                });
            Category::TypeMismatch { got, expected }
        }
        Some(JsonType::Integer | JsonType::Float) if message.starts_with(INVALID_VALUE) => {
            Category::OutOfRange
        }
        Some(JsonType::String) => Category::UnparseableString,
        _ => Category::Other,
    };
    Failure { path, category }
}

/// The path of `segments` and the raw node there, if it exists.
fn follow<'a>(raw: &'a Value, segments: &[&Segment]) -> (SafePath, Option<&'a Value>) {
    let mut path = SafePath::root();
    let mut node = Some(raw);
    for segment in segments {
        match segment {
            Segment::Seq { index } => {
                path = path.element();
                node = node.and_then(|n| n.get(*index));
            }
            Segment::Map { key } => {
                path = path.key(key);
                node = node.and_then(|n| n.get(key.as_str()));
            }
            // Enum variants and unknown steps do not occur in these models.
            Segment::Enum { .. } | Segment::Unknown => {
                path = path.key("");
                node = None;
            }
        }
    }
    (path, node)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ouraring::models::{DailySleep, HeartRate, PersonalInfo, RestModePeriod, Sleep};
    use serde_json::json;

    const CANARY: &str = "CANARY 7 value";

    fn heartrate() -> Value {
        json!({
            "bpm": 61,
            "source": "rest",
            "timestamp": "2026-11-01T00:00:00+00:00",
            "timestamp_unix": 1761955200000_i64
        })
    }

    fn failure<T: DeserializeOwned + fmt::Debug>(raw: &Value) -> (String, Category) {
        let failure = decode::<T>(raw).unwrap_err();
        let shown = format!("{}: {}", failure.path, failure.category);
        assert!(
            !shown.contains("CANARY") && !shown.contains("98765"),
            "{shown}"
        );
        (failure.path.to_string(), failure.category)
    }

    #[test]
    fn valid_documents_decode() {
        assert!(decode::<HeartRate>(&heartrate()).is_ok());
    }

    #[test]
    fn missing_fields_name_the_field() {
        let mut raw = heartrate();
        raw.as_object_mut().unwrap().remove("bpm");
        assert_eq!(
            failure::<HeartRate>(&raw),
            ("bpm".to_owned(), Category::MissingField)
        );
        let raw = json!({"id": "x", "episodes": [{"tags": []}], "start_day": "2026-11-01"});
        assert_eq!(
            failure::<RestModePeriod>(&raw),
            ("episodes[].timestamp".to_owned(), Category::MissingField)
        );
    }

    #[test]
    fn null_in_a_required_field() {
        let mut raw = heartrate();
        raw["bpm"] = Value::Null;
        assert_eq!(
            failure::<HeartRate>(&raw),
            ("bpm".to_owned(), Category::NullNotAllowed)
        );
    }

    #[test]
    fn type_mismatches_name_both_types_but_no_value() {
        let mut raw = heartrate();
        raw["bpm"] = json!(CANARY);
        assert_eq!(
            failure::<HeartRate>(&raw),
            (
                "bpm".to_owned(),
                Category::TypeMismatch {
                    got: JsonType::String,
                    expected: Expected::Integer
                }
            )
        );
        raw["bpm"] = json!(987654321.125);
        assert_eq!(
            failure::<HeartRate>(&raw).1,
            Category::TypeMismatch {
                got: JsonType::Float,
                expected: Expected::Integer
            }
        );
        let mut raw = heartrate();
        raw["source"] = json!(987654321);
        assert_eq!(
            failure::<HeartRate>(&raw),
            (
                "source".to_owned(),
                Category::TypeMismatch {
                    got: JsonType::Integer,
                    expected: Expected::String
                }
            )
        );
    }

    #[test]
    fn a_crafted_value_cannot_forge_the_expected_type() {
        let mut raw = heartrate();
        raw["bpm"] = json!("x, expected a string");
        assert_eq!(
            failure::<HeartRate>(&raw).1,
            Category::TypeMismatch {
                got: JsonType::String,
                expected: Expected::Integer
            }
        );
    }

    #[test]
    fn bad_dates_and_timestamps_are_unparseable_strings() {
        let mut raw = heartrate();
        raw["timestamp"] = json!("CANARY 1987-06-05T04:03:02");
        assert_eq!(
            failure::<HeartRate>(&raw),
            ("timestamp".to_owned(), Category::UnparseableString)
        );
        let raw = json!({"id": "x", "contributors": {}, "day": "1987-13-45", "timestamp": "2026-11-01T00:00:00+00:00"});
        assert_eq!(
            failure::<DailySleep>(&raw),
            ("day".to_owned(), Category::UnparseableString)
        );
        let mut raw = heartrate();
        raw["timestamp"] = json!(987654321);
        assert_eq!(
            failure::<HeartRate>(&raw).1,
            Category::TypeMismatch {
                got: JsonType::Integer,
                expected: Expected::String
            }
        );
    }

    #[test]
    fn integers_that_do_not_fit_are_out_of_range() {
        let mut raw = heartrate();
        raw["bpm"] = json!(18446744073709551615_u64);
        assert_eq!(
            failure::<HeartRate>(&raw),
            ("bpm".to_owned(), Category::OutOfRange)
        );
    }

    #[test]
    fn nested_paths_have_no_indices() {
        let sleep = json!({
            "id": "s", "day": "2026-11-01",
            "bedtime_start": "2026-11-01T00:00:00+09:00",
            "bedtime_end": "2026-11-01T07:00:00+09:00",
            "heart_rate": {"interval": 300.0, "items": [1.0, "CANARY 7 value"], "timestamp": "2026-11-01T00:00:00+09:00"},
            "low_battery_alert": false, "period": 0, "time_in_bed": 1, "type": "long_sleep"
        });
        let (path, category) = failure::<Sleep>(&sleep);
        assert_eq!(path, "heart_rate.items[]");
        assert_eq!(
            category,
            Category::TypeMismatch {
                got: JsonType::String,
                expected: Expected::Number
            }
        );
    }

    #[test]
    fn a_document_that_is_not_an_object() {
        assert_eq!(
            failure::<PersonalInfo>(&json!(CANARY)),
            (
                "(document)".to_owned(),
                Category::TypeMismatch {
                    got: JsonType::String,
                    expected: Expected::Object
                }
            )
        );
    }

    #[test]
    fn odd_keys_in_a_failure_path_are_hidden() {
        let segments = [Segment::Map {
            key: "someone@example.com".to_owned(),
        }];
        let refs: Vec<&Segment> = segments.iter().collect();
        let failure = classify(&json!({}), &refs, "custom");
        assert_eq!(failure.path.to_string(), "<key>");
        assert_eq!(failure.category, Category::Other);
    }

    #[test]
    fn categories_read_well() {
        let shown: Vec<String> = [
            Category::MissingField,
            Category::NullNotAllowed,
            Category::TypeMismatch {
                got: JsonType::String,
                expected: Expected::Integer,
            },
            Category::UnparseableString,
            Category::OutOfRange,
            Category::Other,
        ]
        .iter()
        .map(ToString::to_string)
        .collect();
        assert_eq!(
            shown,
            [
                "missing field",
                "null where a value is required",
                "type mismatch: got string, expected integer",
                "unparseable string (the model expects a date or date-time)",
                "number out of range for the model's integer type",
                "rejected for another reason",
            ]
        );
    }
}
