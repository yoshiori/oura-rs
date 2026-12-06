//! Checks every response model, and the endpoint table, against the OpenAPI
//! spec in `spec/` (outside the crate, so this test only runs from the
//! repository).
//!
//! From each component schema the synthesizer builds JSON instances:
//!
//! - "full": every property present and non-null, `$ref`s resolved, arrays
//!   with one element, one instance per enum value so that every value of
//!   every enum is used;
//! - "minimal": only `required` properties, nullable ones as `null`.
//!
//! Every instance must deserialize into the mapped Rust type. For "full",
//! nothing may land in `extra()` or in an enum's `Unknown`, re-serializing
//! must write exactly the spec's keys, and deserializing that output again
//! must give an equal value. A required non-null property must be required
//! in Rust too, unless listed in [`LOOSER_THAN_SPEC`].
//!
//! Request bodies, which are serialize-only, are mapped in [`requests`]:
//! built from the same instances, they must serialize back to them exactly.
//!
//! Every schema is either mapped in [`models`] or [`requests`], or listed in
//! [`IGNORED`] with a reason, so a spec bump that adds a schema, a property
//! or an enum value fails here, naming it. The `/v2/usercollection` and
//! `/v2/webhook` paths are compared with what the crate implements as well.

mod model_walk;

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use ouraring::models::*;
use ouraring::oauth::Scope;
use ouraring::webhook::{
    Admin, CreateSubscription, DataType, Operation, Subscription, UpdateSubscription,
};
use ouraring::{ClientSecret, ENDPOINTS, EndpointKind};
use serde_json::{Map, Value, json};

use model_walk::Model;

// --- The spec ---------------------------------------------------------------

/// Loads the single `spec/openapi-*.json` of the repository.
fn load_spec() -> Value {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../spec");
    let files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", dir.display()))
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            let name = path.file_name().unwrap().to_string_lossy();
            name.starts_with("openapi-") && name.ends_with(".json")
        })
        .collect();
    assert_eq!(
        files.len(),
        1,
        "expected exactly one spec/openapi-*.json, found {files:?}; keep only the current spec"
    );
    serde_json::from_str(&std::fs::read_to_string(&files[0]).unwrap()).unwrap()
}

fn schemas(spec: &Value) -> &Map<String, Value> {
    spec["components"]["schemas"].as_object().unwrap()
}

// --- The synthesizer --------------------------------------------------------

/// Which instance to build from a schema.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Mode {
    /// Every property, non-null; enums take value `variant % len`.
    Full { variant: usize },
    /// Required properties only; nullable ones are `null`.
    Minimal,
}

const DATE: &str = "2026-11-01";
const LOCAL_DATE_TIME: &str = "2026-11-01T01:02:03.456+02:00";
const UTC_DATE_TIME: &str = "2026-11-01T01:02:03.456Z";
const UUID: &str = "5d3fe17b-f880-4d93-b9b6-afbfb76c1e78";

/// String schemas that the spec references by name and whose content is a
/// date or a date-time. Their names are also in [`IGNORED`].
fn string_alias(name: &str) -> Option<&'static str> {
    match name {
        "ISODate" => Some(DATE),
        "LocalizedDateTime" | "LocalDateTime" => Some(LOCAL_DATE_TIME),
        "UtcDateTime" => Some(UTC_DATE_TIME),
        _ => None,
    }
}

fn ref_name(schema: &Value) -> Option<&str> {
    let reference = schema.get("$ref")?.as_str()?;
    Some(
        reference
            .strip_prefix("#/components/schemas/")
            .unwrap_or_else(|| panic!("unsupported $ref {reference}")),
    )
}

/// The non-null alternative of an `anyOf`, and whether `null` is allowed.
fn any_of(alternatives: &[Value]) -> (&Value, bool) {
    let non_null: Vec<&Value> = alternatives
        .iter()
        .filter(|alt| alt.get("type") != Some(&json!("null")))
        .collect();
    assert_eq!(
        non_null.len(),
        1,
        "unsupported anyOf {alternatives:?}: only `anyOf [T, null]` is implemented"
    );
    (non_null[0], non_null.len() < alternatives.len())
}

struct Synth<'a> {
    schemas: &'a Map<String, Value>,
}

