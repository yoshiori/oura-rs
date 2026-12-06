use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::OffsetDateTime;

/// VO2Max estimate. (Oura schema `PublicVO2Max`, endpoint `vO2_max`.)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Vo2Max {
    /// Unique identifier of the object.
    pub id: String,
    /// Day that the estimate belongs to.
    pub day: Date,
    /// Timestamp indicating when the estimate was created.
    pub timestamp: OffsetDateTime,
    /// VO2 max value.
    pub vo2_max: i64,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

impl_extra!(Vo2Max);
document!(Vo2Max, "vO2_max", day);
