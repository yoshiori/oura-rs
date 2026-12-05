//! Calls the typed `Client` method for an `ENDPOINTS` entry by name. Shared
//! by `endpoints.rs` (mock server) and `sandbox_live.rs` (real sandbox).

use jiff::Timestamp;
use jiff::civil::date;
use ouraring::{Client, Pages, Result};
use serde::de::DeserializeOwned;

use crate::common::within_test_timeout;

async fn count<T: DeserializeOwned>(pages: Pages<T>) -> Result<usize> {
    Ok(within_test_timeout(pages.all()).await?.len())
}

/// Lists the endpoint `name` (fetches it, for `personal_info`) through its
/// typed method and returns how many items were decoded.
///
/// Dates: 2026-11-01 to 2026-11-04; datetimes: one week from
/// 2026-11-01T00:00:00Z. Panics for a name it does not know, so a new
/// `ENDPOINTS` entry without a typed method fails the tests.
pub async fn call_typed_method(client: &Client, name: &str) -> Result<usize> {
    let days = date(2026, 11, 1)..=date(2026, 11, 4);
    let start: Timestamp = "2026-11-01T00:00:00Z".parse().unwrap();
    let end: Timestamp = "2026-11-08T00:00:00Z".parse().unwrap();
    match name {
        "daily_activity" => count(client.daily_activity().list(days)).await,
        "daily_cardiovascular_age" => count(client.daily_cardiovascular_age().list(days)).await,
        "daily_readiness" => count(client.daily_readiness().list(days)).await,
        "daily_resilience" => count(client.daily_resilience().list(days)).await,
        "daily_sleep" => count(client.daily_sleep().list(days)).await,
        "daily_spo2" => count(client.daily_spo2().list(days)).await,
        "daily_stress" => count(client.daily_stress().list(days)).await,
        "enhanced_tag" => count(client.enhanced_tag().list(days)).await,
        "heartrate" => count(client.heartrate().list(start..end)).await,
        "personal_info" => within_test_timeout(client.personal_info()).await.map(|_| 1),
        "rest_mode_period" => count(client.rest_mode_period().list(days)).await,
        "ring_battery_level" => count(client.ring_battery_level().list(start..end)).await,
        "ring_configuration" => count(client.ring_configuration().list()).await,
        "session" => count(client.session().list(days)).await,
        "sleep" => count(client.sleep().list(days)).await,
        "sleep_time" => count(client.sleep_time().list(days)).await,
        "tag" => count(client.tag().list(days)).await,
        "vO2_max" => count(client.vo2_max().list(days)).await,
        "workout" => count(client.workout().list(days)).await,
        other => panic!("ENDPOINTS lists {other:?} but no typed method is called for it"),
    }
}