impl Synth<'_> {
    fn resolve(&self, name: &str) -> &Value {
        self.schemas
            .get(name)
            .unwrap_or_else(|| panic!("$ref to missing schema {name}"))
    }

    /// Builds one instance of `schema`.
    fn instance(&self, schema: &Value, mode: Mode) -> Value {
        if let Some(name) = ref_name(schema) {
            if let Some(value) = string_alias(name) {
                return json!(value);
            }
            return self.instance(self.resolve(name), mode);
        }
        if let Some(alternatives) = schema.get("anyOf") {
            let (inner, nullable) = any_of(alternatives.as_array().unwrap());
            return match mode {
                Mode::Minimal if nullable => Value::Null,
                _ => self.instance(inner, mode),
            };
        }
        if let Some(values) = schema.get("enum") {
            let values = values.as_array().unwrap();
            let index = match mode {
                Mode::Full { variant } => variant % values.len(),
                Mode::Minimal => 0,
            };
            return values[index].clone();
        }
        if schema.get("properties").is_some() {
            return self.object(schema, mode);
        }
        match schema.get("type").and_then(Value::as_str) {
            Some("object") => self.object(schema, mode),
            Some("array") => match mode {
                Mode::Full { .. } => json!([self.instance(&schema["items"], mode)]),
                Mode::Minimal => json!([]),
            },
            Some("string") => match schema.get("format").and_then(Value::as_str) {
                None => json!("text"),
                Some("date") => json!(DATE),
                Some("date-time") => json!(UTC_DATE_TIME),
                Some("uuid4") => json!(UUID),
                Some(other) => panic!("unsupported string format {other:?} in {schema}"),
            },
            Some("integer") => json!(7),
            // Not integral, so an `i64` field for a spec `number` fails.
            Some("number") => json!(1.5),
            Some("boolean") => json!(true),
            Some("null") => Value::Null,
            _ => panic!("unsupported schema construct {schema}"),
        }
    }

    fn object(&self, schema: &Value, mode: Mode) -> Value {
        let required: BTreeSet<&str> = schema
            .get("required")
            .and_then(Value::as_array)
            .map(|names| names.iter().map(|n| n.as_str().unwrap()).collect())
            .unwrap_or_default();
        let mut object = Map::new();
        if let Some(properties) = schema.get("properties").and_then(Value::as_object) {
            for (name, property) in properties {
                if matches!(mode, Mode::Full { .. }) || required.contains(name.as_str()) {
                    object.insert(name.clone(), self.instance(property, mode));
                }
            }
        }
        if let Some(additional) = schema.get("additionalProperties")
            && additional.is_object()
            && matches!(mode, Mode::Full { .. })
        {
            object.insert("key".to_owned(), self.instance(additional, mode));
        }
        Value::Object(object)
    }

    /// How many "full" instances are needed to use every enum value: the
    /// length of the longest enum reachable from `schema` (at least 1).
    fn variants(&self, schema: &Value) -> usize {
        self.variants_inner(schema, &mut BTreeSet::new())
    }

    fn variants_inner<'s>(&'s self, schema: &'s Value, seen: &mut BTreeSet<&'s str>) -> usize {
        if let Some(name) = ref_name(schema) {
            if string_alias(name).is_some() || !seen.insert(name) {
                return 1;
            }
            return self.variants_inner(self.resolve(name), seen);
        }
        let mut count = schema
            .get("enum")
            .and_then(Value::as_array)
            .map_or(1, Vec::len);
        let children = schema
            .get("anyOf")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .chain(
                schema
                    .get("properties")
                    .and_then(Value::as_object)
                    .into_iter()
                    .flat_map(Map::values),
            )
            .chain(schema.get("items"))
            .chain(schema.get("additionalProperties").filter(|a| a.is_object()));
        for child in children {
            count = count.max(self.variants_inner(child, seen));
        }
        count
    }
}

// --- The mapping ------------------------------------------------------------

/// Deserializes an instance into the Rust type and returns the problems found.
type Check = fn(schema: &str, instance: &Value, mode: Mode) -> Vec<String>;

fn check<T: Model>(schema: &str, instance: &Value, mode: Mode) -> Vec<String> {
    let value: T = match serde_path_to_error::deserialize(instance) {
        Ok(value) => value,
        Err(e) => {
            return vec![format!(
                "{schema} ({mode:?}): does not deserialize at `{}`: {}",
                e.path(),
                e.inner()
            )];
        }
    };
    let mut problems = Vec::new();
    let written = serde_json::to_value(&value).unwrap();
    if matches!(mode, Mode::Full { .. }) {
        value.unknowns(schema, &mut problems);
        key_differences(instance, &written, schema, &mut problems);
    }
    match serde_json::from_value::<T>(written) {
        Ok(again) if again == value => {}
        Ok(again) => problems.push(format!(
            "{schema} ({mode:?}): changed in a serialize round trip: {value:?} became {again:?}"
        )),
        Err(e) => problems.push(format!(
            "{schema} ({mode:?}): its own serialization does not deserialize: {e}"
        )),
    }
    problems
}

