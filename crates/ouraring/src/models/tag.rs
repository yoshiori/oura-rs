use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::OffsetDateTime;

/// A note with tags that the user added in the Oura app. (Oura schema
/// `TagModel`, endpoint `tag`.) See also
/// [`EnhancedTag`](crate::models::EnhancedTag).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Tag {
    /// Unique identifier of the object.
    pub id: String,
    /// Day that the note belongs to.
    pub day: Date,
    /// Textual contents of the note.
    pub text: Option<String>,
    /// Timestamp of the note.
    pub timestamp: OffsetDateTime,
    /// Selected tags for the tag.
    pub tags: Vec<String>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

impl_extra!(Tag);
document!(Tag, "tag", day);
