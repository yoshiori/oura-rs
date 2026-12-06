use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Heart rate sample. (Oura schema `PublicHeartRateRow`, endpoint
/// `heartrate`.)
///
/// Oura also sends `producer_timestamp`, which spec 1.43 does not list (the
/// sandbox sends it as `null`, 2026-12-05; production sends it too,
/// 2026-12-06). It is not a field here: read it from
/// [`extra()`](Self::extra) as `extra().get("producer_timestamp")`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct HeartRate {
    /// Timestamp of the discrete sample.
    pub timestamp: Timestamp,
    /// Timestamp of the discrete sample as unix time in milliseconds.
    ///
    /// The spec (1.43) marks this field as required, but Oura omits it: the
    /// sandbox (2026-12-05) and production, where none of one account's
    /// 241,059 samples had it (2026-12-06). Use
    /// [`timestamp`](Self::timestamp).
    pub timestamp_unix: Option<i64>,
    /// Heart rate as beats per minute.
    pub bpm: i64,
    /// Source of the sample.
    pub source: HeartRateSource,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

string_enum! {
    /// Possible heart rate sources. (Oura schema `PublicHeartRateSource`.)
    pub enum HeartRateSource {
        /// `awake`
        Awake = "awake",
        /// `workout`
        Workout = "workout",
        /// `rest`
        Rest = "rest",
        /// `sleep`
        Sleep = "sleep",
        /// `live`
        Live = "live",
        /// `session`
        Session = "session",
    }
}

impl_extra!(HeartRate);
sample!(HeartRate, "heartrate");