/// Reports keys the Rust type writes that the instance lacks (a field that is
/// not in the spec, or a misspelled one) and keys it drops.
fn key_differences(spec: &Value, written: &Value, at: &str, out: &mut Vec<String>) {
    match (spec, written) {
        (Value::Object(spec), Value::Object(written)) => {
            for key in written.keys().filter(|k| !spec.contains_key(*k)) {
                out.push(format!(
                    "{at}.{key}: the Rust type writes a key the spec does not have"
                ));
            }
            for (key, value) in spec {
                match written.get(key) {
                    Some(w) => key_differences(value, w, &format!("{at}.{key}"), out),
                    None => out.push(format!("{at}.{key}: dropped when re-serializing")),
                }
            }
        }
        (Value::Array(spec), Value::Array(written)) => {
            for (i, (s, w)) in spec.iter().zip(written).enumerate() {
                key_differences(s, w, &format!("{at}[{i}]"), out);
            }
        }
        _ => {}
    }
}

/// Schema name -> Rust type.
fn models() -> Vec<(&'static str, Check)> {
    vec![
        ("PublicDailyActivity", check::<DailyActivity>),
        ("PublicActivityContributors", check::<ActivityContributors>),
        (
            "PublicDailyCardiovascularAge",
            check::<DailyCardiovascularAge>,
        ),
        ("PublicDailyReadiness", check::<DailyReadiness>),
        (
            "PublicReadinessContributors",
            check::<ReadinessContributors>,
        ),
        ("DailyResilienceModel", check::<DailyResilience>),
        ("ResilienceContributors", check::<ResilienceContributors>),
        ("LongTermResilienceLevel", check::<ResilienceLevel>),
        ("PublicDailySleep", check::<DailySleep>),
        ("PublicSleepContributors", check::<SleepContributors>),
        ("PublicDailySpO2", check::<DailySpo2>),
        ("PublicSpo2AggregatedValues", check::<Spo2AggregatedValues>),
        ("PublicDailyStress", check::<DailyStress>),
        ("PublicDailyStressSummary", check::<DailyStressSummary>),
        ("EnhancedTagModel", check::<EnhancedTag>),
        ("PublicHeartRateRow", check::<HeartRate>),
        ("PublicHeartRateSource", check::<HeartRateSource>),
        ("PersonalInfoResponse", check::<PersonalInfo>),
        ("PublicRestModePeriod", check::<RestModePeriod>),
        ("PublicRestModeEpisode", check::<RestModeEpisode>),
        ("PublicRingBatteryLevelRow", check::<RingBatteryLevel>),
        ("PublicRingConfiguration", check::<RingConfiguration>),
        ("PublicRingColor", check::<RingColor>),
        ("PublicRingDesign", check::<RingDesign>),
        ("PublicRingHardwareType", check::<RingHardwareType>),
        ("PublicSample", check::<TimeSeries>),
        ("PublicSession", check::<Session>),
        ("PublicMomentType", check::<SessionType>),
        ("PublicMomentMood", check::<SessionMood>),
        ("PublicModifiedSleepModel", check::<Sleep>),
        ("PublicReadiness", check::<SleepReadiness>),
        (
            "PublicSleepAlgorithmVersion",
            check::<SleepAlgorithmVersion>,
        ),
        ("PublicSleepAnalysisReason", check::<SleepAnalysisReason>),
        ("PublicSleepType", check::<SleepType>),
        ("PublicSleepTime", check::<SleepTime>),
        ("PublicSleepTimeWindow", check::<SleepTimeWindow>),
        (
            "PublicSleepTimeRecommendation",
            check::<SleepTimeRecommendation>,
        ),
        ("PublicSleepTimeStatus", check::<SleepTimeStatus>),
        ("TagModel", check::<Tag>),
        ("PublicVO2Max", check::<Vo2Max>),
        ("PublicWorkout", check::<Workout>),
        ("PublicWorkoutIntensity", check::<WorkoutIntensity>),
        ("PublicWorkoutSource", check::<WorkoutSource>),
        ("WebhookSubscriptionModel", check::<Subscription>),
        ("WebhookOperation", check::<Operation>),
        ("ExtApiV2DataType", check::<DataType>),
    ]
}

