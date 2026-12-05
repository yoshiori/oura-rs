//! The building blocks of the verify report that touch response data.
//!
//! The report is pasted into chats and issues, so it must never carry a
//! health or personal value. Every report type is made of counts, booleans,
//! names from this program's code, and the types below, which can only be
//! built through constructors that drop or vet what they are given:
//!
//! - [`JsonType`] keeps the type of a JSON node, never its content;
//! - [`SafePath`] keeps object keys only when they look like field names, and
//!   writes array indices as `[]`;
//! - [`EnumValue`] is the one place where a response string may appear: an
//!   enum value the model does not know, which is API vocabulary. It is kept
//!   only if it looks like a token, otherwise only its length is kept.

use std::fmt;

use serde::{Serialize, Serializer};
use serde_json::Value;

/// The longest enum value printed verbatim.
const MAX_TOKEN_CHARS: usize = 40;
/// The longest object key printed verbatim.
const MAX_KEY_CHARS: usize = 64;

/// What JSON type a node has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum JsonType {
    Null,
    Boolean,
    /// A number written without fraction or exponent.
    Integer,
    /// A number written with a fraction or an exponent, such as `60.0`.
    Float,
    String,
    Array,
    Object,
}

impl JsonType {
    pub fn of(value: &Value) -> Self {
        match value {
            Value::Null => Self::Null,
            Value::Bool(_) => Self::Boolean,
            Value::Number(n) if n.is_f64() => Self::Float,
            Value::Number(_) => Self::Integer,
            Value::String(_) => Self::String,
            Value::Array(_) => Self::Array,
            Value::Object(_) => Self::Object,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Null => "null",
            Self::Boolean => "boolean",
            Self::Integer => "integer",
            Self::Float => "float",
            Self::String => "string",
            Self::Array => "array",
            Self::Object => "object",
        }
    }
}

impl fmt::Display for JsonType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Segment {
    /// An object key that looks like a field name.
    Key(String),
    /// Any other object key.
    OtherKey,
    /// An array element, whatever its index.
    Element,
}

/// A path inside one document, such as `contributors.deep_sleep` or
/// `met.items[]`. The empty path is the document itself.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SafePath(Vec<Segment>);

impl SafePath {
    /// The document itself.
    pub fn root() -> Self {
        Self::default()
    }

    /// The member `key` of the object at this path. A key that does not
    /// look like a field name (`^[A-Za-z_][A-Za-z0-9_]*$`, at most 64
    /// characters) is written `<key>`, since it may be data.
    pub fn key(&self, key: &str) -> Self {
        let segment = if is_field_name(key) {
            Segment::Key(key.to_owned())
        } else {
            Segment::OtherKey
        };
        self.with(segment)
    }

    /// Any element of the array at this path.
    pub fn element(&self) -> Self {
        self.with(Segment::Element)
    }

    fn with(&self, segment: Segment) -> Self {
        let mut segments = self.0.clone();
        segments.push(segment);
        Self(segments)
    }

    /// The path of the object or array that contains this node.
    pub fn parent(&self) -> Option<Self> {
        let (_, parent) = self.0.split_last()?;
        Some(Self(parent.to_vec()))
    }

    /// Whether the last step is an array element (it then has no "absent").
    pub fn is_element(&self) -> bool {
        matches!(self.0.last(), Some(Segment::Element))
    }

    /// Whether `self` is `other` or lies inside it.
    pub fn starts_with(&self, other: &SafePath) -> bool {
        self.0.starts_with(&other.0)
    }

    /// The keys to follow from the document to this node, or `None` if the
    /// path goes through an array or a key that was not kept.
    pub fn keys(&self) -> Option<Vec<&str>> {
        self.0
            .iter()
            .map(|segment| match segment {
                Segment::Key(key) => Some(key.as_str()),
                Segment::OtherKey | Segment::Element => None,
            })
            .collect()
    }
}

impl fmt::Display for SafePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.is_empty() {
            return f.write_str("(document)");
        }
        for (i, segment) in self.0.iter().enumerate() {
            match segment {
                Segment::Element => f.write_str("[]")?,
                Segment::Key(key) => {
                    if i > 0 {
                        f.write_str(".")?;
                    }
                    f.write_str(key)?;
                }
                Segment::OtherKey => {
                    if i > 0 {
                        f.write_str(".")?;
                    }
                    f.write_str("<key>")?;
                }
            }
        }
        Ok(())
    }
}

