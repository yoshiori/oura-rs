use std::fmt;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::models::{impl_extra, string_enum};

string_enum! {
    /// The kind of change a subscription reports (`WebhookOperation`).
    pub enum Operation {
        /// A document was created.
        Create = "create",
        /// A document was updated.
        Update = "update",
        /// A document was deleted.
        Delete = "delete",
    }
}

string_enum! {
    /// A data type that can be subscribed to (`ExtApiV2DataType`).
    ///
    /// The names mostly match the endpoint paths, but not always: VO2 max is
    /// `vo2_max` here and `vO2_max` as a path.
    pub enum DataType {
        /// Tags (`tag`).
        Tag = "tag",
        /// Enhanced tags (`enhanced_tag`).
        EnhancedTag = "enhanced_tag",
        /// Workouts (`workout`).
        Workout = "workout",
        /// Sessions (`session`).
        Session = "session",
        /// Sleep periods (`sleep`).
        Sleep = "sleep",
        /// Daily sleep (`daily_sleep`).
        DailySleep = "daily_sleep",
        /// Daily readiness (`daily_readiness`).
        DailyReadiness = "daily_readiness",
        /// Daily activity (`daily_activity`).
        DailyActivity = "daily_activity",
        /// Daily SpO2 (`daily_spo2`).
        DailySpo2 = "daily_spo2",
        /// Recommended bedtimes (`sleep_time`).
        SleepTime = "sleep_time",
        /// Rest mode periods (`rest_mode_period`).
        RestModePeriod = "rest_mode_period",
        /// Ring configurations (`ring_configuration`).
        RingConfiguration = "ring_configuration",
        /// Daily stress (`daily_stress`).
        DailyStress = "daily_stress",
        /// Daily cardiovascular age (`daily_cardiovascular_age`).
        DailyCardiovascularAge = "daily_cardiovascular_age",
        /// Daily resilience (`daily_resilience`).
        DailyResilience = "daily_resilience",
        /// VO2 max (`vo2_max`).
        Vo2Max = "vo2_max",
    }
}

/// A webhook subscription (`WebhookSubscriptionModel`).
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Subscription {
    /// The subscription's ID, used by [`Admin::get`](super::Admin::get) and
    /// the other per-subscription calls.
    pub id: String,
    /// The URL Oura sends events to.
    pub callback_url: String,
    /// The kind of change reported.
    pub event_type: Operation,
    /// The data type reported.
    pub data_type: DataType,
    /// When the subscription expires unless it is
    /// [renewed](super::Admin::renew).
    pub expiration_time: Timestamp,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

impl_extra!(Subscription);

/// The body of [`Admin::create`](super::Admin::create)
/// (`CreateWebhookSubscriptionRequest`). Every field is required.
///
/// `Debug` redacts the verification token.
#[must_use = "a request does nothing until it is passed to Admin::create"]
#[derive(Clone, PartialEq, Eq, Serialize)]
pub struct CreateSubscription {
    callback_url: String,
    verification_token: String,
    event_type: Operation,
    data_type: DataType,
}

impl CreateSubscription {
    /// Subscribes `callback_url` to `event_type` changes of `data_type`.
    ///
    /// Oura verifies `callback_url` by sending it `verification_token`
    /// (see [`challenge_response`](super::challenge_response)); choose a
    /// strong random value and keep it secret.
    pub fn new(
        callback_url: impl Into<String>,
        verification_token: impl Into<String>,
        event_type: Operation,
        data_type: DataType,
    ) -> Self {
        Self {
            callback_url: callback_url.into(),
            verification_token: verification_token.into(),
            event_type,
            data_type,
        }
    }
}

impl fmt::Debug for CreateSubscription {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CreateSubscription")
            .field("callback_url", &self.callback_url)
            .field("verification_token", &"REDACTED")
            .field("event_type", &self.event_type)
            .field("data_type", &self.data_type)
            .finish()
    }
}

/// The body of [`Admin::update`](super::Admin::update)
/// (`UpdateWebhookSubscriptionRequest`): the verification token is required,
/// the other fields are changed only when set.
///
/// Unset fields are left out of the JSON body. `Debug` redacts the
/// verification token.
#[must_use = "a request does nothing until it is passed to Admin::update"]
#[derive(Clone, PartialEq, Eq, Serialize)]
pub struct UpdateSubscription {
    verification_token: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    callback_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    event_type: Option<Operation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    data_type: Option<DataType>,
}

impl UpdateSubscription {
    /// An update that sends only `verification_token`.
    pub fn new(verification_token: impl Into<String>) -> Self {
        Self {
            verification_token: verification_token.into(),
            callback_url: None,
            event_type: None,
            data_type: None,
        }
    }

    /// Changes the callback URL.
    pub fn with_callback_url(mut self, callback_url: impl Into<String>) -> Self {
        self.callback_url = Some(callback_url.into());
        self
    }

    /// Changes the kind of change reported.
    pub fn with_event_type(mut self, event_type: Operation) -> Self {
        self.event_type = Some(event_type);
        self
    }

    /// Changes the data type reported.
    pub fn with_data_type(mut self, data_type: DataType) -> Self {
        self.data_type = Some(data_type);
        self
    }
}

impl fmt::Debug for UpdateSubscription {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UpdateSubscription")
            .field("verification_token", &"REDACTED")
            .field("callback_url", &self.callback_url)
            .field("event_type", &self.event_type)
            .field("data_type", &self.data_type)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn create_serializes_every_field() {
        let request = CreateSubscription::new(
            "https://example.com/hook",
            "token",
            Operation::Delete,
            DataType::Vo2Max,
        );
        assert_eq!(
            serde_json::to_value(&request).unwrap(),
            json!({
                "callback_url": "https://example.com/hook",
                "verification_token": "token",
                "event_type": "delete",
                "data_type": "vo2_max"
            })
        );
    }

    #[test]
    fn update_leaves_unset_fields_out() {
        assert_eq!(
            serde_json::to_value(UpdateSubscription::new("token")).unwrap(),
            json!({"verification_token": "token"})
        );
        let full = UpdateSubscription::new("token")
            .with_callback_url("https://example.com/hook")
            .with_event_type(Operation::Update)
            .with_data_type(DataType::DailySleep);
        assert_eq!(
            serde_json::to_value(&full).unwrap(),
            json!({
                "verification_token": "token",
                "callback_url": "https://example.com/hook",
                "event_type": "update",
                "data_type": "daily_sleep"
            })
        );
    }

    #[test]
    fn request_debug_redacts_the_verification_token() {
        let create = CreateSubscription::new(
            "https://example.com/hook",
            "very-secret-verification",
            Operation::Create,
            DataType::Sleep,
        );
        let update = UpdateSubscription::new("very-secret-verification")
            .with_callback_url("https://example.com/hook");
        for debug in [format!("{create:?}"), format!("{update:?}")] {
            assert!(!debug.contains("very-secret-verification"), "{debug}");
            assert!(debug.contains("https://example.com/hook"), "{debug}");
        }
    }
}