/// Schemas with no Rust type of their own, and why.
const IGNORED: &[(&str, &str)] = &[
    ("ISODate", "string alias: a date, `jiff::civil::Date`"),
    (
        "LocalDateTime",
        "string alias: a date-time with offset, `OffsetDateTime`",
    ),
    (
        "LocalizedDateTime",
        "string alias: a date-time with offset, `OffsetDateTime`",
    ),
    ("UtcDateTime", "string alias: an instant, `jiff::Timestamp`"),
    (
        "Array_Union_float__NoneType__Bits64_",
        "inlined as `Vec<Option<f64>>` in `TimeSeries::items`",
    ),
    (
        "MultiDocumentResponseDict",
        "list envelope, handled by `Pages`",
    ),
    (
        "MultiDocumentResponse_DailyResilienceModel_",
        "list envelope, handled by `Pages`",
    ),
    (
        "MultiDocumentResponse_EnhancedTagModel_",
        "list envelope, handled by `Pages`",
    ),
    (
        "MultiDocumentResponse_PublicDailyActivity_",
        "list envelope, handled by `Pages`",
    ),
    (
        "MultiDocumentResponse_PublicDailyCardiovascularAge_",
        "list envelope, handled by `Pages`",
    ),
    (
        "MultiDocumentResponse_PublicDailyReadiness_",
        "list envelope, handled by `Pages`",
    ),
    (
        "MultiDocumentResponse_PublicDailySleep_",
        "list envelope, handled by `Pages`",
    ),
    (
        "MultiDocumentResponse_PublicDailySpO2_",
        "list envelope, handled by `Pages`",
    ),
    (
        "MultiDocumentResponse_PublicDailyStress_",
        "list envelope, handled by `Pages`",
    ),
    (
        "MultiDocumentResponse_PublicModifiedSleepModel_",
        "list envelope, handled by `Pages`",
    ),
    (
        "MultiDocumentResponse_PublicRestModePeriod_",
        "list envelope, handled by `Pages`",
    ),
    (
        "MultiDocumentResponse_PublicRingConfiguration_",
        "list envelope, handled by `Pages`",
    ),
    (
        "MultiDocumentResponse_PublicSession_",
        "list envelope, handled by `Pages`",
    ),
    (
        "MultiDocumentResponse_PublicSleepTime_",
        "list envelope, handled by `Pages`",
    ),
    (
        "MultiDocumentResponse_PublicVO2Max_",
        "list envelope, handled by `Pages`",
    ),
    (
        "MultiDocumentResponse_PublicWorkout_",
        "list envelope, handled by `Pages`",
    ),
    (
        "MultiDocumentResponse_TagModel_",
        "list envelope, handled by `Pages`",
    ),
    (
        "TimeSeriesResponseDict",
        "list envelope, handled by `Pages`",
    ),
    (
        "TimeSeriesResponse_PublicHeartRateRow_",
        "list envelope, handled by `Pages`",
    ),
    (
        "TimeSeriesResponse_PublicRingBatteryLevelRow_",
        "list envelope, handled by `Pages`",
    ),
    (
        "HTTPValidationError",
        "HTTP 422 body, handled by `Error::Validation`",
    ),
    (
        "ValidationError",
        "HTTP 422 body, handled by `Error::Validation`",
    ),
];

/// Request bodies are serialize-only, so instead of a round trip, each
/// mapping builds the Rust request from a synthesized instance (through its
/// public constructor and `with_*` methods) and returns its serialization,
/// which must equal the instance. A property the spec adds, or one whose
/// requiredness changes, then shows up as a difference.
type Build = fn(instance: &Value) -> Value;

/// Request schema name -> builder.
fn requests() -> Vec<(&'static str, Build)> {
    vec![
        (
            "CreateWebhookSubscriptionRequest",
            build_create_subscription,
        ),
        (
            "UpdateWebhookSubscriptionRequest",
            build_update_subscription,
        ),
    ]
}

fn string_at<'a>(instance: &'a Value, key: &str) -> Option<&'a str> {
    instance.get(key).and_then(Value::as_str)
}

fn required_string<'a>(instance: &'a Value, key: &str) -> &'a str {
    string_at(instance, key).unwrap_or_else(|| panic!("no string {key:?} in {instance}"))
}

fn build_create_subscription(instance: &Value) -> Value {
    let request = CreateSubscription::new(
        required_string(instance, "callback_url"),
        required_string(instance, "verification_token"),
        Operation::from(required_string(instance, "event_type")),
        DataType::from(required_string(instance, "data_type")),
    );
    serde_json::to_value(request).unwrap()
}

