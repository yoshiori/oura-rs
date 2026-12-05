//! Live tests against Oura's sandbox (fake data, network required).
//!
//! Run with `cargo test -p ouraring --test sandbox_live -- --ignored`.

mod common;
mod typed_calls;

use jiff::Timestamp;
use jiff::civil::date;
use ouraring::{Client, ENDPOINTS, Error};

use typed_calls::call_typed_method;

/// Lists every endpoint of `ENDPOINTS` through its typed method. The sandbox
/// has no `personal_info`, so that one must be refused without a request.
#[tokio::test]
#[ignore = "network: Oura sandbox"]
async fn every_endpoint_lists_and_decodes() {
    let client = Client::sandbox();
    let mut failures = Vec::new();
    for endpoint in ENDPOINTS {
        let result = call_typed_method(&client, endpoint.name).await;
        match (endpoint.name, result) {
            ("personal_info", Err(Error::InvalidArgument { .. })) => {}
            ("personal_info", other) => {
                failures.push(format!(
                    "personal_info: expected InvalidArgument, got {other:?}"
                ));
            }
            (name, Ok(0)) => failures.push(format!("{name}: the sandbox returned no items")),
            (_, Ok(_)) => {}
            (name, Err(e)) => failures.push(format!("{name}: {e}")),
        }
    }
    assert!(failures.is_empty(), "\n{}\n", failures.join("\n"));
}

#[tokio::test]
#[ignore = "network: Oura sandbox"]
async fn daily_sleep_list() {
    let days = Client::sandbox()
        .daily_sleep()
        .list(date(2026, 11, 1)..=date(2026, 11, 7))
        .all()
        .await
        .unwrap();
    assert!(!days.is_empty());
    for day in &days {
        assert!(day.extra().is_empty(), "{:?}", day.extra());
    }
}

// As of 2026-12-05 the sandbox answers HTTP 500 for every document ID, so
// this test fails until Oura fixes it (see tests/fixtures/README.md).
#[tokio::test]
#[ignore = "network: Oura sandbox"]
async fn daily_sleep_get() {
    let sleep = Client::sandbox().daily_sleep();
    let listed = sleep
        .list(date(2026, 11, 1)..=date(2026, 11, 2))
        .all()
        .await
        .unwrap();
    let id = &listed.first().expect("the sandbox returned no days").id;
    let day = sleep.get(id).await.unwrap();
    assert_eq!(&day.id, id);
}

#[tokio::test]
#[ignore = "network: Oura sandbox"]
async fn heartrate_list() {
    let start: Timestamp = "2026-11-01T00:00:00Z".parse().unwrap();
    let end: Timestamp = "2026-11-08T00:00:00Z".parse().unwrap();
    let samples = Client::sandbox()
        .heartrate()
        .list(start..end)
        .all()
        .await
        .unwrap();
    assert!(!samples.is_empty());
    for sample in &samples {
        assert!(start <= sample.timestamp && sample.timestamp <= end);
    }
}

#[tokio::test]
#[ignore = "network: Oura sandbox"]
async fn heartrate_latest() {
    let latest = Client::sandbox().heartrate().latest().await.unwrap();
    assert!(latest.is_some());
}

#[tokio::test]
#[ignore = "network: Oura sandbox"]
async fn raw_get() {
    let body = Client::sandbox()
        .raw()
        .get(
            "/v2/sandbox/usercollection/daily_sleep",
            &[("start_date", "2026-11-01"), ("end_date", "2026-11-03")],
        )
        .await
        .unwrap();
    assert!(body["data"].is_array(), "{body}");
}
