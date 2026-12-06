use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::OffsetDateTime;
use crate::models::TimeSeries;

/// Object defining a daily activity that is a 24-hour period starting at
/// 4 a.m. (Oura schema `PublicDailyActivity`, endpoint `daily_activity`.)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct DailyActivity {
    /// Unique identifier of the object.
    pub id: String,
    /// Active calories expended in kilocalories.
    pub active_calories: i64,
    /// Average MET minutes.
    pub average_met_minutes: f64,
    /// 5-minute activity classification for the period where every character
    /// corresponds to: '0' = non wear '1' = rest '2' = inactive '3' = low
    /// activity '4' = medium activity '5' = high activity Example:
    /// "001233334555524001".
    pub class_5_min: Option<String>,
    /// Object containing activity score contributors.
    pub contributors: ActivityContributors,
    /// Day that the daily activity belong to.
    pub day: Date,
    /// Equivalent walking distance of energe expenditure in meters.
    pub equivalent_walking_distance: i64,
    /// The total METs of each minute classified as high activity.
    pub high_activity_met_minutes: i64,
    /// The total time in seconds of each minute classified as high activity.
    pub high_activity_time: i64,
    /// Number of inactivity alerts received.
    pub inactivity_alerts: i64,
    /// The total METs of each minute classified as low activity.
    pub low_activity_met_minutes: i64,
    /// The total time in seconds of each minute classified as low activity.
    pub low_activity_time: i64,
    /// The total METs of each minute classified as medium activity.
    pub medium_activity_met_minutes: i64,
    /// The total time in seconds of each minute classified as medium activity.
    pub medium_activity_time: i64,
    /// Sample containing METs.
    pub met: TimeSeries,
    /// Meters remaining to target.
    pub meters_to_target: i64,
    /// Ring non-wear time in seconds.
    pub non_wear_time: i64,
    /// Resting time in seconds.
    pub resting_time: i64,
    /// Activity score in range [1, 100].
    pub score: Option<i64>,
    /// Sedentary MET minutes.
    pub sedentary_met_minutes: i64,
    /// Sedentary time in seconds.
    pub sedentary_time: i64,
    /// Total number of steps taken.
    pub steps: i64,
    /// Daily activity target in kilocalories.
    pub target_calories: i64,
    /// Daily activity target in meters.
    pub target_meters: i64,
    /// Timestamp of the daily activity.
    pub timestamp: OffsetDateTime,
    /// Total calories expended in kilocalories.
    pub total_calories: i64,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

/// Object defining activity score contributors. (Oura schema
/// `PublicActivityContributors`.)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ActivityContributors {
    /// Contribution of meeting previous 7-day daily activity targets in range
    /// [1, 100].
    pub meet_daily_targets: Option<i64>,
    /// Contribution of previous 24-hour inactivity alerts in range [1, 100].
    pub move_every_hour: Option<i64>,
    /// Contribution of previous 7-day recovery time in range [1, 100].
    pub recovery_time: Option<i64>,
    /// Contribution of previous 24-hour activity in range [1, 100].
    pub stay_active: Option<i64>,
    /// Contribution of previous 7-day exercise frequency in range [1, 100].
    pub training_frequency: Option<i64>,
    /// Contribution of previous 7-day exercise volume in range [1, 100].
    pub training_volume: Option<i64>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

impl_extra!(DailyActivity, ActivityContributors);
document!(DailyActivity, "daily_activity", day);
