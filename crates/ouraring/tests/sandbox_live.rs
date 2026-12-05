//! Live tests against Oura's sandbox (fake data, network required).
//!
//! Run with `cargo test -p ouraring --test sandbox_live -- --ignored`.

use jiff::Timestamp;
use jiff::civil::date;
use ouraring::Client;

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