fn build_update_subscription(instance: &Value) -> Value {
    let mut request = UpdateSubscription::new(required_string(instance, "verification_token"));
    if let Some(url) = string_at(instance, "callback_url") {
        request = request.with_callback_url(url);
    }
    if let Some(event_type) = string_at(instance, "event_type") {
        request = request.with_event_type(Operation::from(event_type));
    }
    if let Some(data_type) = string_at(instance, "data_type") {
        request = request.with_data_type(DataType::from(data_type));
    }
    serde_json::to_value(request).unwrap()
}

// --- The tests --------------------------------------------------------------

#[test]
fn every_schema_is_mapped_or_ignored() {
    let spec = load_spec();
    let in_spec: BTreeSet<&str> = schemas(&spec).keys().map(String::as_str).collect();
    let mapped: Vec<&str> = models()
        .iter()
        .map(|(name, _)| *name)
        .chain(requests().iter().map(|(name, _)| *name))
        .collect();
    let ignored: Vec<&str> = IGNORED.iter().map(|(name, _)| *name).collect();

    let mut problems = Vec::new();
    let mut seen = BTreeSet::new();
    for name in mapped.iter().chain(&ignored) {
        if !seen.insert(*name) {
            problems.push(format!(
                "{name}: listed twice in models() / requests() / IGNORED"
            ));
        }
        if !in_spec.contains(name) {
            problems.push(format!(
                "{name}: listed in models(), requests() or IGNORED but not in the spec; \
                 remove the entry"
            ));
        }
    }
    for name in &in_spec {
        if !seen.contains(name) {
            problems.push(format!(
                "{name}: schema is neither mapped in models() or requests() nor listed in \
                 IGNORED; add a Rust type for it, or ignore it with a reason"
            ));
        }
    }
    assert!(problems.is_empty(), "\n{}\n", problems.join("\n"));
}

#[test]
fn every_mapped_schema_round_trips_through_its_model() {
    let spec = load_spec();
    let synth = Synth {
        schemas: schemas(&spec),
    };
    let mut problems = Vec::new();
    for (name, check) in models() {
        let Some(schema) = synth.schemas.get(name) else {
            continue; // reported by every_schema_is_mapped_or_ignored
        };
        for variant in 0..synth.variants(schema) {
            let mode = Mode::Full { variant };
            problems.extend(check(name, &synth.instance(schema, mode), mode));
        }
        problems.extend(check(
            name,
            &synth.instance(schema, Mode::Minimal),
            Mode::Minimal,
        ));
    }
    problems.dedup();
    assert!(problems.is_empty(), "\n{}\n", problems.join("\n"));
}

/// Required, non-nullable spec properties that the Rust type deliberately
/// accepts as `null` or absent, and why. Each needs a doc comment on the field.
const LOOSER_THAN_SPEC: &[(&str, &str, &str)] = &[
    (
        "PublicHeartRateRow",
        "timestamp_unix",
        "the sandbox omits it (2026-12-05), and so does production: absent from all 241,059 \
         samples of one account (2026-12-06)",
    ),
    (
        "PublicRingBatteryLevelRow",
        "timestamp_unix",
        "the sandbox omits it (2026-12-05), as production does for heartrate (2026-12-06)",
    ),
];

/// The other direction of the round trip: a property the spec requires and
/// never allows to be `null` must not be an `Option` in Rust, unless it is
/// listed in [`LOOSER_THAN_SPEC`].
#[test]
fn required_properties_are_required_in_rust() {
    let spec = load_spec();
    let synth = Synth {
        schemas: schemas(&spec),
    };
    let mut problems = Vec::new();
    let mut used = BTreeSet::new();
    for (name, check) in models() {
        let Some(schema) = synth.schemas.get(name) else {
            continue;
        };
        let Some(required) = schema.get("required").and_then(Value::as_array) else {
            continue;
        };
        let full = synth.instance(schema, Mode::Full { variant: 0 });
        for property in required.iter().map(|p| p.as_str().unwrap()) {
            let nullable = schema["properties"][property]
                .get("anyOf")
                .is_some_and(|alts| any_of(alts.as_array().unwrap()).1);
            if nullable {
                continue;
            }
            let mut instance = full.clone();
            instance[property] = Value::Null;
            let accepted = check(name, &instance, Mode::Minimal).is_empty();
            let allowed = LOOSER_THAN_SPEC
                .iter()
                .any(|(s, p, _)| *s == name && *p == property);
            if allowed {
                used.insert((name, property));
            }
            if accepted && !allowed {
                problems.push(format!(
                    "{name}.{property}: the spec requires a non-null value but the Rust type \
                     accepts null; make the field non-optional, or list it in LOOSER_THAN_SPEC \
                     with the evidence"
                ));
            }
            if !accepted && allowed {
                problems.push(format!(
                    "{name}.{property}: listed in LOOSER_THAN_SPEC but the Rust type rejects null"
                ));
            }
        }
    }
    for (schema, property, _) in LOOSER_THAN_SPEC {
        if !used.contains(&(*schema, *property)) {
            problems.push(format!(
                "{schema}.{property}: listed in LOOSER_THAN_SPEC but not a required, \
                 non-nullable property of a mapped schema; remove the entry"
            ));
        }
    }
    assert!(problems.is_empty(), "\n{}\n", problems.join("\n"));
}

