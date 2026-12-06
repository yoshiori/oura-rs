use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Daily Cardiovascular Age. (Oura schema `PublicDailyCardiovascularAge`,
/// endpoint `daily_cardiovascular_age`.)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct DailyCardiovascularAge {
    /// Unique identifier of the object.
    pub id: String,
    /// Day that the prediction belongs to.
    pub day: Date,
    /// Pulse wave velocity (m/s), derived from vascular age, with possible
    /// offset added.
    pub pulse_wave_velocity: Option<f64>,
    /// Predicted vascular age in range [18, 100].
    pub vascular_age: Option<i64>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

impl_extra!(DailyCardiovascularAge);
document!(DailyCardiovascularAge, "daily_cardiovascular_age", day);
