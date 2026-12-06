use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::OffsetDateTime;

/// Public model for Workout. (Oura schema `PublicWorkout`, endpoint
/// `workout`.)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Workout {
    /// Unique identifier of the object.
    pub id: String,
    /// Type of the workout activity.
    pub activity: String,
    /// Energy burned in kilocalories during the workout.
    pub calories: Option<f64>,
    /// Day when the workout occurred.
    pub day: Date,
    /// Distance traveled in meters during the workout.
    pub distance: Option<f64>,
    /// Timestamp indicating when the workout ended.
    pub end_datetime: OffsetDateTime,
    /// Intensity of the workout.
    pub intensity: WorkoutIntensity,
    /// User-defined label for the workout.
    pub label: Option<String>,
    /// Possible workout sources.
    pub source: WorkoutSource,
    /// Timestamp indicating when the workout started.
    pub start_datetime: OffsetDateTime,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

string_enum! {
    /// Possible workout intensities. (Oura schema `PublicWorkoutIntensity`.)
    pub enum WorkoutIntensity {
        /// `easy`
        Easy = "easy",
        /// `moderate`
        Moderate = "moderate",
        /// `hard`
        Hard = "hard",
    }
}

string_enum! {
    /// Possible workout sources. (Oura schema `PublicWorkoutSource`.)
    pub enum WorkoutSource {
        /// `manual`
        Manual = "manual",
        /// `autodetected`
        Autodetected = "autodetected",
        /// `confirmed`
        Confirmed = "confirmed",
        /// `workout_heart_rate`
        WorkoutHeartRate = "workout_heart_rate",
        /// `live_third_party_heart_rate`
        LiveThirdPartyHeartRate = "live_third_party_heart_rate",
        /// `live_oura_heart_rate`
        LiveOuraHeartRate = "live_oura_heart_rate",
    }
}

impl_extra!(Workout);
document!(Workout, "workout", day);