/// OAuth scopes the crate names although the spec does not list them, and
/// the evidence that the API requires them.
const SCOPES_BEYOND_SPEC: &[(&str, &str)] = &[
    (
        "stress",
        "production daily_resilience answers 401 \"Token is not authorized access stress \
         scope.\" without it (2026-12-06)",
    ),
    (
        "ring_configuration",
        "production ring_configuration and ring_battery_level answer 401 \"Token is not \
         authorized access ring_configuration scope.\" without it (2026-12-06)",
    ),
];

/// Every scope of the spec is a named `Scope` in `Scope::ALL`; every named
/// scope beyond the spec is in [`SCOPES_BEYOND_SPEC`] with its evidence, and
/// `Scope::ALL` holds nothing else.
#[test]
fn scopes_match_the_spec() {
    let spec = load_spec();
    let in_spec: BTreeSet<&str> =
        spec["components"]["securitySchemes"]["OAuth2"]["flows"]["authorizationCode"]["scopes"]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
    let all: BTreeSet<&str> = Scope::ALL.iter().map(Scope::as_str).collect();
    let mut problems = Vec::new();
    for name in &in_spec {
        if matches!(Scope::from(*name), Scope::Unknown(_)) {
            problems.push(format!("{name}: in the spec but not a named Scope; add it"));
        }
        if !all.contains(name) {
            problems.push(format!("{name}: in the spec but not in Scope::ALL"));
        }
    }
    for (name, _) in SCOPES_BEYOND_SPEC {
        if in_spec.contains(name) {
            problems.push(format!(
                "{name}: listed in SCOPES_BEYOND_SPEC but the spec has it now; remove the entry"
            ));
        }
        if matches!(Scope::from(*name), Scope::Unknown(_)) {
            problems.push(format!(
                "{name}: listed in SCOPES_BEYOND_SPEC but not a named Scope"
            ));
        }
    }
    for name in &all {
        if !in_spec.contains(name) && !SCOPES_BEYOND_SPEC.iter().any(|(n, _)| n == name) {
            problems.push(format!(
                "{name}: in Scope::ALL but not in the spec; list it in SCOPES_BEYOND_SPEC with \
                 the evidence"
            ));
        }
    }
    assert!(problems.is_empty(), "\n{}\n", problems.join("\n"));
}

#[test]
fn endpoint_table_matches_the_spec() {
    let spec = load_spec();
    const PREFIX: &str = "/v2/usercollection/";
    let mut in_spec = BTreeMap::new();
    for (path, item) in spec["paths"].as_object().unwrap() {
        let Some(name) = path.strip_prefix(PREFIX) else {
            continue;
        };
        if name.contains('/') {
            continue; // get by ID
        }
        let params: BTreeSet<&str> = item["get"]["parameters"]
            .as_array()
            .map(|ps| ps.iter().map(|p| p["name"].as_str().unwrap()).collect())
            .unwrap_or_default();
        let kind = if params.contains("start_date") {
            "Collection"
        } else if params.contains("start_datetime") {
            "Series"
        } else if params.contains("next_token") {
            "Listing"
        } else {
            "Single"
        };
        in_spec.insert(name.to_owned(), kind);
    }
    let table: BTreeMap<String, &str> = ENDPOINTS
        .iter()
        .map(|e| {
            let kind = match e.kind {
                EndpointKind::Collection => "Collection",
                EndpointKind::Series => "Series",
                EndpointKind::Listing => "Listing",
                EndpointKind::Single => "Single",
                _ => "unknown kind",
            };
            (e.name.to_owned(), kind)
        })
        .collect();
    assert_eq!(
        table.len(),
        ENDPOINTS.len(),
        "ENDPOINTS has duplicate names"
    );
    assert_eq!(
        table, in_spec,
        "ENDPOINTS (left) differs from the spec's {PREFIX}* paths (right)"
    );
}

