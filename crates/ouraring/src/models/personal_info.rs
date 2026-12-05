use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// The user's personal information. (Oura schema `PersonalInfoResponse`,
/// endpoint `personal_info`.)
///
/// Every field is personal data (email, age, weight...), so `Debug` prints
/// only the type name and whether `id` is set, never a value, not even
/// unknown fields in [`extra()`](Self::extra). This keeps the data out of
/// logs and panic messages, which are often shared. Read the fields directly
/// when you need them.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct PersonalInfo {
    /// Unique identifier of the user.
    pub id: String,
    /// Age.
    pub age: Option<i64>,
    /// Weight (spec 1.43 gives no unit).
    pub weight: Option<f64>,
    /// Height (spec 1.43 gives no unit).
    pub height: Option<f64>,
    /// Biological sex.
    pub biological_sex: Option<String>,
    /// Email address.
    pub email: Option<String>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

impl fmt::Debug for PersonalInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let id = if self.id.is_empty() {
            "<empty>"
        } else {
            "<redacted>"
        };
        f.debug_struct("PersonalInfo")
            .field("id", &format_args!("{id}"))
            .finish_non_exhaustive()
    }
}

impl_extra!(PersonalInfo);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_prints_no_personal_values() {
        let info: PersonalInfo = serde_json::from_value(serde_json::json!({
            "id": "user-id-1234",
            "age": 51,
            "weight": 63.5,
            "height": 1.72,
            "biological_sex": "male",
            "email": "someone@example.com",
            "phone": "+81-90-0000-0000"
        }))
        .unwrap();
        assert_eq!(format!("{info:?}"), "PersonalInfo { id: <redacted>, .. }");
        assert_eq!(
            format!("{info:#?}"),
            "PersonalInfo {\n    id: <redacted>,\n    ..\n}"
        );
    }

    #[test]
    fn debug_shows_an_empty_id() {
        let info: PersonalInfo = serde_json::from_value(serde_json::json!({"id": ""})).unwrap();
        assert_eq!(format!("{info:?}"), "PersonalInfo { id: <empty>, .. }");
    }
}
