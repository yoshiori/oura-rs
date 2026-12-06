use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::OffsetDateTime;

/// Public object defining daily readiness. (Oura schema
/// `PublicDailyReadiness`, endpoint `daily_readiness`.)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct DailyReadiness {
    /// Unique identifier of the object.
    pub id: String,
    /// Contributors of the daily readiness score.
    pub contributors: ReadinessContributors,
    /// Day that the daily readiness belongs to.
    pub day: Date,
    /// Daily readiness score.
    pub score: Option<i64>,
    /// Temperature deviation in degrees Celsius.
    pub temperature_deviation: Option<f64>,
    /// Temperature trend deviation in degrees Celsius.
    pub temperature_trend_deviation: Option<f64>,
    /// Timestamp of the daily readiness.
    pub timestamp: OffsetDateTime,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

/// Object defining readiness score contributors. (Oura schema
/// `PublicReadinessContributors`.)
///
/// Also used by [`SleepReadiness`](crate::models::SleepReadiness).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ReadinessContributors {
    /// Contribution of cumulative activity balance in range [1, 100].
    pub activity_balance: Option<i64>,
    /// Contribution of body temperature in range [1, 100].
    pub body_temperature: Option<i64>,
    /// Contribution of heart rate variability balance in range [1, 100].
    pub hrv_balance: Option<i64>,
    /// Contribution of previous day's activity in range [1, 100].
    pub previous_day_activity: Option<i64>,
    /// Contribution of previous night's sleep in range [1, 100].
    pub previous_night: Option<i64>,
    /// Contribution of recovery index in range [1, 100].
    pub recovery_index: Option<i64>,
    /// Contribution of resting heart rate in range [1, 100].
    pub resting_heart_rate: Option<i64>,
    /// Contribution of sleep balance in range [1, 100].
    pub sleep_balance: Option<i64>,
    /// Contribution of sleep regularity in range [1, 100].
    pub sleep_regularity: Option<i64>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

impl_extra!(DailyReadiness, ReadinessContributors);
document!(DailyReadiness, "daily_readiness", day);
