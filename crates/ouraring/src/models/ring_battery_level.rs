use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Object defining a ring battery level event. (Oura schema
/// `PublicRingBatteryLevelRow`, endpoint `ring_battery_level`.)
///
/// Oura also sends `producer_timestamp`, which spec 1.43 does not list (the
/// sandbox sends it as `null`, 2026-12-05). It is not a field here: read it
/// from [`extra()`](Self::extra) as `extra().get("producer_timestamp")`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct RingBatteryLevel {
    /// Timestamp of the discrete sample.
    pub timestamp: Timestamp,
    /// Timestamp of the discrete sample as unix time in milliseconds.
    ///
    /// Spec 1.43 marks this required, but the sandbox omits it (2026-12-05),
    /// as production does for `heartrate` (2026-12-06). Use
    /// [`timestamp`](Self::timestamp).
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
