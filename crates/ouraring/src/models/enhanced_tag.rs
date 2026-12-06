use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::OffsetDateTime;

/// A tag the user added in the Oura app, optionally with a duration. (Oura
/// schema `EnhancedTagModel`, endpoint `enhanced_tag`.)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct EnhancedTag {
    /// Unique identifier of the object.
    pub id: String,
    /// The unique code of the selected tag type, `NULL` for text-only tags,
    /// or `custom` for custom tag types.
    pub tag_type_code: Option<String>,
    /// Timestamp of the tag (if no duration) or the start time of the tag
    /// (with duration).
    pub start_time: OffsetDateTime,
    /// Timestamp of the tag's end for events with duration or `NULL` if there
    /// is no duration.
    pub end_time: Option<OffsetDateTime>,
    /// Day of the tag (if no duration) or the start day of the tag (with
    /// duration).
    pub start_day: Date,
    /// Day of the tag's end for events with duration or `NULL` if there is no
    /// duration.
    pub end_day: Option<Date>,
    /// Additional freeform text on the tag.
    pub comment: Option<String>,
    /// The name of the tag if the tag_type_code is `custom`.
    pub custom_name: Option<String>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

impl_extra!(EnhancedTag);
document!(EnhancedTag, "enhanced_tag", start_day);
