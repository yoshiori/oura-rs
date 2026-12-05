use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Object defining a ring battery level event. (Oura schema
/// `PublicRingBatteryLevelRow`, endpoint `ring_battery_level`.)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct RingBatteryLevel {
    /// Timestamp of the discrete sample.
    pub timestamp: Timestamp,
    /// Timestamp of the discrete sample as unix time in milliseconds.
    ///
    /// Spec 1.43 marks this required; the sandbox omits it (2026-12-05); to
    /// be settled against real data.
    pub timestamp_unix: Option<i64>,
    /// Flag indicating if the ring was charging.
    pub charging: Option<bool>,
    /// Flag indicating if the ring was in charger.
    pub in_charger: Option<bool>,
    /// Ring battery level percentage. These values are within [0, 100].
    pub level: i64,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

impl_extra!(RingBatteryLevel);
sample!(RingBatteryLevel, "ring_battery_level");
