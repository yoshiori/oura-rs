//! Parses recorded and hand-written responses into the models.
//! See `tests/fixtures/README.md` for where each file comes from.

mod model_walk;

use std::collections::BTreeSet;
use std::path::PathBuf;

use ouraring::models::*;
use serde::Deserialize;
use serde_json::{Value, json};

use model_walk::Model;

#[derive(Deserialize)]
struct List<T> {
    data: Vec<T>,
}

fn list<T: serde::de::DeserializeOwned>(json: &str) -> Vec<T> {
    serde_json::from_str::<List<T>>(json).unwrap().data
}

fn sandbox_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sandbox")
}

/// Parses `sandbox/<name>_list.json` and returns its rows plus everything
/// they contained that the models do not know, as `<name>.<path>: ...`
/// messages with row indexes removed (so each deviation appears once).
fn sandbox_list<T: Model>(name: &str) -> (Vec<T>, BTreeSet<String>) {
    let path = sandbox_dir().join(format!("{name}_list.json"));
    let json = std::fs::read_to_string(&path).unwrap();
    let rows: Vec<T> =
        match serde_path_to_error::deserialize(&mut serde_json::Deserializer::from_str(&json)) {
            Ok(List { data }) => data,
            Err(e) => panic!(
                "{}: does not parse at `{}`: {}",
                path.display(),
                e.path(),
                e.inner()
            ),
        };
    let mut unknowns = Vec::new();
    for row in &rows {
        row.unknowns(name, &mut unknowns);
    }
    (rows, unknowns.into_iter().collect())
}

/// The sandbox list fixtures whose rows match the spec exactly.
fn assert_matches_spec<T: Model>(name: &str, problems: &mut Vec<String>) {
    let (rows, unknowns) = sandbox_list::<T>(name);
    if rows.is_empty() {
        problems.push(format!("{name}: the fixture has no rows"));
    }
    problems.extend(unknowns);
}

#[test]
fn every_sandbox_list_parses_completely() {
    let mut problems = Vec::new();
    assert_matches_spec::<DailyActivity>("daily_activity", &mut problems);
    assert_matches_spec::<DailyCardiovascularAge>("daily_cardiovascular_age", &mut problems);
    assert_matches_spec::<DailyReadiness>("daily_readiness", &mut problems);
    assert_matches_spec::<DailyResilience>("daily_resilience", &mut problems);
    assert_matches_spec::<DailySleep>("daily_sleep", &mut problems);
    assert_matches_spec::<DailySpo2>("daily_spo2", &mut problems);
    assert_matches_spec::<DailyStress>("daily_stress", &mut problems);
    assert_matches_spec::<EnhancedTag>("enhanced_tag", &mut problems);
    assert_matches_spec::<RestModePeriod>("rest_mode_period", &mut problems);
    assert_matches_spec::<RingConfiguration>("ring_configuration", &mut problems);
    assert_matches_spec::<Session>("session", &mut problems);
    assert_matches_spec::<Sleep>("sleep", &mut problems);
    assert_matches_spec::<SleepTime>("sleep_time", &mut problems);
    assert_matches_spec::<Tag>("tag", &mut problems);
    assert_matches_spec::<Vo2Max>("vO2_max", &mut problems);
    assert_matches_spec::<Workout>("workout", &mut problems);
    assert!(problems.is_empty(), "\n{}\n", problems.join("\n"));
}

/// Both datetime series deviate from spec 1.43 in the same way (see the
/// fixtures README): `timestamp_unix` is missing and `producer_timestamp`
/// is added. Any other unknown content is a new deviation.
#[test]
fn sandbox_series_lists_parse_with_known_deviations() {
    let expected = |name: &str| {
        BTreeSet::from([format!(
            "{name}.producer_timestamp: not a field of the Rust type (it landed in extra())"
        )])
    };
    let (heart_rates, unknowns) = sandbox_list::<HeartRate>("heartrate");
    assert_eq!(unknowns, expected("heartrate"));
    assert!(heart_rates.iter().all(|r| r.timestamp_unix.is_none()));

    let (levels, unknowns) = sandbox_list::<RingBatteryLevel>("ring_battery_level");
    assert_eq!(unknowns, expected("ring_battery_level"));
    assert!(!levels.is_empty());
    assert!(levels.iter().all(|r| r.timestamp_unix.is_none()));
    assert_eq!(levels[0].level, 95);
    assert_eq!(levels[0].charging, Some(true));
    assert_eq!(
        levels[0].timestamp,
        "2026-11-01T00:00:00Z".parse::<jiff::Timestamp>().unwrap()
    );
}

