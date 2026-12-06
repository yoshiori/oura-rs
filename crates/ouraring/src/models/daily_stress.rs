use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Daily stress. (Oura schema `PublicDailyStress`, endpoint `daily_stress`.)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct DailyStress {
    /// Unique identifier of the object.
    pub id: String,
    /// Day that the daily stress belongs to.
    pub day: Date,
    /// Stress summary of full day.
    pub day_summary: Option<DailyStressSummary>,
    /// Time spent in a high recovery zone (bottom quartile data) in seconds.
    pub recovery_high: Option<i64>,
    /// Time spent in a high stress zone (top quartile of data) in seconds.
    pub stress_high: Option<i64>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

string_enum! {
    /// Possible public daily stress summary types. (Oura schema
    /// `PublicDailyStressSummary`.)
    pub enum DailyStressSummary {
        /// `restored`
        Restored = "restored",
        /// `normal`
        Normal = "normal",
        /// `stressful`
        Stressful = "stressful",
    }
}

impl_extra!(DailyStress);
document!(DailyStress, "daily_stress", day);
