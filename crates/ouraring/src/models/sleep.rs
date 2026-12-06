use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::OffsetDateTime;
use crate::models::{ReadinessContributors, TimeSeries};

/// One sleep period with its details. (Oura schema
/// `PublicModifiedSleepModel`, endpoint `sleep`.)
///
/// A day can have several periods, such as a night's sleep and a nap; the
/// daily score is in [`DailySleep`](crate::models::DailySleep).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Sleep {
    /// Unique identifier of the object.
    pub id: String,
    /// Average breathing rate during sleep as breaths/minute.
    pub average_breath: Option<f64>,
    /// Average heart rate during sleep as beats/minute. NOTE: this is the
    /// average calculated by ecore (based on 30-second samples) which is
    /// different from what is shown in the app. The app shows the average of
    /// aggregated 5-minute heart rate samples.
    pub average_heart_rate: Option<f64>,
    /// Average heart rate variability during sleep.
    pub average_hrv: Option<i64>,
    /// Duration spent awake in seconds.
    pub awake_time: Option<i64>,
    /// Bedtime end of the sleep.
    pub bedtime_end: OffsetDateTime,
    /// Bedtime start of the sleep.
    pub bedtime_start: OffsetDateTime,
    /// Day that the sleep belongs to.
    pub day: Date,
    /// Duration spent in deep sleep in seconds.
    pub deep_sleep_duration: Option<i64>,
    /// Sleep efficiency rating in range [1, 100].
    pub efficiency: Option<i64>,
    /// Object containing heart rate samples.
    pub heart_rate: Option<TimeSeries>,
    /// Object containing heart rate variability samples.
    pub hrv: Option<TimeSeries>,
    /// Sleep latency in seconds. This is the time it took for the user to
    /// fall asleep after going to bed.
    pub latency: Option<i64>,
    /// Duration spent in light sleep in seconds.
    pub light_sleep_duration: Option<i64>,
    /// Flag indicating if a low battery alert occurred.
    pub low_battery_alert: bool,
    /// Lowest heart rate during sleep. NOTE: this is the value calculated by
    /// ecore (based on 30-second samples) which is different from what is
    /// shown in the app. The app shows the minimum of aggregated 5-minute
    /// heart rate samples.
    pub lowest_heart_rate: Option<i64>,
    /// 30-second movement classification for the period where every
    /// character corresponds to: '1' = no motion, '2' = restless, '3' =
    /// tossing and turning '4' = active Example: "1143222134".
    pub movement_30_sec: Option<String>,
    /// ECore sleep period identifier.
    pub period: i64,
    /// Object containing the readiness details.
    pub readiness: Option<SleepReadiness>,
    /// Effect on readiness score caused by this sleep period.
    pub readiness_score_delta: Option<i64>,
    /// Duration spent in REM sleep in seconds.
    pub rem_sleep_duration: Option<i64>,
    /// Number of restless periods during sleep.
    pub restless_periods: Option<i64>,
    /// Version of the sleep algorithm used to calculate the sleep data.
    pub sleep_algorithm_version: Option<SleepAlgorithmVersion>,
    /// The reason for the creation or update of the latest version of this
    /// sleep.
    pub sleep_analysis_reason: Option<SleepAnalysisReason>,
    /// 30-second sleep phase classification for the period where every
    /// character corresponds to: '1' = deep sleep, '2' = light sleep, '3' =
    /// REM sleep '4' = awake. Example: "444423323441114".
    pub sleep_phase_30_sec: Option<String>,
    /// 5-minute sleep phase classification for the period where every
    /// character corresponds to: '1' = deep sleep, '2' = light sleep, '3' =
    /// REM sleep '4' = awake. Example: "444423323441114".
    pub sleep_phase_5_min: Option<String>,
    /// Effect on sleep score caused by this sleep period.
    pub sleep_score_delta: Option<i64>,
    /// Duration spent in bed in seconds.
    pub time_in_bed: i64,
    /// Total sleep duration in seconds.
    pub total_sleep_duration: Option<i64>,
    /// Type of the sleep period.
    pub r#type: Option<SleepType>,
    /// Encrypted identifier of the ring that produced this sleep data.
    /// Deprecated, returns null.
    pub ring_id: Option<String>,
    /// 5-minute sleep phase classification for the period aligned with what
    /// is shown in the app where every character corresponds to: '1' = deep
    /// sleep, '2' = light sleep, '3' = REM sleep '4' = awake. Example:
    /// "444423323441114". NOTE: This field will be removed in the future
    /// after a transition period.
    pub app_sleep_phase_5_min: Option<String>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

/// Object defining readiness, as part of a [`Sleep`] period. (Oura schema
/// `PublicReadiness`.)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct SleepReadiness {
    /// Contributors of the readiness score.
    pub contributors: ReadinessContributors,
    /// Readiness score in range [1, 100].
    pub score: Option<i64>,
    /// Temperature deviation in degrees Celsius.
    pub temperature_deviation: Option<f64>,
    /// Temperature trend deviation in degrees Celsius.
    pub temperature_trend_deviation: Option<f64>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

string_enum! {
    /// Oura Sleep Staging Algorithms. v1 = original aka legacy aka OSSA 1.0,
    /// v2 = latest sleep algorithm. (Oura schema
    /// `PublicSleepAlgorithmVersion`.)
    pub enum SleepAlgorithmVersion {
        /// `v1`
        V1 = "v1",
        /// `v2`
        V2 = "v2",
    }
}

string_enum! {
    /// Possible sleep analysis reasons. (Oura schema
    /// `PublicSleepAnalysisReason`.)
    pub enum SleepAnalysisReason {
        /// `foreground_sleep_analysis`
        ForegroundSleepAnalysis = "foreground_sleep_analysis",
        /// `bedtime_edit`
        BedtimeEdit = "bedtime_edit",
        /// `background_sleep_analysis`
        BackgroundSleepAnalysis = "background_sleep_analysis",
        /// `background_created_foreground_updated`
        BackgroundCreatedForegroundUpdated = "background_created_foreground_updated",
    }
}

string_enum! {
    /// Possible sleep period types. (Oura schema `PublicSleepType`.)
    pub enum SleepType {
        /// Deleted sleep by user.
        Deleted = "deleted",
        /// User confirmed sleep / nap, min 15 minutes, max 3 hours,
        /// contributes to daily scores.
        Sleep = "sleep",
        /// Sleep that is long enough (>3h) to automatically contribute to
        /// daily scores.
        LongSleep = "long_sleep",
        /// User confirmed sleep / nap, min 15 minutes, ended after sleep day
        /// change (6 pm), contributes to next days daily scores.
        LateNap = "late_nap",
        /// Falsely detected sleep / nap, rejected in confirm prompt by user.
        Rest = "rest",
    }
}

impl_extra!(Sleep, SleepReadiness);
document!(Sleep, "sleep", day);
