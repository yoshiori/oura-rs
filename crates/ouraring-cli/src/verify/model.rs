//! The typed model of each endpoint, and what a decoded document did not
//! fit: keys kept in `extra()` and enum values kept in `Unknown`, found by
//! walking the decoded value.
//!
//! The library's tests have a similar walk (`tests/model_walk`); test code
//! cannot be shared with this crate and the walk must not become library
//! API, so this is a copy that reports [`SafePath`]s and vetted values
//! instead of strings. `tests::the_walk_reaches_every_object_and_enum`
//! checks against the spec that it misses no nested struct or enum.

use ouraring::models::*;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use super::decode::{Failure, decode};
use super::safe::{EnumValue, JsonType, SafePath};

/// What a decoded document had that its model does not know.
#[derive(Debug, Default, PartialEq)]
pub struct Unrecognized {
    /// Keys that landed in `extra()`, with the type of their value.
    pub extras: Vec<(SafePath, JsonType)>,
    /// Enum values that landed in `Unknown`, with the enum's name.
    pub enums: Vec<(SafePath, &'static str, EnumValue)>,
}

/// A response model whose unrecognized content can be listed.
trait Walk {
    fn walk(&self, at: &SafePath, out: &mut Unrecognized);
}

impl<T: Walk> Walk for Option<T> {
    fn walk(&self, at: &SafePath, out: &mut Unrecognized) {
        if let Some(value) = self {
            value.walk(at, out);
        }
    }
}

impl<T: Walk> Walk for Vec<T> {
    fn walk(&self, at: &SafePath, out: &mut Unrecognized) {
        let element = at.element();
        for value in self {
            value.walk(&element, out);
        }
    }
}

fn extras(extra: &Map<String, Value>, at: &SafePath, out: &mut Unrecognized) {
    for (key, value) in extra {
        out.extras.push((at.key(key), JsonType::of(value)));
    }
}

/// `Walk` for structs: their `extra()` plus the listed fields that hold
/// structs or enums.
macro_rules! struct_model {
    ($($ty:ty { $($field:ident),* })*) => {
        $(
            impl Walk for $ty {
                fn walk(&self, at: &SafePath, out: &mut Unrecognized) {
                    extras(self.extra(), at, out);
                    $(
                        let field = stringify!($field).trim_start_matches("r#");
                        self.$field.walk(&at.key(field), out);
                    )*
                }
            }
        )*
    };
}

/// `Walk` for string enums: a value in `Unknown` is reported, vetted.
macro_rules! enum_model {
    ($($ty:ident),* $(,)?) => {
        $(
            impl Walk for $ty {
                fn walk(&self, at: &SafePath, out: &mut Unrecognized) {
                    if let $ty::Unknown(value) = self {
                        out.enums.push((at.clone(), stringify!($ty), EnumValue::vet(value.as_str())));
                    }
                }
            }
        )*
    };
}

struct_model! {
    DailyActivity { contributors, met }
    ActivityContributors {}
    DailyCardiovascularAge {}
    DailyReadiness { contributors }
    ReadinessContributors {}
    DailyResilience { contributors, level }
    ResilienceContributors {}
    DailySleep { contributors }
    SleepContributors {}
    DailySpo2 { spo2_percentage }
    Spo2AggregatedValues {}
    DailyStress { day_summary }
    EnhancedTag {}
    HeartRate { source }
    PersonalInfo {}
    RestModePeriod { episodes }
    RestModeEpisode {}
    RingBatteryLevel {}
    RingConfiguration { color, design, hardware_type }
    Session { heart_rate, heart_rate_variability, mood, motion_count, r#type }
    Sleep {
        heart_rate, hrv, readiness, sleep_algorithm_version, sleep_analysis_reason, r#type
    }
    SleepReadiness { contributors }
    SleepTime { optimal_bedtime, recommendation, status }
    SleepTimeWindow {}
    Tag {}
    TimeSeries {}
    Vo2Max {}
    Workout { intensity, source }
}

enum_model!(
    DailyStressSummary,
    HeartRateSource,
    ResilienceLevel,
    RingColor,
    RingDesign,
    RingHardwareType,
    SessionMood,
    SessionType,
    SleepAlgorithmVersion,
    SleepAnalysisReason,
    SleepTimeRecommendation,
    SleepTimeStatus,
    SleepType,
    WorkoutIntensity,
    WorkoutSource,
);

/// What decoding a document found besides success.
#[derive(Debug, Default, PartialEq)]
pub struct Decoded {
    pub unrecognized: Unrecognized,
    /// The number type the model gave each number it decoded: `Integer` for
    /// `i64`, `Float` for `f64`.
    pub numbers: Vec<(SafePath, JsonType)>,
}

/// The typed side of an endpoint, as plain functions.
#[derive(Clone, Copy)]
pub struct Model {
    /// Decodes a document and lists what it did not fit.
    pub check: fn(&Value) -> Result<Decoded, Failure>,
    /// Whether two documents decode to equal values (`None` if either does
    /// not decode).
    pub same: fn(&Value, &Value) -> Option<bool>,
}

trait Typed: DeserializeOwned + Serialize + PartialEq + Walk {}
impl<T: DeserializeOwned + Serialize + PartialEq + Walk> Typed for T {}

fn model<T: Typed>() -> Model {
    Model {
        check: check::<T>,
        same: same::<T>,
    }
}

fn check<T: Typed>(raw: &Value) -> Result<Decoded, Failure> {
    let value: T = decode(raw)?;
    let mut decoded = Decoded::default();
    value.walk(&SafePath::root(), &mut decoded.unrecognized);
    // Serializing writes `i64` fields as integers and `f64` fields as
    // floats, whatever the response had.
    if let Ok(written) = serde_json::to_value(&value) {
        number_kinds(&written, &SafePath::root(), &mut decoded.numbers);
    }
    Ok(decoded)
}

fn number_kinds(written: &Value, at: &SafePath, out: &mut Vec<(SafePath, JsonType)>) {
    match written {
        Value::Number(_) => out.push((at.clone(), JsonType::of(written))),
        Value::Object(map) => {
            for (key, value) in map {
                number_kinds(value, &at.key(key), out);
            }
        }
        Value::Array(items) => {
            let element = at.element();
            for value in items {
                number_kinds(value, &element, out);
            }
        }
        _ => {}
    }
}

fn same<T: Typed>(a: &Value, b: &Value) -> Option<bool> {
    let a: T = decode(a).ok()?;
    let b: T = decode(b).ok()?;
    Some(a == b)
}

/// The model of the endpoint `name` (as in `ouraring::ENDPOINTS`).
pub fn for_endpoint(name: &str) -> Option<Model> {
    Some(match name {
        "daily_activity" => model::<DailyActivity>(),
        "daily_cardiovascular_age" => model::<DailyCardiovascularAge>(),
        "daily_readiness" => model::<DailyReadiness>(),
        "daily_resilience" => model::<DailyResilience>(),
        "daily_sleep" => model::<DailySleep>(),
        "daily_spo2" => model::<DailySpo2>(),
        "daily_stress" => model::<DailyStress>(),
        "enhanced_tag" => model::<EnhancedTag>(),
        "heartrate" => model::<HeartRate>(),
        "personal_info" => model::<PersonalInfo>(),
        "rest_mode_period" => model::<RestModePeriod>(),
        "ring_battery_level" => model::<RingBatteryLevel>(),
        "ring_configuration" => model::<RingConfiguration>(),
        "session" => model::<Session>(),
        "sleep" => model::<Sleep>(),
        "sleep_time" => model::<SleepTime>(),
        "tag" => model::<Tag>(),
        "vO2_max" => model::<Vo2Max>(),
        "workout" => model::<Workout>(),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::PathBuf;

    use super::*;
    use serde_json::json;

    #[test]
    fn every_endpoint_has_a_model() {
        for endpoint in ouraring::ENDPOINTS {
            assert!(for_endpoint(endpoint.name).is_some(), "{}", endpoint.name);
        }
        assert!(for_endpoint("nope").is_none());
    }

    #[test]
    fn extras_and_unknown_enums_are_found_with_their_paths() {
        let raw = json!({
            "id": "w", "activity": "cycling", "calories": 1.5, "day": "2026-11-01",
            "distance": null, "end_datetime": "2026-11-01T01:00:00+09:00",
            "intensity": "brutal", "label": null, "source": "two words",
            "start_datetime": "2026-11-01T00:00:00+09:00",
            "new_field": {"x": 1}, "other": [1]
        });
        let decoded = (for_endpoint("workout").unwrap().check)(&raw).unwrap();
        let extras: Vec<String> = decoded
            .unrecognized
            .extras
            .iter()
            .map(|(path, t)| format!("{path}: {t}"))
            .collect();
        assert_eq!(extras, ["new_field: object", "other: array"]);
        let enums: Vec<String> = decoded
            .unrecognized
            .enums
            .iter()
            .map(|(path, ty, value)| format!("{path} {ty} {value}"))
            .collect();
        assert_eq!(
            enums,
            [
                "intensity WorkoutIntensity `brutal`",
                "source WorkoutSource <non-token string, 9 chars>"
            ]
        );
        assert!(
            decoded
                .numbers
                .contains(&(SafePath::root().key("calories"), JsonType::Float))
        );
    }

    #[test]
    fn number_kinds_follow_the_model_not_the_response() {
        let raw = json!({"bpm": 61, "source": "rest", "timestamp": "2026-11-01T00:00:00Z"});
        let decoded = (for_endpoint("heartrate").unwrap().check)(&raw).unwrap();
        assert_eq!(
            decoded.numbers,
            [(SafePath::root().key("bpm"), JsonType::Integer)]
        );
        let raw = json!({"interval": 60, "items": [1, null, 2.5], "timestamp": "2026-11-01T00:00:00+09:00"});
        let mut numbers = Vec::new();
        let value: TimeSeries = serde_json::from_value(raw).unwrap();
        number_kinds(
            &serde_json::to_value(value).unwrap(),
            &SafePath::root(),
            &mut numbers,
        );
        let items = SafePath::root().key("items").element();
        assert_eq!(
            numbers,
            [
                (SafePath::root().key("interval"), JsonType::Float),
                (items.clone(), JsonType::Float),
                (items, JsonType::Float),
            ]
        );
    }

    #[test]
    fn same_compares_decoded_values() {
        let same = for_endpoint("heartrate").unwrap().same;
        let a = json!({"bpm": 61, "source": "rest", "timestamp": "2026-11-01T00:00:00.000Z"});
        let b = json!({"bpm": 61, "source": "rest", "timestamp": "2026-11-01T00:00:00+00:00"});
        let c = json!({"bpm": 62, "source": "rest", "timestamp": "2026-11-01T00:00:00Z"});
        assert_eq!(same(&a, &b), Some(true));
        assert_eq!(same(&a, &c), Some(false));
        assert_eq!(same(&a, &json!({})), None);
    }

    // --- Coverage of the walk, against the spec -----------------------------

    const EXTRA_KEY: &str = "zz_not_in_the_model";
    const UNKNOWN_VALUE: &str = "zz_not_an_enum_value";

    fn load_spec() -> Value {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../spec/openapi-1.43.json");
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap()
    }

    /// Builds an instance of a schema with every property present, one
    /// element per array, an extra key in every object and an unknown value
    /// in every enum, and records where it put them.
    struct Poison<'a> {
        schemas: &'a Map<String, Value>,
        objects: BTreeSet<SafePath>,
        enums: BTreeSet<SafePath>,
    }

    impl Poison<'_> {
        fn instance(&mut self, schema: &Value, at: &SafePath) -> Value {
            if let Some(reference) = schema.get("$ref").and_then(Value::as_str) {
                let name = reference.trim_start_matches("#/components/schemas/");
                match name {
                    "ISODate" => return json!("2026-11-01"),
                    "LocalizedDateTime" | "LocalDateTime" => {
                        return json!("2026-11-01T01:02:03+02:00");
                    }
                    "UtcDateTime" => return json!("2026-11-01T01:02:03Z"),
                    _ => {}
                }
                let resolved = self.schemas[name].clone();
                return self.instance(&resolved, at);
            }
            if let Some(alternatives) = schema.get("anyOf").and_then(Value::as_array) {
                let inner = alternatives
                    .iter()
                    .find(|alt| alt.get("type") != Some(&json!("null")))
                    .unwrap()
                    .clone();
                return self.instance(&inner, at);
            }
            if schema.get("enum").is_some() {
                self.enums.insert(at.clone());
                return json!(UNKNOWN_VALUE);
            }
            if let Some(properties) = schema.get("properties").and_then(Value::as_object) {
                self.objects.insert(at.clone());
                let mut object = Map::new();
                for (name, property) in properties {
                    object.insert(name.clone(), self.instance(property, &at.key(name)));
                }
                object.insert(EXTRA_KEY.to_owned(), json!(1));
                return Value::Object(object);
            }
            match schema.get("type").and_then(Value::as_str) {
                Some("array") => json!([self.instance(&schema["items"], &at.element())]),
                Some("string") => match schema.get("format").and_then(Value::as_str) {
                    Some("date") => json!("2026-11-01"),
                    Some("date-time") => json!("2026-11-01T01:02:03Z"),
                    _ => json!("text"),
                },
                Some("integer") => json!(7),
                Some("number") => json!(1.5),
                Some("boolean") => json!(true),
                other => panic!("unsupported schema {other:?}: {schema}"),
            }
        }
    }

    /// The document schema of each endpoint: the `data` items of its list
    /// response, or the response itself.
    fn document_schema<'a>(spec: &'a Value, name: &str) -> &'a str {
        let schemas = &spec["components"]["schemas"];
        let response = &spec["paths"][format!("/v2/usercollection/{name}")]["get"]["responses"]["200"]
            ["content"]["application/json"]["schema"];
        let reference = response
            .get("anyOf")
            .map_or(response, |alternatives| &alternatives[0])["$ref"]
            .as_str()
            .unwrap()
            .trim_start_matches("#/components/schemas/");
        match schemas[reference]["properties"]["data"]["items"]["$ref"].as_str() {
            Some(item) => item.trim_start_matches("#/components/schemas/"),
            None => reference,
        }
    }

