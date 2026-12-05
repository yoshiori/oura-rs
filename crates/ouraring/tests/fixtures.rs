//! Parses recorded and hand-written responses into the models.
//! See `tests/fixtures/README.md` for where each file comes from.

use ouraring::models::{DailySleep, HeartRate, HeartRateSource};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
struct List<T> {
    data: Vec<T>,
}

fn list<T: serde::de::DeserializeOwned>(json: &str) -> Vec<T> {
    serde_json::from_str::<List<T>>(json).unwrap().data
}

fn assert_known_source(source: &HeartRateSource) {
    assert!(
        !matches!(source, HeartRateSource::Unknown(_)),
        "unknown source {source}"
    );
}

#[test]
fn sandbox_daily_sleep_list_parses_completely() {
    let days: Vec<DailySleep> = list(include_str!("fixtures/sandbox/daily_sleep_list.json"));
    assert_eq!(days.len(), 2);
    for day in &days {
        assert!(day.extra().is_empty(), "{:?}", day.extra());
        assert!(day.contributors.extra().is_empty());
    }
    let first = &days[0];
    assert_eq!(first.id, "daily_sleep-1-2026-11-1");
    assert_eq!(first.day, jiff::civil::date(2026, 11, 1));
    assert_eq!(first.score, Some(73));
    assert_eq!(first.contributors.deep_sleep, Some(90));
    assert_eq!(first.timestamp.to_string(), "2026-11-01T00:00:00+00:00");
}

#[test]
fn sandbox_daily_sleep_document_parses_completely() {
    let day: DailySleep =
        serde_json::from_str(include_str!("fixtures/sandbox/daily_sleep_document.json")).unwrap();
    assert!(day.extra().is_empty());
    assert!(day.contributors.extra().is_empty());
    assert_eq!(day.id, "daily_sleep-1-2026-11-1");
}

#[test]
fn sandbox_heartrate_list_parses_with_known_deviations() {
    let samples: Vec<HeartRate> = list(include_str!("fixtures/sandbox/heartrate_list.json"));
    assert!(!samples.is_empty());
    for sample in &samples {
        assert_known_source(&sample.source);
        // The sandbox omits `timestamp_unix` and adds `producer_timestamp`
        // (see the fixtures README). Anything else unknown is a new deviation.
        assert_eq!(sample.timestamp_unix, None);
        let extra: Vec<&String> = sample.extra().keys().collect();
        assert_eq!(extra, ["producer_timestamp"]);
    }
    assert_eq!(
        samples[0].timestamp,
        "2026-11-01T00:00:00Z".parse::<jiff::Timestamp>().unwrap()
    );
}

#[test]
fn spec_heartrate_parses_completely() {
    let samples: Vec<HeartRate> = list(include_str!("fixtures/heartrate_spec.json"));
    assert_eq!(samples.len(), 6);
    for sample in &samples {
        assert!(sample.extra().is_empty(), "{:?}", sample.extra());
        assert_known_source(&sample.source);
        assert_eq!(
            sample.timestamp_unix,
            Some(sample.timestamp.as_millisecond())
        );
    }
}

#[test]
fn unknown_fields_and_enum_values_survive_a_round_trip() {
    let input = json!({
        "timestamp": "2026-11-01T00:00:00Z",
        "timestamp_unix": 1793491200000_i64,
        "bpm": 61,
        "source": "meditation",
        "future_field": {"nested": [1, 2]}
    });
    let sample: HeartRate = serde_json::from_value(input.clone()).unwrap();
    assert_eq!(sample.source, HeartRateSource::Unknown("meditation".into()));
    assert_eq!(
        sample.extra().get("future_field"),
        Some(&json!({"nested": [1, 2]}))
    );
    assert_eq!(serde_json::to_value(&sample).unwrap(), input);
}

#[test]
fn unknown_fields_survive_in_nested_structs() {
    let mut input: Value =
        serde_json::from_str(include_str!("fixtures/sandbox/daily_sleep_document.json")).unwrap();
    input["new_top_level"] = json!("x");
    input["contributors"]["new_contributor"] = json!(42);
    let day: DailySleep = serde_json::from_value(input.clone()).unwrap();
    assert_eq!(day.extra().get("new_top_level"), Some(&json!("x")));
    assert_eq!(
        day.contributors.extra().get("new_contributor"),
        Some(&json!(42))
    );

    let output = serde_json::to_value(&day).unwrap();
    assert_eq!(output["new_top_level"], json!("x"));
    assert_eq!(output["contributors"]["new_contributor"], json!(42));
    // Timestamps are re-serialized in an equivalent, normalized form.
    assert_eq!(output["timestamp"], json!("2026-11-01T00:00:00+00:00"));
}

#[test]
fn null_and_absent_optionals_both_become_null() {
    let mut input: Value =
        serde_json::from_str(include_str!("fixtures/sandbox/daily_sleep_document.json")).unwrap();
    input["score"] = Value::Null;
    input["contributors"]
        .as_object_mut()
        .unwrap()
        .remove("timing");
    let day: DailySleep = serde_json::from_value(input).unwrap();
    assert_eq!(day.score, None);
    assert_eq!(day.contributors.timing, None);
    let output = serde_json::to_value(&day).unwrap();
    assert_eq!(output["score"], Value::Null);
    assert_eq!(output["contributors"]["timing"], Value::Null);
}
