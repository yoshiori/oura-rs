//! JSON that keeps every number as the text Oura sent.
//!
//! `serde_json::Value` stores a number as an `f64`, `i64` or `u64`, so
//! `1.10` is written back as `1.1`, `1e3` as `1000.0`, an integer beyond
//! `u64` as a float, and a float with more digits than it needs may come
//! back changed. [`Json`] keeps each number as its source text (a
//! [`RawValue`]) and everything else as `Value` does: objects in sorted key
//! order (the last of repeated keys wins), strings escaped by serde_json.
//! Written out, a document is therefore exactly what serde_json writes for
//! a `Value`, except that numbers are spelled as Oura spelled them.

use std::collections::BTreeMap;

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::value::RawValue;

#[derive(Debug, Clone)]
pub enum Json {
    Null,
    Bool(bool),
    /// The number's text, as it appeared in the input.
    Number(Box<RawValue>),
    String(String),
    Array(Vec<Json>),
    Object(BTreeMap<String, Json>),
}

impl Json {
    pub fn parse(text: &str) -> serde_json::Result<Self> {
        serde_json::from_str(text)
    }

    /// Compact JSON on one line: no whitespace, keys sorted.
    pub fn to_line(&self) -> serde_json::Result<String> {
        serde_json::to_string(self)
    }

    /// The member `key` of an object.
    pub fn get(&self, key: &str) -> Option<&Self> {
        match self {
            Self::Object(members) => members.get(key),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(text) => Some(text),
            _ => None,
        }
    }

    pub fn is_object(&self) -> bool {
        matches!(self, Self::Object(_))
    }

    /// Builds the value from already validated JSON text. Each container is
    /// parsed again for its members, which costs a pass per nesting level;
    /// Oura's documents are a few levels deep.
    fn from_raw(raw: Box<RawValue>) -> serde_json::Result<Self> {
        let text = raw.get();
        match text.as_bytes().first() {
            Some(b'{') => serde_json::from_str(text).map(Self::Object),
            Some(b'[') => serde_json::from_str(text).map(Self::Array),
            Some(b'"') => serde_json::from_str(text).map(Self::String),
            Some(b't' | b'f') => serde_json::from_str(text).map(Self::Bool),
            Some(b'n') => Ok(Self::Null),
            _ => Ok(Self::Number(raw)),
        }
    }
}

/// The deepest nesting of arrays and objects accepted: what serde_json
/// accepts for a `Value`. [`Json::from_raw`] recurses once per level, and
/// serde_json checks no depth when it reads a `RawValue`.
const MAX_DEPTH: usize = 127;