    /// A known field that a spec bump adds must leave the list (and become a
    /// model field), so that verify reports it as what it then is.
    #[test]
    fn known_fields_beyond_the_spec_are_not_in_the_spec() {
        let spec = load_spec();
        for (endpoint, field, _) in super::super::report::KNOWN_BEYOND_SPEC {
            assert!(
                ouraring::ENDPOINTS.iter().any(|e| e.name == *endpoint),
                "{endpoint}"
            );
            let schema = &spec["components"]["schemas"][document_schema(&spec, endpoint)];
            assert!(
                schema["properties"].get(*field).is_none(),
                "{endpoint}.{field} is in the spec now; remove it from KNOWN_BEYOND_SPEC"
            );
        }
    }

    #[test]
    fn the_walk_reaches_every_object_and_enum() {
        let spec = load_spec();
        let schemas = spec["components"]["schemas"].as_object().unwrap();
        for endpoint in ouraring::ENDPOINTS {
            let schema_name = document_schema(&spec, endpoint.name);
            let mut poison = Poison {
                schemas,
                objects: BTreeSet::new(),
                enums: BTreeSet::new(),
            };
            let instance = poison.instance(&schemas[schema_name].clone(), &SafePath::root());
            let decoded = (for_endpoint(endpoint.name).unwrap().check)(&instance)
                .unwrap_or_else(|f| panic!("{}: {} {}", endpoint.name, f.path, f.category));
            let found_extras: BTreeSet<SafePath> = decoded
                .unrecognized
                .extras
                .iter()
                .map(|(path, _)| path.parent().unwrap())
                .collect();
            let found_enums: BTreeSet<SafePath> = decoded
                .unrecognized
                .enums
                .iter()
                .map(|(path, _, _)| path.clone())
                .collect();
            assert_eq!(
                found_extras, poison.objects,
                "{}: objects whose extra() the walk misses or invents",
                endpoint.name
            );
            assert_eq!(
                found_enums, poison.enums,
                "{}: enums the walk misses or invents",
                endpoint.name
            );
        }
    }
}