/// The schema of one element of a list endpoint's `data`.
fn list_item_schema<'s>(spec: &'s Value, name: &str) -> &'s Value {
    let response = &spec["paths"][format!("/v2/usercollection/{name}")]["get"]["responses"]["200"]
        ["content"]["application/json"]["schema"];
    let list = response
        .get("anyOf")
        .map_or(response, |alternatives| &alternatives[0]);
    let list_name = ref_name(list).unwrap_or_else(|| panic!("{name}: no list schema"));
    let item = &schemas(spec)[list_name]["properties"]["data"]["items"];
    let item_name = ref_name(item).unwrap_or_else(|| panic!("{name}: no item schema"));
    &schemas(spec)[item_name]
}

/// `EndpointInfo::day_field` (what `Collection::list` filters on) is set for
/// collections only, and names a required, non-null date of the document.
#[test]
fn day_fields_are_required_dates_of_the_documents() {
    let spec = load_spec();
    let mut problems = Vec::new();
    for endpoint in ENDPOINTS {
        let Some(field) = endpoint.day_field else {
            if endpoint.kind == EndpointKind::Collection {
                problems.push(format!(
                    "{}: a collection without a day_field",
                    endpoint.name
                ));
            }
            continue;
        };
        if endpoint.kind != EndpointKind::Collection {
            problems.push(format!("{}: day_field on a non-collection", endpoint.name));
            continue;
        }
        let item = list_item_schema(&spec, endpoint.name);
        let required = item["required"]
            .as_array()
            .is_some_and(|r| r.iter().any(|p| p == field));
        let property = &item["properties"][field];
        let is_date = ref_name(property) == Some("ISODate") || property["format"] == "date";
        if !required || !is_date {
            problems.push(format!(
                "{}.{field}: not a required, non-null date ({property})",
                endpoint.name
            ));
        }
    }
    assert!(problems.is_empty(), "\n{}\n", problems.join("\n"));
}

#[test]
fn request_bodies_match_the_spec() {
    let spec = load_spec();
    let synth = Synth {
        schemas: schemas(&spec),
    };
    let mut problems = Vec::new();
    for (name, build) in requests() {
        let Some(schema) = synth.schemas.get(name) else {
            continue; // reported by every_schema_is_mapped_or_ignored
        };
        let modes = (0..synth.variants(schema))
            .map(|variant| Mode::Full { variant })
            .chain([Mode::Minimal]);
        for mode in modes {
            let instance = synth.instance(schema, mode);
            let written = build(&instance);
            if written != instance {
                problems.push(format!(
                    "{name} ({mode:?}): the Rust request serializes to {written}, \
                     the spec instance is {instance}"
                ));
            }
        }
    }
    assert!(problems.is_empty(), "\n{}\n", problems.join("\n"));
}

/// Every `/v2/webhook/*` operation of the spec, as `METHOD path`, must be
/// one that [`Admin`] sends, and the other way round. The requests are
/// observed on a mock server, so this checks what `Admin` really does.
#[tokio::test]
async fn webhook_operations_match_the_spec() {
    const ID: &str = "the-id";
    let spec = load_spec();
    let mut in_spec = BTreeSet::new();
    for (path, item) in spec["paths"].as_object().unwrap() {
        if !path.starts_with("/v2/webhook/") {
            continue;
        }
        for method in item.as_object().unwrap().keys() {
            in_spec.insert(format!("{} {path}", method.to_uppercase()));
        }
    }

    let server = wiremock::MockServer::start().await;
    wiremock::Mock::given(wiremock::matchers::any())
        .respond_with(wiremock::ResponseTemplate::new(204))
        .mount(&server)
        .await;
    let admin = Admin::new("id", ClientSecret::new("secret"))
        .with_timeout(std::time::Duration::from_secs(5))
        .with_base_url(&server.uri())
        .unwrap();
    let create =
        CreateSubscription::new("https://example.com", "t", Operation::Create, DataType::Tag);
    // Only the requests matter here; an empty 204 does not decode.
    let _ = admin.list().await;
    let _ = admin.create(&create).await;
    let _ = admin.get(ID).await;
    let _ = admin.update(ID, &UpdateSubscription::new("t")).await;
    let _ = admin.renew(ID).await;
    let _ = admin.delete(ID).await;
    let sent: BTreeSet<String> = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .map(|request| {
            let path = request.url.path().replace(ID, "{id}");
            format!("{} {path}", request.method)
        })
        .collect();

    assert_eq!(
        sent, in_spec,
        "the operations Admin sends (left) differ from the spec's /v2/webhook/* operations (right)"
    );
}