impl Serialize for SafePath {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

fn is_field_name(key: &str) -> bool {
    let mut chars = key.chars();
    let starts_well = chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_');
    starts_well
        && key.len() <= MAX_KEY_CHARS
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// An enum value that a model kept in `Unknown`. Enum values are API
/// vocabulary (such as a new heart rate `source`), so a value that looks
/// like a token (`^[A-Za-z0-9_.-]{1,40}$`) is kept; anything else is
/// replaced by its length.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EnumValue(Vetted);

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Vetted {
    Token(String),
    NotAToken { chars: usize },
}

impl EnumValue {
    /// The only way to build an `EnumValue`.
    pub fn vet(value: &str) -> Self {
        let is_token = (1..=MAX_TOKEN_CHARS).contains(&value.len())
            && value
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'));
        if is_token {
            Self(Vetted::Token(value.to_owned()))
        } else {
            Self(Vetted::NotAToken {
                chars: value.chars().count(),
            })
        }
    }
}

impl fmt::Display for EnumValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Vetted::Token(token) => write!(f, "`{token}`"),
            Vetted::NotAToken { chars } => write!(f, "<non-token string, {chars} chars>"),
        }
    }
}

impl Serialize for EnumValue {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match &self.0 {
            Vetted::Token(token) => serializer.serialize_str(token),
            Vetted::NotAToken { chars } => {
                serializer.collect_str(&format_args!("<non-token string, {chars} chars>"))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn json_types_are_named_without_values() {
        let cases = [
            (json!(null), "null"),
            (json!(true), "boolean"),
            (json!(60), "integer"),
            (json!(-3), "integer"),
            (json!(60.0), "float"),
            (json!(987654321.125), "float"),
            (json!("x"), "string"),
            (json!([1]), "array"),
            (json!({"a": 1}), "object"),
        ];
        for (value, name) in cases {
            assert_eq!(JsonType::of(&value).to_string(), name, "{value}");
        }
    }

    #[test]
    fn paths_write_indices_as_brackets_and_hide_odd_keys() {
        let root = SafePath::root();
        assert_eq!(root.to_string(), "(document)");
        let path = root.key("met").key("items").element();
        assert_eq!(path.to_string(), "met.items[]");
        assert_eq!(
            root.key("episodes").element().key("tags").to_string(),
            "episodes[].tags"
        );
        for odd in [
            "someone@example.com",
            "2026-11-01",
            "has space",
            "1abc",
            "",
            "dash-key",
            "é",
            &"k".repeat(65),
        ] {
            assert_eq!(root.key("a").key(odd).to_string(), "a.<key>", "{odd}");
        }
        assert_eq!(root.key("_x9").to_string(), "_x9");
        assert_eq!(root.key(&"k".repeat(64)).to_string(), "k".repeat(64));
    }

    #[test]
    fn path_relations() {
        let items = SafePath::root().key("met").key("items");
        let element = items.element();
        assert!(element.is_element() && !items.is_element());
        assert_eq!(element.parent(), Some(items.clone()));
        assert_eq!(SafePath::root().parent(), None);
        assert!(element.starts_with(&items) && !items.starts_with(&element));
        assert_eq!(items.keys(), Some(vec!["met", "items"]));
        assert_eq!(element.keys(), None);
        assert_eq!(SafePath::root().key("a b").keys(), None);
    }

    #[test]
    fn enum_values_are_kept_only_when_they_look_like_tokens() {
        for token in ["meditation", "Gen4", "a.b-c_d", "x", &"t".repeat(40)] {
            assert_eq!(EnumValue::vet(token).to_string(), format!("`{token}`"));
            assert_eq!(
                serde_json::to_value(EnumValue::vet(token)).unwrap(),
                json!(token)
            );
        }
        for (value, chars) in [
            ("someone@example.com", 19),
            ("two words", 9),
            ("", 0),
            ("é", 1),
            ("line\nbreak", 10),
            ("`quoted`", 8),
        ] {
            let expected = format!("<non-token string, {chars} chars>");
            assert_eq!(EnumValue::vet(value).to_string(), expected, "{value:?}");
            assert_eq!(
                serde_json::to_value(EnumValue::vet(value)).unwrap(),
                json!(expected)
            );
        }
        let long = "t".repeat(41);
        assert_eq!(
            EnumValue::vet(&long).to_string(),
            "<non-token string, 41 chars>"
        );
    }
}