#[test]
fn every_sandbox_fixture_is_covered() {
    let covered: BTreeSet<&str> = [
        "daily_activity_list.json",
        "daily_cardiovascular_age_list.json",
        "daily_readiness_list.json",
        "daily_resilience_list.json",
        "daily_sleep_list.json",
        "daily_sleep_document.json",
        "daily_spo2_list.json",
        "daily_stress_list.json",
        "enhanced_tag_list.json",
        "heartrate_list.json",
        "rest_mode_period_list.json",
        "ring_battery_level_list.json",
        "ring_configuration_list.json",
        "session_list.json",
        "sleep_list.json",
        "sleep_time_list.json",
        "tag_list.json",
        "vO2_max_list.json",
        "workout_list.json",
    ]
    .into();
    let on_disk: BTreeSet<String> = std::fs::read_dir(sandbox_dir())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    let on_disk: BTreeSet<&str> = on_disk.iter().map(String::as_str).collect();
    assert_eq!(on_disk, covered, "a fixture is not parsed by any test");
    for endpoint in ouraring::ENDPOINTS {
        if endpoint.name != "personal_info" {
            assert!(
                covered.contains(format!("{}_list.json", endpoint.name).as_str()),
                "no sandbox fixture for {}",
                endpoint.name
            );
        }
    }
}

#[test]
fn sandbox_values_land_in_the_right_fields() {
    let (activity, _) = sandbox_list::<DailyActivity>("daily_activity");
    assert_eq!(activity[0].steps, 20000);
    assert_eq!(activity[0].met.interval, 60.0);
    assert_eq!(activity[0].met.items[0], Some(54.0));
    assert_eq!(activity[0].contributors.stay_active, Some(99));

    let (resilience, _) = sandbox_list::<DailyResilience>("daily_resilience");
    assert_eq!(resilience[0].level, ResilienceLevel::Solid);
    assert_eq!(resilience[0].contributors.sleep_recovery, 90.0);

    let (sleep, _) = sandbox_list::<Sleep>("sleep");
    assert_eq!(sleep[0].r#type, Some(SleepType::LateNap));
    let readiness = sleep[0].readiness.as_ref().unwrap();
    // The sandbox omits this optional contributor inside `sleep.readiness`.
    assert_eq!(readiness.contributors.sleep_regularity, None);
    assert_eq!(readiness.contributors.hrv_balance, Some(90));

    let (rings, _) = sandbox_list::<RingConfiguration>("ring_configuration");
    assert_eq!(rings[0].hardware_type, Some(RingHardwareType::Gen3));
    assert_eq!(rings[0].color, Some(RingColor::GlossyBlack));

    let (sessions, _) = sandbox_list::<Session>("session");
    assert_eq!(sessions[0].r#type, SessionType::Meditation);

    let (periods, _) = sandbox_list::<RestModePeriod>("rest_mode_period");
    assert_eq!(
        periods[0].episodes[0].tags,
        ["generic_excited", "generic_happy"]
    );
    assert_eq!(
        periods[0].episodes[0].timestamp.to_string(),
        "2021-01-01T02:00:00+02:00"
    );

    let (tags, _) = sandbox_list::<Tag>("tag");
    assert_eq!(tags[0].text.as_deref(), Some("I work at Oura"));

    let (workouts, _) = sandbox_list::<Workout>("workout");
    assert_eq!(workouts[0].source, WorkoutSource::Manual);
    assert_eq!(workouts[0].calories, Some(1000.0));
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
    // Users can still match `Unknown` and read the value.
    match &sample.source {
        HeartRateSource::Unknown(value) => assert_eq!(value.as_str(), "meditation"),
        other => panic!("{other:?} is not Unknown"),
    }
    assert_eq!(sample.source, HeartRateSource::from("meditation"));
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
