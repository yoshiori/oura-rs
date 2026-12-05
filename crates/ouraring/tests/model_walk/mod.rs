//! Lists what a parsed model did not recognize: keys kept in `extra()` and
//! enum values kept in `Unknown`, recursively. Shared by `fixtures.rs` and
//! `spec_conformance.rs`.

use std::fmt::Debug;

use ouraring::models::*;
use ouraring::webhook::{DataType, Operation, Subscription};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

/// A response model whose unrecognized content can be listed.
pub trait Model: Serialize + DeserializeOwned + PartialEq + Debug {
    /// Appends one message per unknown field or enum value, prefixed with
    /// the JSON path starting at `at`.
    fn unknowns(&self, at: &str, out: &mut Vec<String>);
}

impl<T: Model> Model for Option<T> {
    fn unknowns(&self, at: &str, out: &mut Vec<String>) {
        if let Some(value) = self {
            value.unknowns(at, out);
        }
    }
}

impl<T: Model> Model for Vec<T> {
    fn unknowns(&self, at: &str, out: &mut Vec<String>) {
        for (i, value) in self.iter().enumerate() {
            value.unknowns(&format!("{at}[{i}]"), out);
        }
    }
}

fn extra_keys(extra: &Map<String, Value>, at: &str, out: &mut Vec<String>) {
    for key in extra.keys() {
        out.push(format!(
            "{at}.{key}: not a field of the Rust type (it landed in extra())"
        ));
    }
}

/// `Model` for structs: their `extra()` plus the listed fields that hold
/// structs or enums.
macro_rules! struct_model {
    ($($ty:ty { $($field:ident),* })*) => {
        $(
            impl Model for $ty {
                fn unknowns(&self, at: &str, out: &mut Vec<String>) {
                    extra_keys(self.extra(), at, out);
                    $(
                        let field = stringify!($field).trim_start_matches("r#");
                        self.$field.unknowns(&format!("{at}.{field}"), out);
                    )*
                }
            }
        )*
    };
}

/// `Model` for string enums: a value in `Unknown` is reported.
macro_rules! enum_model {
    ($($ty:ident),* $(,)?) => {
        $(
            impl Model for $ty {
                fn unknowns(&self, at: &str, out: &mut Vec<String>) {
                    if let $ty::Unknown(value) = self {
                        out.push(format!(
                            "{at}: enum value {:?} has no variant (it landed in Unknown)",
                            value.as_str()
                        ));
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
    Subscription { event_type, data_type }
}

enum_model!(
    DataType,
    Operation,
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