// --- Tests of the synthesizer itself ----------------------------------------

fn toy_schemas() -> Map<String, Value> {
    json!({
        "Color": {"type": "string", "enum": ["red", "green", "blue"]},
        "Size": {"type": "string", "enum": ["s", "m"]},
        "Inner": {
            "type": "object",
            "properties": {"size": {"$ref": "#/components/schemas/Size"}},
            "required": ["size"]
        },
        "Outer": {
            "type": "object",
            "properties": {
                "name": {"type": "string"},
                "count": {"type": "integer"},
                "ratio": {"type": "number"},
                "flag": {"type": "boolean"},
                "day": {"$ref": "#/components/schemas/ISODate"},
                "at": {"$ref": "#/components/schemas/UtcDateTime"},
                "local": {"$ref": "#/components/schemas/LocalizedDateTime"},
                "born": {"type": "string", "format": "date"},
                "color": {"anyOf": [{"$ref": "#/components/schemas/Color"}, {"type": "null"}]},
                "inner": {"$ref": "#/components/schemas/Inner"},
                "list": {"type": "array", "items": {"anyOf": [{"type": "number"}, {"type": "null"}]}},
                "note": {"anyOf": [{"type": "string"}, {"type": "null"}]}
            },
            "required": ["name", "inner", "list", "note"]
        },
        "ISODate": {"type": "string"},
        "UtcDateTime": {"type": "string"},
        "LocalizedDateTime": {"type": "string"}
    })
    .as_object()
    .unwrap()
    .clone()
}

#[test]
fn full_instance_has_every_property_non_null() {
    let schemas = toy_schemas();
    let synth = Synth { schemas: &schemas };
    let full = synth.instance(&schemas["Outer"], Mode::Full { variant: 0 });
    assert_eq!(
        full,
        json!({
            "name": "text",
            "count": 7,
            "ratio": 1.5,
            "flag": true,
            "day": DATE,
            "at": UTC_DATE_TIME,
            "local": LOCAL_DATE_TIME,
            "born": DATE,
            "color": "red",
            "inner": {"size": "s"},
            "list": [1.5],
            "note": "text"
        })
    );
}

#[test]
fn full_instances_cycle_through_every_enum_value() {
    let schemas = toy_schemas();
    let synth = Synth { schemas: &schemas };
    let outer = &schemas["Outer"];
    assert_eq!(synth.variants(outer), 3);
    let picks: Vec<(Value, Value)> = (0..3)
        .map(|variant| {
            let v = synth.instance(outer, Mode::Full { variant });
            (v["color"].clone(), v["inner"]["size"].clone())
        })
        .collect();
    assert_eq!(
        picks,
        [
            (json!("red"), json!("s")),
            (json!("green"), json!("m")),
            (json!("blue"), json!("s")),
        ]
    );
    assert_eq!(synth.variants(&schemas["Inner"]), 2);
    assert_eq!(synth.variants(&json!({"type": "integer"})), 1);
}

#[test]
fn minimal_instance_has_only_required_properties() {
    let schemas = toy_schemas();
    let synth = Synth { schemas: &schemas };
    let minimal = synth.instance(&schemas["Outer"], Mode::Minimal);
    assert_eq!(
        minimal,
        json!({"name": "text", "inner": {"size": "s"}, "list": [], "note": null})
    );
}

#[test]
#[should_panic(expected = "unsupported anyOf")]
fn unsupported_any_of_is_rejected() {
    let schemas = Map::new();
    let synth = Synth { schemas: &schemas };
    synth.instance(
        &json!({"anyOf": [{"type": "string"}, {"type": "integer"}]}),
        Mode::Minimal,
    );
}

#[test]
#[should_panic(expected = "unsupported string format")]
fn unsupported_format_is_rejected() {
    let schemas = Map::new();
    let synth = Synth { schemas: &schemas };
    synth.instance(&json!({"type": "string", "format": "uuid"}), Mode::Minimal);
}

#[test]
fn key_differences_report_added_and_dropped_keys() {
    let mut out = Vec::new();
    key_differences(
        &json!({"a": 1, "b": {"c": 2}, "l": [{"x": 1}]}),
        &json!({"a": 1, "b": {"d": 2}, "l": [{"x": 1, "y": 2}]}),
        "S",
        &mut out,
    );
    assert_eq!(
        out,
        [
            "S.b.d: the Rust type writes a key the spec does not have",
            "S.b.c: dropped when re-serializing",
            "S.l[0].y: the Rust type writes a key the spec does not have",
        ]
    );
}
