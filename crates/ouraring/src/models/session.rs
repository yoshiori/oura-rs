use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::OffsetDateTime;
use crate::models::TimeSeries;

/// Public model defining a recorded Session (called a Moment in the Oura
/// app). (Oura schema `PublicSession`, endpoint `session`.)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Session {
    /// Unique identifier of the object.
    pub id: String,
    /// The date when the session occurred.
    pub day: Date,
    /// Timestamp indicating when the Moment ended.
    pub end_datetime: OffsetDateTime,
    /// Recorded heart rate samples during the Moment.
    pub heart_rate: Option<TimeSeries>,
    /// Recorded heart rate variability samples during the Moment.
    pub heart_rate_variability: Option<TimeSeries>,
    /// User-selected mood for the Moment.
    pub mood: Option<SessionMood>,
    /// Recorded motion count samples during the Moment.
    pub motion_count: Option<TimeSeries>,
    /// Timestamp indicating when the Moment started.
    pub start_datetime: OffsetDateTime,
    /// Type of the Moment.
    pub r#type: SessionType,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

string_enum! {
    /// Possible Moment types. (Oura schema `PublicMomentType`.)
    pub enum SessionType {
        /// `breathing`
        Breathing = "breathing",
        /// `meditation`
        Meditation = "meditation",
        /// `nap`
        Nap = "nap",
        /// `relaxation`
        Relaxation = "relaxation",
        /// `rest`
        Rest = "rest",
        /// `body_status`
        BodyStatus = "body_status",
    }
}

string_enum! {
    /// Possible Moment moods. (Oura schema `PublicMomentMood`.)
    pub enum SessionMood {
        /// `bad`
        Bad = "bad",
        /// `worse`
        Worse = "worse",
        /// `same`
        Same = "same",
        /// `good`
        Good = "good",
        /// `great`
        Great = "great",
    }
}

impl_extra!(Session);
document!(Session, "session", day);
