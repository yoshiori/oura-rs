use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::OffsetDateTime;

/// Rest mode episode information. (Oura schema `PublicRestModePeriod`,
/// endpoint `rest_mode_period`.)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct RestModePeriod {
    /// Unique identifier of the object.
    pub id: String,
    /// End date of rest mode.
    pub end_day: Option<Date>,
    /// Timestamp when rest mode ended.
    pub end_time: Option<OffsetDateTime>,
    /// Collection of episodes during rest mode, consisting of tags.
    pub episodes: Vec<RestModeEpisode>,
    /// Start date of rest mode.
    pub start_day: Date,
    /// Timestamp when rest mode started.
    ///
    /// (Spec 1.43 describes this field as "Timestamp when rest mode ended.",
    /// which looks like a copy of `end_time`'s description.)
    pub start_time: Option<OffsetDateTime>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

/// Object defining a public Rest Mode episode. (Oura schema
/// `PublicRestModeEpisode`.)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct RestModeEpisode {
    /// Tags selected for the episode.
    pub tags: Vec<String>,
    /// Timestamp indicating when the episode occurred.
    pub timestamp: OffsetDateTime,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

impl_extra!(RestModePeriod, RestModeEpisode);
document!(RestModePeriod, "rest_mode_period", start_day);