/// Whether arrays and objects in `text` (valid JSON) nest deeper than
/// [`MAX_DEPTH`]. Brackets inside strings do not count.
fn too_deep(text: &str) -> bool {
    let mut depth = 0_usize;
    let mut in_string = false;
    let mut escaped = false;
    for byte in text.bytes() {
        if in_string {
            match byte {
                _ if escaped => escaped = false,
                b'\\' => escaped = true,
                b'"' => in_string = false,
                _ => {}
            }
            continue;
        }
        match byte {
            b'"' => in_string = true,
            b'[' | b'{' => {
                depth += 1;
                if depth > MAX_DEPTH {
                    return true;
                }
            }
            b']' | b'}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    false
}

impl<'de> Deserialize<'de> for Json {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = Box::<RawValue>::deserialize(deserializer)?;
        if too_deep(raw.get()) {
            return Err(D::Error::custom("recursion limit exceeded"));
        }
        // Cannot fail on text serde_json has just validated; the message
        // is fixed so that no input reaches it.
        Self::from_raw(raw).map_err(|_| D::Error::custom("unreadable JSON value"))
    }
}

impl Serialize for Json {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Null => serializer.serialize_unit(),
            Self::Bool(value) => serializer.serialize_bool(*value),
            // serde_json writes a RawValue verbatim.
            Self::Number(raw) => raw.serialize(serializer),
            Self::String(text) => serializer.serialize_str(text),
            Self::Array(items) => serializer.collect_seq(items),
            Self::Object(members) => serializer.collect_map(members),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn numbers_keep_their_text_and_the_rest_is_normalized() {
        let text = "{ \"z\": [1.10, 0.30000000000000004, 1e3, -0.0, -0, 1E+2],\n\
                    \"big\": 98765432109876543210, \"f\": 0.10000000000000001,\n\
                    \"g\": 1.2345678901234567, \"a\": {\"y\": 2.50, \"x\": null}, \"t\": true }";
        assert_eq!(
            Json::parse(text).unwrap().to_line().unwrap(),
            "{\"a\":{\"x\":null,\"y\":2.50},\"big\":98765432109876543210,\
             \"f\":0.10000000000000001,\"g\":1.2345678901234567,\"t\":true,\
             \"z\":[1.10,0.30000000000000004,1e3,-0.0,-0,1E+2]}"
        );
        // A top-level number keeps its text too.
        assert_eq!(Json::parse(" 1.10 ").unwrap().to_line().unwrap(), "1.10");
    }

    /// Apart from numbers, a line is what serde_json writes for a `Value`,
    /// which is how ouraring 0.3 wrote every stored line.
    #[test]
    fn without_odd_numbers_the_output_equals_serde_jsons() {
        for text in [
            "{\"b\":1,\"a\":[true,false,null,\"x\"],\"c\":{}}",
            "{\"id\":\"a\",\"id\":\"b\",\"n\":-7}",
            "{\"s\":\"\\u00e9\\n\\\"\\/\\u0001\\ud83d\\ude00\",\"\\u00e9\":[]}",
            "[ 1 , [ ] , { \"k\" : 2.5 } ]",
            "\"text\"",
            "null",
            "{\"x\":12345678901234,\"y\":-1.5e-7,\"z\":100.0}",
            "{\"Z\":1,\"a\":2,\"_\":3,\"\u{e9}\":4,\"10\":5,\"9\":6}",
        ] {
            let value: Value = serde_json::from_str(text).unwrap();
            let json = Json::parse(text).unwrap();
            assert_eq!(
                json.to_line().unwrap(),
                serde_json::to_string(&value).unwrap(),
                "{text}"
            );
            assert_eq!(
                serde_json::to_string_pretty(&json).unwrap(),
                serde_json::to_string_pretty(&value).unwrap(),
                "{text}"
            );
        }
    }

    #[test]
    fn pretty_output_keeps_numbers_too() {
        let json = Json::parse("{\"b\":[1.10],\"a\":1e3}").unwrap();
        assert_eq!(
            serde_json::to_string_pretty(&json).unwrap(),
            "{\n  \"a\": 1e3,\n  \"b\": [\n    1.10\n  ]\n}"
        );
    }

    #[test]
    fn invalid_or_too_deep_input_is_an_error_not_a_crash() {
        for text in ["", "{", "[1,]", "{\"a\":1}x", "01", "1.", "NaN"] {
            assert!(Json::parse(text).is_err(), "{text:?}");
        }
        // serde_json validates a RawValue without a depth limit, so the
        // limit is Json's own: as deep as serde_json allows a Value.
        let nested = |depth: usize| "[".repeat(depth) + &"]".repeat(depth);
        for depth in MAX_DEPTH - 2..=MAX_DEPTH + 2 {
            assert_eq!(
                Json::parse(&nested(depth)).is_ok(),
                serde_json::from_str::<Value>(&nested(depth)).is_ok(),
                "{depth}"
            );
        }
        assert!(Json::parse(&nested(MAX_DEPTH)).is_ok());
        assert!(Json::parse(&nested(100_000)).is_err());
        // Brackets inside strings do not count.
        let text = format!("[\"{}\\\"\"]", "[".repeat(1000));
        assert!(Json::parse(&text).is_ok());
    }

    #[test]
    fn members_and_strings_can_be_read() {
        let json = Json::parse("{\"id\":\"a\",\"n\":1,\"o\":{}}").unwrap();
        assert!(json.is_object());
        assert_eq!(json.get("id").and_then(Json::as_str), Some("a"));
        assert_eq!(json.get("n").and_then(Json::as_str), None);
        assert!(json.get("missing").is_none());
        assert!(Json::parse("[1]").unwrap().get("0").is_none());
    }
}
