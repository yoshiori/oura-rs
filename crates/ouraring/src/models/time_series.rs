use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::OffsetDateTime;

/// Object defining a recorded sample: values taken at a fixed interval.
/// (Oura schema `PublicSample`.)
///
/// Item `i` was recorded `i * interval` seconds after `timestamp`; `None`
/// marks a missing value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct TimeSeries {
    /// Interval in seconds between the sampled items.
    pub interval: f64,
    /// Recorded sample items.
    pub items: Vec<Option<f64>>,
    /// Timestamp when the sample recording started.
    pub timestamp: OffsetDateTime,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

impl_extra!(TimeSeries);
