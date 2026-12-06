use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::OffsetDateTime;

/// Public object defining daily sleep. (Oura schema `PublicDailySleep`,
/// endpoint `daily_sleep`.)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct DailySleep {
    /// Unique identifier of the object.
    pub id: String,
    /// Contributors for the daily sleep score.
    pub contributors: SleepContributors,
    /// Day that the daily sleep belongs to.
    pub day: Date,
    /// Daily sleep score.
    pub score: Option<i64>,
    /// Timestamp of the daily sleep.
    pub timestamp: OffsetDateTime,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

/// Object defining sleep score contributors. (Oura schema
/// `PublicSleepContributors`.)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct SleepContributors {
    /// Contribution of deep sleep in range [1, 100].
    pub deep_sleep: Option<i64>,
    /// Contribution of sleep efficiency in range [1, 100].
    pub efficiency: Option<i64>,
    /// Contribution of sleep latency in range [1, 100].
    pub latency: Option<i64>,
    /// Contribution of REM sleep in range [1, 100].
    pub rem_sleep: Option<i64>,
    /// Contribution of sleep restfulness in range [1, 100].
    pub restfulness: Option<i64>,
    /// Contribution of sleep timing in range [1, 100].
    pub timing: Option<i64>,
    /// Contribution of total sleep in range [1, 100].
    pub total_sleep: Option<i64>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

impl_extra!(DailySleep, SleepContributors);
document!(DailySleep, "daily_sleep", day);
