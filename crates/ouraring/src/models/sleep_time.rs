use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Suggested bedtime for the user. (Oura schema `PublicSleepTime`, endpoint
/// `sleep_time`.)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct SleepTime {
    /// Unique identifier of the object.
    pub id: String,
    /// Corresponding day for the sleep time.
    pub day: Date,
    /// Optimal bedtime.
    pub optimal_bedtime: Option<SleepTimeWindow>,
    /// Recommended action for bedtime.
    pub recommendation: Option<SleepTimeRecommendation>,
    /// Sleep time status; used to inform sleep time recommendation.
    pub status: Option<SleepTimeStatus>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

/// Object defining sleep time window. (Oura schema `PublicSleepTimeWindow`.)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct SleepTimeWindow {
    /// Timezone offset in second from GMT of the day
    pub day_tz: i64,
    /// End offset from midnight in second
    pub end_offset: i64,
    /// Start offset from midnight in second
    pub start_offset: i64,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

string_enum! {
    /// Possible public SleepTime recommendation. (Oura schema
    /// `PublicSleepTimeRecommendation`.)
    pub enum SleepTimeRecommendation {
        /// `improve_efficiency`
        ImproveEfficiency = "improve_efficiency",
        /// `earlier_bedtime`
        EarlierBedtime = "earlier_bedtime",
        /// `later_bedtime`
        LaterBedtime = "later_bedtime",
        /// `earlier_wake_up_time`
        EarlierWakeUpTime = "earlier_wake_up_time",
        /// `later_wake_up_time`
        LaterWakeUpTime = "later_wake_up_time",
        /// `follow_optimal_bedtime`
        FollowOptimalBedtime = "follow_optimal_bedtime",
    }
}

string_enum! {
    /// Possible public SleepTime status. (Oura schema `PublicSleepTimeStatus`.)
    pub enum SleepTimeStatus {
        /// `not_enough_nights`
        NotEnoughNights = "not_enough_nights",
        /// `not_enough_recent_nights`
        NotEnoughRecentNights = "not_enough_recent_nights",
        /// `bad_sleep_quality`
        BadSleepQuality = "bad_sleep_quality",
        /// `only_recommended_found`
        OnlyRecommendedFound = "only_recommended_found",
        /// `optimal_found`
        OptimalFound = "optimal_found",
    }
}

impl_extra!(SleepTime, SleepTimeWindow);
document!(SleepTime, "sleep_time", day);
