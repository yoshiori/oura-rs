use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Daily resilience. (Oura schema `DailyResilienceModel`, endpoint
/// `daily_resilience`.)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct DailyResilience {
    /// Unique identifier of the object.
    pub id: String,
    /// Day when the resilience record was recorded.
    pub day: Date,
    /// Contributors to the resilience score.
    pub contributors: ResilienceContributors,
    /// Resilience level.
    pub level: ResilienceLevel,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

/// Contributors to the resilience score. (Oura schema
/// `ResilienceContributors`.)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ResilienceContributors {
    /// Sleep recovery contributor to the resilience score. Range: [0, 100]
    pub sleep_recovery: f64,
    /// Daytime recovery contributor to the resilience score. Range: [0, 100]
    pub daytime_recovery: f64,
    /// Stress contributor to the resilience score. Range: [0, 100]
    pub stress: f64,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

string_enum! {
    /// Possible long term resilience level values. (Oura schema
    /// `LongTermResilienceLevel`.)
    pub enum ResilienceLevel {
        /// `limited`
        Limited = "limited",
        /// `adequate`
        Adequate = "adequate",
        /// `solid`
        Solid = "solid",
        /// `strong`
        Strong = "strong",
        /// `exceptional`
        Exceptional = "exceptional",
    }
}

impl_extra!(DailyResilience, ResilienceContributors);
document!(DailyResilience, "daily_resilience", day);
