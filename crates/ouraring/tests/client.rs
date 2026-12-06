//! Request pipeline tests against a local mock server (no network).

mod common;

use std::ops::RangeInclusive;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use jiff::civil::{Date, date};
use jiff::{SignedDuration, Timestamp};
use ouraring::models::DailySleep;
use ouraring::{AccessToken, Client, CredentialKind, Error, RetryPolicy, TokenSource};
use serde_json::{Value, json};
use wiremock::matchers::{method, path, query_param, query_param_is_missing};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

use common::within_test_timeout;

const SLEEP_PATH: &str = "/v2/usercollection/daily_sleep";
const HEARTRATE_PATH: &str = "/v2/usercollection/heartrate";
/// A range that holds the day of `sleep_doc`, for tests about something
/// other than ranges.
const NOVEMBER: RangeInclusive<Date> = date(2026, 11, 1)..=date(2026, 11, 30);

fn client(server: &MockServer) -> Client {
    Client::builder()
        .access_token("test-token")
        .base_url(&server.uri())
        .build()
        .unwrap()
}

fn sleep_doc(id: &str) -> Value {
    json!({
        "id": id,
        "contributors": {
            "deep_sleep": 90, "efficiency": 70, "latency": 80, "rem_sleep": 70,
            "restfulness": 80, "timing": 90, "total_sleep": 80
        },
        "day": "2026-11-01",
        "score": 73,
        "timestamp": "2026-11-01T00:00:00.000+09:00"
    })
}

fn sleep_page(ids: &[&str], next_token: Option<&str>) -> ResponseTemplate {
    let data: Vec<Value> = ids.iter().map(|id| sleep_doc(id)).collect();
    ResponseTemplate::new(200).set_body_json(json!({ "data": data, "next_token": next_token }))
}

fn empty_page() -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({ "data": [], "next_token": null }))
}

fn query_of(request: &Request) -> Vec<(String, String)> {
    request.url.query_pairs().into_owned().collect()
}

fn pairs(items: &[(&str, &str)]) -> Vec<(String, String)> {
    items
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

fn header<'a>(request: &'a Request, name: &str) -> &'a str {
    request.headers.get(name).unwrap().to_str().unwrap()
}

async fn requests(server: &MockServer) -> Vec<Request> {
    server.received_requests().await.unwrap()
}

#[tokio::test]
async fn pages_follow_next_token() {
    let server = MockServer::start().await;
    Mock::given(path(SLEEP_PATH))
        .and(query_param_is_missing("next_token"))
        .respond_with(sleep_page(&["a", "b"], Some("t1")))
        // Answer page 1 only once: a pager that forgets to send `next_token`
        // then gets a 404 and fails fast instead of looping.
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(path(SLEEP_PATH))
        .and(query_param("next_token", "t1"))
        .respond_with(sleep_page(&["c"], Some("t2")))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(path(SLEEP_PATH))
        .and(query_param("next_token", "t2"))
        .respond_with(sleep_page(&["d"], None))
        .expect(1)
        .mount(&server)
        .await;

    let days = within_test_timeout(
        client(&server)
            .daily_sleep()
            .list(date(2026, 11, 1)..=date(2026, 11, 7))
            .all(),
    )
    .await
    .unwrap();

    let ids: Vec<&str> = days.iter().map(|d| d.id.as_str()).collect();
    assert_eq!(ids, ["a", "b", "c", "d"]);
    let queries: Vec<_> = requests(&server).await.iter().map(query_of).collect();
    // One day wider on each side (see the date range tests below).
    let range = [("start_date", "2026-10-31"), ("end_date", "2026-11-08")];
    assert_eq!(
        queries,
        [
            pairs(&range),
            pairs(&[range[0], range[1], ("next_token", "t1")]),
            pairs(&[range[0], range[1], ("next_token", "t2")]),
        ]
    );
}

#[tokio::test]
async fn repeated_next_token_stops_paging() {
    let server = MockServer::start().await;
    Mock::given(path(SLEEP_PATH))
        .respond_with(sleep_page(&["a"], Some("same")))
        .mount(&server)
        .await;
    let mut pages = client(&server).daily_sleep().list(NOVEMBER);

    let err = within_test_timeout(async {
        while pages.next_page().await?.is_some() {}
        Ok(())
    })
    .await
    .unwrap_err();

    assert!(matches!(err, Error::InvalidResponse { .. }), "{err:?}");
    assert!(err.to_string().contains("endless loop"), "{err}");
    assert_eq!(err.status(), None);
    // The pager is finished and does not request the same page again.
    assert!(pages.next_page().await.unwrap().is_none());
    assert_eq!(requests(&server).await.len(), 2);
}

#[tokio::test]
async fn next_page_returns_items_buffered_by_next_first() {
    let server = MockServer::start().await;
    Mock::given(path(SLEEP_PATH))
        .and(query_param_is_missing("next_token"))
        .respond_with(sleep_page(&["a", "b"], Some("t1")))
        .mount(&server)
        .await;
    Mock::given(path(SLEEP_PATH))
        .and(query_param("next_token", "t1"))
        .respond_with(sleep_page(&["c"], None))
        .mount(&server)
        .await;
    let mut pages = client(&server).daily_sleep().list(NOVEMBER);

    assert_eq!(pages.next().await.unwrap().unwrap().id, "a");
    let buffered = pages.next_page().await.unwrap().unwrap();
    let ids: Vec<&str> = buffered.items().iter().map(|d| d.id.as_str()).collect();
    assert_eq!(ids, ["b"]);
    assert_eq!(buffered.next_token(), Some("t1"));
    assert_eq!(requests(&server).await.len(), 1);

    let last = pages.next_page().await.unwrap().unwrap();
    assert_eq!(last.items()[0].id, "c");
    assert!(pages.next().await.unwrap().is_none());
    assert_eq!(requests(&server).await.len(), 2);
}

#[tokio::test]
async fn next_page_and_next_walk_the_same_pages() {
    let server = MockServer::start().await;
    Mock::given(path(SLEEP_PATH))
        .and(query_param_is_missing("next_token"))
        .respond_with(sleep_page(&["a"], Some("t1")))
        .mount(&server)
        .await;
    Mock::given(path(SLEEP_PATH))
        .and(query_param("next_token", "t1"))
        .respond_with(sleep_page(&["b"], None))
        .mount(&server)
        .await;
    let sleep = client(&server).daily_sleep();

    let mut pages = sleep.list(NOVEMBER);
    let first = pages.next_page().await.unwrap().unwrap();
    assert_eq!(first.items()[0].id, "a");
    assert_eq!(first.next_token(), Some("t1"));
    let second = pages.next_page().await.unwrap().unwrap();
    assert_eq!(second.next_token(), None);
    assert_eq!(second.into_items()[0].id, "b");
    assert!(pages.next_page().await.unwrap().is_none());

    let mut items = sleep.list(NOVEMBER);
    assert_eq!(items.next().await.unwrap().unwrap().id, "a");
    assert_eq!(items.next().await.unwrap().unwrap().id, "b");
    assert!(items.next().await.unwrap().is_none());
}

#[tokio::test]
async fn next_page_dropped_mid_request_loses_and_repeats_nothing() {
    const ABANDON_AFTER: Duration = Duration::from_millis(200);
    const TOO_LATE: Duration = Duration::from_secs(30);
    let server = MockServer::start().await;
    // Mocks match in mount order: each page's first request gets the slow
    // answer (once), every later request the prompt one.
    for (token, page) in [
        (None, sleep_page(&["a"], Some("t1"))),
        (Some("t1"), sleep_page(&["b"], None)),
    ] {
        for slow in [true, false] {
            let mock = match token {
                None => Mock::given(path(SLEEP_PATH)).and(query_param_is_missing("next_token")),
                Some(t) => Mock::given(path(SLEEP_PATH)).and(query_param("next_token", t)),
            };
            if slow {
                mock.respond_with(page.clone().set_delay(TOO_LATE))
                    .up_to_n_times(1)
                    .mount(&server)
                    .await;
            } else {
                mock.respond_with(page.clone()).mount(&server).await;
            }
        }
    }
    let mut pages = client(&server).daily_sleep().list(NOVEMBER);

    let ids = within_test_timeout(async {
        let mut ids = Vec::new();
        for _ in 0..2 {
            let abandoned = tokio::time::timeout(ABANDON_AFTER, pages.next_page()).await;
            assert!(abandoned.is_err(), "the slow answer arrived in time");
            let page = pages.next_page().await.unwrap().unwrap();
            ids.extend(page.into_items().into_iter().map(|d| d.id));
        }
        assert!(pages.next_page().await.unwrap().is_none());
        ids
    })
    .await;

    assert_eq!(ids, ["a", "b"]);
    let tokens: Vec<Option<String>> = requests(&server)
        .await
        .iter()
        .map(|r| {
            query_of(r)
                .into_iter()
                .find(|(k, _)| k == "next_token")
                .map(|(_, v)| v)
        })
        .collect();
    let t1 = Some("t1".to_owned());
    assert_eq!(tokens, [None, None, t1.clone(), t1]);
}

#[tokio::test]
async fn empty_next_token_ends_the_list() {
    let server = MockServer::start().await;
    Mock::given(path(SLEEP_PATH))
        .and(query_param_is_missing("next_token"))
        .respond_with(sleep_page(&["a"], Some("")))
        .mount(&server)
        .await;
    let days = client(&server)
        .daily_sleep()
        .list(NOVEMBER)
        .all()
        .await
        .unwrap();
    assert_eq!(days.len(), 1);
    assert_eq!(requests(&server).await.len(), 1);
}

// --- Date ranges: widened request, filtered by day ---

fn sleep_on(id: &str, day: &str) -> Value {
    let mut document = sleep_doc(id);
    document["day"] = json!(day);
    document
}

fn list_of(documents: Vec<Value>, next_token: Option<&str>) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({ "data": documents, "next_token": next_token }))
}

/// Days 10-31 to 11-04, whatever is asked: what a widened request to an
/// endpoint can return, inclusive (`daily_sleep`) or shifted by one
/// (`daily_activity`, `sleep`).
async fn serve_five_days(server: &MockServer) {
    let documents = (0..5)
        .map(|i| {
            let day = date(2026, 10, 31)
                .checked_add(jiff::Span::new().days(i))
                .unwrap();
            sleep_on(&format!("d{i}"), &day.to_string())
        })
        .collect();
    Mock::given(path(SLEEP_PATH))
        .respond_with(list_of(documents, None))
        .mount(server)
        .await;
}

fn days_of(documents: &[DailySleep]) -> Vec<String> {
    documents.iter().map(|d| d.day.to_string()).collect()
}

#[tokio::test]
async fn collections_yield_exactly_the_days_of_the_range() {
    let server = MockServer::start().await;
    serve_five_days(&server).await;
    let sleep = client(&server).daily_sleep();
    let (a, b) = (date(2026, 11, 1), date(2026, 11, 2));

    let inclusive = sleep.list(a..=b).all().await.unwrap();
    let exclusive = sleep.list(a..b).all().await.unwrap();

    assert_eq!(days_of(&inclusive), ["2026-11-01", "2026-11-02"]);
    assert_eq!(days_of(&exclusive), ["2026-11-01"]);
    let queries: Vec<_> = requests(&server).await.iter().map(query_of).collect();
    assert_eq!(
        queries,
        [
            pairs(&[("start_date", "2026-10-31"), ("end_date", "2026-11-03")]),
            pairs(&[("start_date", "2026-10-31"), ("end_date", "2026-11-02")]),
        ]
    );
}

#[tokio::test]
async fn filtering_follows_every_page_and_may_yield_empty_ones() {
    let server = MockServer::start().await;
    Mock::given(path(SLEEP_PATH))
        .and(query_param_is_missing("next_token"))
        .respond_with(list_of(vec![sleep_on("early", "2026-10-31")], Some("t1")))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(path(SLEEP_PATH))
        .and(query_param("next_token", "t1"))
        .respond_with(list_of(
            vec![sleep_on("in", "2026-11-01"), sleep_on("late", "2026-11-02")],
            None,
        ))
        .expect(1)
        .mount(&server)
        .await;
    let day = date(2026, 11, 1);
    let mut pages = client(&server).daily_sleep().list(day..=day);

    let first = pages.next_page().await.unwrap().unwrap();
    assert!(first.items().is_empty());
    assert_eq!(first.next_token(), Some("t1"));
    let second = pages.next_page().await.unwrap().unwrap();
    assert_eq!(days_of(second.items()), ["2026-11-01"]);
    assert_eq!(second.next_token(), None);
    assert!(pages.next_page().await.unwrap().is_none());
}

#[tokio::test]
async fn next_skips_pages_emptied_by_the_filter() {
    let server = MockServer::start().await;
    Mock::given(path(SLEEP_PATH))
        .and(query_param_is_missing("next_token"))
        .respond_with(list_of(vec![sleep_on("early", "2026-10-31")], Some("t1")))
        .mount(&server)
        .await;
    Mock::given(path(SLEEP_PATH))
        .and(query_param("next_token", "t1"))
        .respond_with(list_of(vec![sleep_on("in", "2026-11-01")], None))
        .mount(&server)
        .await;
    let day = date(2026, 11, 1);
    let mut pages = client(&server).daily_sleep().list(day..=day);
    let item = within_test_timeout(pages.next()).await.unwrap().unwrap();
    assert_eq!(item.id, "in");
    assert!(pages.next().await.unwrap().is_none());
}

#[tokio::test]
async fn collections_filter_on_start_day_where_that_is_the_day() {
    let server = MockServer::start().await;
    let tag = |id: &str, day: &str| {
        json!({
            "id": id, "tag_type_code": "generic_happy",
            "start_time": format!("{day}T23:00:00+09:00"), "end_time": null,
            "start_day": day, "end_day": null, "comment": null, "custom_name": null
        })
    };
    Mock::given(path("/v2/usercollection/enhanced_tag"))
        .respond_with(list_of(
            vec![
                tag("a", "2026-10-31"),
                tag("b", "2026-11-01"),
                tag("c", "2026-11-02"),
            ],
            None,
        ))
        .mount(&server)
        .await;
    let day = date(2026, 11, 1);
    let tags = client(&server)
        .enhanced_tag()
        .list(day..=day)
        .all()
        .await
        .unwrap();
    let ids: Vec<&str> = tags.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, ["b"]);
}

#[tokio::test]
async fn empty_date_ranges_send_no_request() {
    let server = MockServer::start().await;
    serve_five_days(&server).await;
    let sleep = client(&server).daily_sleep();
    let (a, b) = (date(2026, 11, 1), date(2026, 11, 2));
    #[allow(clippy::reversed_empty_ranges)]
    let inverted = b..=a;
    assert!(sleep.list(a..a).all().await.unwrap().is_empty());
    assert!(sleep.list(inverted).all().await.unwrap().is_empty());
    assert!(requests(&server).await.is_empty());
}

#[tokio::test]
async fn ranges_at_the_edge_of_the_dates_fail_without_a_request() {
    let server = MockServer::start().await;
    serve_five_days(&server).await;
    let sleep = client(&server).daily_sleep();
    for result in [
        sleep
            .list(jiff::civil::Date::MIN..=date(2026, 11, 1))
            .all()
            .await,
        sleep
            .list(date(2026, 11, 1)..=jiff::civil::Date::MAX)
            .all()
            .await,
    ] {
        let error = result.unwrap_err();
        assert!(matches!(error, Error::InvalidArgument { .. }), "{error:?}");
    }
    assert!(requests(&server).await.is_empty());
}

#[tokio::test]
async fn get_fetches_one_document_by_id() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("{SLEEP_PATH}/doc-1")))
        .respond_with(ResponseTemplate::new(200).set_body_json(sleep_doc("doc-1")))
        .mount(&server)
        .await;
    let day: DailySleep = client(&server).daily_sleep().get("doc-1").await.unwrap();
    assert_eq!(day.id, "doc-1");
    assert_eq!(day.timestamp.offset(), jiff::tz::offset(9));
}

#[tokio::test]
async fn get_rejects_unsafe_ids_without_a_request() {
    let server = MockServer::start().await;
    let err = client(&server)
        .daily_sleep()
        .get("../../webhook/subscription")
        .await
        .unwrap_err();
    assert!(matches!(err, Error::InvalidArgument { .. }), "{err:?}");
    assert!(requests(&server).await.is_empty());
}

#[tokio::test]
async fn series_splits_long_ranges_into_thirty_day_windows() {
    let server = MockServer::start().await;
    Mock::given(path(HEARTRATE_PATH))
        .and(query_param("start_datetime", "2026-11-01T00:00:00Z"))
        .and(query_param_is_missing("next_token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [{"timestamp": "2026-11-01T00:00:00Z", "bpm": 50, "source": "rest"}],
            "next_token": "w1p2"
        })))
        .mount(&server)
        .await;
    Mock::given(path(HEARTRATE_PATH))
        .and(query_param("next_token", "w1p2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [{"timestamp": "2026-11-02T00:00:00Z", "bpm": 51, "source": "rest"}],
            "next_token": null
        })))
        .mount(&server)
        .await;
    Mock::given(path(HEARTRATE_PATH))
        .and(query_param("start_datetime", "2026-12-01T00:00:00Z"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [{"timestamp": "2026-12-05T00:00:00Z", "bpm": 52, "source": "sleep"}],
            "next_token": null
        })))
        .mount(&server)
        .await;
    Mock::given(path(HEARTRATE_PATH))
        .and(query_param("start_datetime", "2026-12-31T00:00:00Z"))
        .respond_with(empty_page())
        .mount(&server)
        .await;

    let start: Timestamp = "2026-11-01T00:00:00Z".parse().unwrap();
    let end = start + SignedDuration::from_hours(24 * 61);
    let samples = within_test_timeout(client(&server).heartrate().list(start..end).all())
        .await
        .unwrap();

    let bpm: Vec<i64> = samples.iter().map(|s| s.bpm).collect();
    assert_eq!(bpm, [50, 51, 52]);
    let queries: Vec<_> = requests(&server).await.iter().map(query_of).collect();
    assert_eq!(
        queries,
        [
            pairs(&[
                ("start_datetime", "2026-11-01T00:00:00Z"),
                ("end_datetime", "2026-12-01T00:00:00Z"),
            ]),
            pairs(&[
                ("start_datetime", "2026-11-01T00:00:00Z"),
                ("end_datetime", "2026-12-01T00:00:00Z"),
                ("next_token", "w1p2"),
            ]),
            pairs(&[
                ("start_datetime", "2026-12-01T00:00:00Z"),
                ("end_datetime", "2026-12-31T00:00:00Z"),
            ]),
            pairs(&[
                ("start_datetime", "2026-12-31T00:00:00Z"),
                ("end_datetime", "2027-01-01T00:00:00Z"),
            ]),
        ]
    );
}

fn beat(timestamp: &str, bpm: i64) -> Value {
    json!({"timestamp": timestamp, "bpm": bpm, "source": "rest"})
}

/// Serves heart rate as production does: every sample in
/// `[start_datetime, end_datetime]`, both bounds included.
async fn serve_inclusive_heartrate(server: &MockServer, samples: Vec<Value>) {
    Mock::given(path(HEARTRATE_PATH))
        .respond_with(move |request: &Request| {
            let query = query_of(request);
            let bound = |name: &str| -> Timestamp {
                query
                    .iter()
                    .find(|(k, _)| k == name)
                    .unwrap()
                    .1
                    .parse()
                    .unwrap()
            };
            let (start, end) = (bound("start_datetime"), bound("end_datetime"));
            let data: Vec<&Value> = samples
                .iter()
                .filter(|s| {
                    let at: Timestamp = s["timestamp"].as_str().unwrap().parse().unwrap();
                    start <= at && at <= end
                })
                .collect();
            ResponseTemplate::new(200).set_body_json(json!({"data": data, "next_token": null}))
        })
        .mount(server)
        .await;
}

#[tokio::test]
async fn a_sample_on_a_shared_window_boundary_is_yielded_once() {
    let server = MockServer::start().await;
    // 2026-12-01 is where the first 30-day window ends and the second starts.
    serve_inclusive_heartrate(
        &server,
        vec![
            beat("2026-11-30T23:59:59Z", 1),
            beat("2026-12-01T00:00:00Z", 2),
            beat("2026-12-01T00:00:01Z", 3),
        ],
    )
    .await;
    let start: Timestamp = "2026-11-01T00:00:00Z".parse().unwrap();
    let end: Timestamp = "2026-12-10T00:00:00Z".parse().unwrap();

    let samples = within_test_timeout(client(&server).heartrate().list(start..end).all())
        .await
        .unwrap();

    let bpm: Vec<i64> = samples.iter().map(|s| s.bpm).collect();
    assert_eq!(bpm, [1, 2, 3]);
    // Both windows did return the boundary sample.
    assert_eq!(requests(&server).await.len(), 2);
}

#[tokio::test]
async fn series_ranges_have_rust_range_semantics() {
    let server = MockServer::start().await;
    serve_inclusive_heartrate(
        &server,
        vec![
            beat("2026-10-31T23:59:59Z", 0),
            beat("2026-11-01T00:00:00Z", 1),
            beat("2026-11-01T12:00:00Z", 2),
            beat("2026-11-02T00:00:00Z", 3),
            beat("2026-11-02T00:00:01Z", 4),
        ],
    )
    .await;
    let heartrate = client(&server).heartrate();
    let a: Timestamp = "2026-11-01T00:00:00Z".parse().unwrap();
    let b: Timestamp = "2026-11-02T00:00:00Z".parse().unwrap();
    let bpm = |samples: Vec<ouraring::models::HeartRate>| -> Vec<i64> {
        samples.iter().map(|s| s.bpm).collect()
    };

    let half_open = within_test_timeout(heartrate.list(a..b).all())
        .await
        .unwrap();
    assert_eq!(bpm(half_open), [1, 2]);
    let closed = within_test_timeout(heartrate.list(a..=b).all())
        .await
        .unwrap();
    assert_eq!(bpm(closed), [1, 2, 3]);
    let instant = within_test_timeout(heartrate.list(b..=b).all())
        .await
        .unwrap();
    assert_eq!(bpm(instant), [3]);
    // The included end is asked for a second later, in case Oura left it out.
    let queries: Vec<_> = requests(&server).await.iter().map(query_of).collect();
    assert_eq!(
        queries[1],
        pairs(&[
            ("start_datetime", "2026-11-01T00:00:00Z"),
            ("end_datetime", "2026-11-02T00:00:01Z"),
        ])
    );
}

#[tokio::test]
async fn empty_and_inverted_series_ranges_send_no_request() {
    let server = MockServer::start().await;
    let heartrate = client(&server).heartrate();
    let t: Timestamp = "2026-11-01T00:00:00Z".parse().unwrap();
    assert!(heartrate.list(t..t).all().await.unwrap().is_empty());
    let later = t + SignedDuration::from_hours(1);
    assert!(
        heartrate
            .list(later..t)
            .next_page()
            .await
            .unwrap()
            .is_none()
    );
    assert!(requests(&server).await.is_empty());
}

#[tokio::test]
async fn latest_asks_for_the_latest_sample() {
    let server = MockServer::start().await;
    Mock::given(path(HEARTRATE_PATH))
        .and(query_param("latest", "true"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [{"timestamp": "2026-11-01T00:00:00Z", "bpm": 50, "source": "rest"}],
            "next_token": null
        })))
        .mount(&server)
        .await;
    let latest = client(&server).heartrate().latest().await.unwrap().unwrap();
    assert_eq!(latest.bpm, 50);
}

#[tokio::test]
async fn latest_is_none_when_there_is_no_data() {
    let server = MockServer::start().await;
    Mock::given(path(HEARTRATE_PATH))
        .respond_with(empty_page())
        .mount(&server)
        .await;
    assert!(
        client(&server)
            .heartrate()
            .latest()
            .await
            .unwrap()
            .is_none()
    );
}

// --- 401 and token renewal ---

fn status_with_detail(status: u16, detail: &str) -> ResponseTemplate {
    ResponseTemplate::new(status).set_body_json(json!({ "detail": detail }))
}

#[tokio::test]
async fn unauthorized_with_static_token_is_not_retried() {
    let server = MockServer::start().await;
    Mock::given(path(SLEEP_PATH))
        .respond_with(status_with_detail(401, "token expired"))
        .mount(&server)
        .await;
    let err = client(&server)
        .daily_sleep()
        .list(NOVEMBER)
        .all()
        .await
        .unwrap_err();
    assert!(
        matches!(&err, Error::Unauthorized { detail, credentials: CredentialKind::AccessToken, .. } if detail == "token expired"),
        "{err:?}"
    );
    assert_eq!(requests(&server).await.len(), 1);
}

/// Returns `old`, then hands out `new` once when asked to renew.
struct RenewingSource {
    renewals: Arc<AtomicUsize>,
}

impl TokenSource for RenewingSource {
    async fn access_token(&self) -> ouraring::Result<AccessToken> {
        Ok(AccessToken::new("old"))
    }

    async fn renew(&self, rejected: &AccessToken) -> ouraring::Result<Option<AccessToken>> {
        assert_eq!(rejected.expose_secret(), "old");
        self.renewals.fetch_add(1, Ordering::SeqCst);
        Ok(Some(AccessToken::new("new")))
    }
}

fn renewing_client(server: &MockServer) -> (Client, Arc<AtomicUsize>) {
    let renewals = Arc::new(AtomicUsize::new(0));
    let client = Client::builder()
        .token_source(RenewingSource {
            renewals: renewals.clone(),
        })
        .base_url(&server.uri())
        .build()
        .unwrap();
    (client, renewals)
}

#[tokio::test]
async fn unauthorized_retries_once_with_a_renewed_token() {
    let server = MockServer::start().await;
    Mock::given(path(SLEEP_PATH))
        .and(wiremock::matchers::header("authorization", "Bearer old"))
        .respond_with(status_with_detail(401, "expired"))
        .mount(&server)
        .await;
    Mock::given(path(SLEEP_PATH))
        .and(wiremock::matchers::header("authorization", "Bearer new"))
        .respond_with(sleep_page(&["a"], None))
        .mount(&server)
        .await;
    let (client, renewals) = renewing_client(&server);

    let days = client.daily_sleep().list(NOVEMBER).all().await.unwrap();

    assert_eq!(days.len(), 1);
    assert_eq!(renewals.load(Ordering::SeqCst), 1);
    let requests = requests(&server).await;
    assert_eq!(requests.len(), 2);
    assert_eq!(header(&requests[0], "authorization"), "Bearer old");
    assert_eq!(header(&requests[1], "authorization"), "Bearer new");
}

#[tokio::test]
async fn unauthorized_twice_gives_up_without_a_third_request() {
    let server = MockServer::start().await;
    Mock::given(path(format!("{SLEEP_PATH}/doc-1")))
        .respond_with(status_with_detail(401, "revoked"))
        .mount(&server)
        .await;
    let (client, renewals) = renewing_client(&server);

    let err = client.daily_sleep().get("doc-1").await.unwrap_err();

    assert!(matches!(err, Error::Unauthorized { .. }), "{err:?}");
    assert_eq!(renewals.load(Ordering::SeqCst), 1);
    assert_eq!(requests(&server).await.len(), 2);
}

/// Oura answers a token without the needed scope with 401; renewing it
/// would spend a single-use refresh token for a token with the same scopes.
#[tokio::test]
async fn a_missing_scope_is_neither_renewed_nor_retried() {
    let server = MockServer::start().await;
    Mock::given(path("/v2/usercollection/daily_resilience"))
        .respond_with(status_with_detail(
            401,
            "Token is not authorized access stress scope.",
        ))
        .mount(&server)
        .await;
    let (client, renewals) = renewing_client(&server);

    let err = client
        .daily_resilience()
        .list(NOVEMBER)
        .all()
        .await
        .unwrap_err();

    assert!(
        matches!(&err, Error::InsufficientScope { scope: Some(ouraring::oauth::Scope::Stress), detail, .. }
            if detail == "Token is not authorized access stress scope."),
        "{err:?}"
    );
    assert_eq!(err.status(), Some(401));
    assert_eq!(renewals.load(Ordering::SeqCst), 0);
    assert_eq!(requests(&server).await.len(), 1);
}

/// The missing-scope prefix alone is not a scope error: Oura's message for
/// an expired or revoked token is unknown, and treating it as one would stop
/// the token from ever being refreshed.
#[tokio::test]
async fn token_is_not_authorized_without_a_scope_is_renewed_and_retried() {
    let server = MockServer::start().await;
    Mock::given(path(SLEEP_PATH))
        .and(wiremock::matchers::header("authorization", "Bearer old"))
        .respond_with(status_with_detail(401, "Token is not authorized."))
        .mount(&server)
        .await;
    Mock::given(path(SLEEP_PATH))
        .and(wiremock::matchers::header("authorization", "Bearer new"))
        .respond_with(sleep_page(&["a"], None))
        .mount(&server)
        .await;
    let (client, renewals) = renewing_client(&server);

    let days = client.daily_sleep().list(NOVEMBER).all().await.unwrap();

    assert_eq!(days.len(), 1);
    assert_eq!(renewals.load(Ordering::SeqCst), 1);
    assert_eq!(requests(&server).await.len(), 2);
}

/// Hands back the rejected token itself, which must not be retried.
struct SameTokenSource;

impl TokenSource for SameTokenSource {
    async fn access_token(&self) -> ouraring::Result<AccessToken> {
        Ok(AccessToken::new("same"))
    }

    async fn renew(&self, rejected: &AccessToken) -> ouraring::Result<Option<AccessToken>> {
        Ok(Some(rejected.clone()))
    }
}

#[tokio::test]
async fn renewing_to_the_rejected_token_is_not_retried() {
    let server = MockServer::start().await;
    Mock::given(path(SLEEP_PATH))
        .respond_with(status_with_detail(401, "expired"))
        .mount(&server)
        .await;
    let client = Client::builder()
        .token_source(SameTokenSource)
        .base_url(&server.uri())
        .build()
        .unwrap();

    let err = client.daily_sleep().list(NOVEMBER).all().await.unwrap_err();

    assert!(matches!(err, Error::Unauthorized { .. }), "{err:?}");
    assert_eq!(requests(&server).await.len(), 1);
}

struct FailingSource;

impl TokenSource for FailingSource {
    async fn access_token(&self) -> ouraring::Result<AccessToken> {
        Err(Error::token_source("token file is unreadable"))
    }
}

#[tokio::test]
async fn token_source_failures_are_reported_without_a_request() {
    let server = MockServer::start().await;
    let client = Client::builder()
        .token_source(FailingSource)
        .base_url(&server.uri())
        .build()
        .unwrap();
    let err = client.raw().get("/v2/x", &[]).await.unwrap_err();
    assert!(matches!(err, Error::TokenSource { .. }), "{err:?}");
    assert!(err.to_string().contains("token file is unreadable"));
    assert!(requests(&server).await.is_empty());
}

// --- status mapping ---

#[tokio::test]
async fn statuses_map_to_error_variants() {
    let server = MockServer::start().await;
    for (status, detail) in [(400, "bad"), (403, "no scope"), (404, "missing")] {
        Mock::given(path(format!("/status/{status}")))
            .respond_with(status_with_detail(status, detail))
            .mount(&server)
            .await;
    }
    Mock::given(path("/status/422"))
        .respond_with(ResponseTemplate::new(422).set_body_json(json!({
            "detail": [{
                "type": "date_from_datetime_parsing",
                "loc": ["query", "start_date"],
                "msg": "Input should be a valid date",
                "input": "yesterday",
                "ctx": {"error": "invalid character in year"}
            }]
        })))
        .mount(&server)
        .await;
    Mock::given(path("/status/500"))
        .respond_with(ResponseTemplate::new(500).set_body_string("Internal Server Error"))
        .mount(&server)
        .await;
    let raw = client(&server).raw();

    let err = raw.get("/status/400", &[]).await.unwrap_err();
    assert!(
        matches!(&err, Error::BadRequest { detail, .. } if detail == "bad"),
        "{err:?}"
    );
    let err = raw.get("/status/403", &[]).await.unwrap_err();
    assert!(
        matches!(&err, Error::Forbidden { detail, credentials: CredentialKind::AccessToken, .. } if detail == "no scope"),
        "{err:?}"
    );
    let err = raw.get("/status/404", &[]).await.unwrap_err();
    assert!(
        matches!(&err, Error::NotFound { detail, .. } if detail == "missing"),
        "{err:?}"
    );
    let err = raw.get("/status/422", &[]).await.unwrap_err();
    let Error::Validation { errors, .. } = &err else {
        panic!("{err:?}");
    };
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].kind, "date_from_datetime_parsing");
    assert_eq!(errors[0].loc, ["query", "start_date"]);
    assert_eq!(errors[0].msg, "Input should be a valid date");
    let err = raw.get("/status/500", &[]).await.unwrap_err();
    assert!(
        matches!(&err, Error::Api { status: 500, body, .. } if body == "Internal Server Error"),
        "{err:?}"
    );
    assert_eq!(err.status(), Some(500));
}

// --- 429 and retries ---

fn rate_limited(retry_after: &str) -> ResponseTemplate {
    ResponseTemplate::new(429)
        .insert_header("Retry-After", retry_after)
        .insert_header("X-RateLimit-Limit", "5000")
        .insert_header("X-RateLimit-Window", "300")
        .insert_header("X-RateLimit-Reset", "1798761600")
        .insert_header("X-RateLimit-Tier", "token")
        .set_body_json(json!({ "detail": "Too Many Requests" }))
}

#[tokio::test]
async fn rate_limit_is_retried_after_the_requested_wait() {
    let server = MockServer::start().await;
    Mock::given(path(SLEEP_PATH))
        .respond_with(rate_limited("0"))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(path(SLEEP_PATH))
        .respond_with(sleep_page(&["a"], None))
        .mount(&server)
        .await;

    let days = client(&server)
        .daily_sleep()
        .list(NOVEMBER)
        .all()
        .await
        .unwrap();

    assert_eq!(days.len(), 1);
    assert_eq!(requests(&server).await.len(), 2);
}

#[tokio::test]
async fn rate_limit_beyond_max_retries_reports_all_headers() {
    let server = MockServer::start().await;
    Mock::given(path(SLEEP_PATH))
        .respond_with(rate_limited("0"))
        .mount(&server)
        .await;

    let err = client(&server)
        .daily_sleep()
        .list(NOVEMBER)
        .all()
        .await
        .unwrap_err();

    let Error::RateLimited {
        retry_after,
        limit,
        window,
        reset,
        tier,
        ..
    } = &err
    else {
        panic!("{err:?}");
    };
    assert_eq!(*retry_after, Some(Duration::ZERO));
    assert_eq!(*limit, Some(5000));
    assert_eq!(*window, Some(Duration::from_secs(300)));
    assert_eq!(*reset, Some(Timestamp::from_second(1_798_761_600).unwrap()));
    assert_eq!(tier.as_deref(), Some("token"));
    // The default policy retries once: 1 request + 1 retry.
    assert_eq!(requests(&server).await.len(), 2);
}

#[tokio::test]
async fn rate_limit_with_a_long_wait_is_not_retried() {
    let server = MockServer::start().await;
    Mock::given(path(SLEEP_PATH))
        .respond_with(rate_limited("61"))
        .mount(&server)
        .await;

    let err = client(&server)
        .daily_sleep()
        .list(NOVEMBER)
        .all()
        .await
        .unwrap_err();

    assert_eq!(err.retry_after(), Some(Duration::from_secs(61)));
    assert_eq!(requests(&server).await.len(), 1);
}

#[tokio::test]
async fn rate_limit_without_retry_after_is_not_retried() {
    let server = MockServer::start().await;
    Mock::given(path(SLEEP_PATH))
        .respond_with(ResponseTemplate::new(429))
        .mount(&server)
        .await;

    let err = client(&server)
        .daily_sleep()
        .list(NOVEMBER)
        .all()
        .await
        .unwrap_err();

    assert!(
        matches!(
            err,
            Error::RateLimited {
                retry_after: None,
                ..
            }
        ),
        "{err:?}"
    );
    assert_eq!(requests(&server).await.len(), 1);
}

#[tokio::test]
async fn retry_policy_none_never_retries() {
    let server = MockServer::start().await;
    Mock::given(path(SLEEP_PATH))
        .respond_with(rate_limited("0"))
        .mount(&server)
        .await;
    let client = Client::builder()
        .access_token("test-token")
        .base_url(&server.uri())
        .retry(RetryPolicy::none())
        .build()
        .unwrap();

    let err = client.daily_sleep().list(NOVEMBER).all().await.unwrap_err();

    assert!(matches!(err, Error::RateLimited { .. }), "{err:?}");
    assert_eq!(requests(&server).await.len(), 1);
}

#[tokio::test]
async fn retry_policy_allows_more_retries() {
    let server = MockServer::start().await;
    Mock::given(path(SLEEP_PATH))
        .respond_with(rate_limited("0"))
        .mount(&server)
        .await;
    let client = Client::builder()
        .access_token("test-token")
        .base_url(&server.uri())
        .retry(RetryPolicy::default().with_max_retries(3))
        .build()
        .unwrap();

    client.daily_sleep().list(NOVEMBER).all().await.unwrap_err();

    assert_eq!(requests(&server).await.len(), 4);
}

// --- headers ---

#[tokio::test]
async fn default_user_agent_and_bearer_token_are_sent() {
    let server = MockServer::start().await;
    Mock::given(path(SLEEP_PATH))
        .respond_with(empty_page())
        .mount(&server)
        .await;
    client(&server)
        .daily_sleep()
        .list(NOVEMBER)
        .all()
        .await
        .unwrap();
    let requests = requests(&server).await;
    assert_eq!(
        header(&requests[0], "user-agent"),
        concat!("ouraring/", env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(header(&requests[0], "authorization"), "Bearer test-token");
}

#[tokio::test]
async fn user_agent_can_be_overridden() {
    let server = MockServer::start().await;
    Mock::given(path(SLEEP_PATH))
        .respond_with(empty_page())
        .mount(&server)
        .await;
    let client = Client::builder()
        .access_token("test-token")
        .base_url(&server.uri())
        .user_agent("my-app/1.0")
        .build()
        .unwrap();
    client.daily_sleep().list(NOVEMBER).all().await.unwrap();
    assert_eq!(
        header(&requests(&server).await[0], "user-agent"),
        "my-app/1.0"
    );
}

// --- decoding ---

#[tokio::test]
async fn decode_errors_name_the_path_but_not_the_body() {
    let server = MockServer::start().await;
    let mut bad = sleep_doc("private-health-marker");
    bad["contributors"]["timing"] = json!("not-a-number");
    Mock::given(path(SLEEP_PATH))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "data": [sleep_doc("ok"), bad], "next_token": null })),
        )
        .mount(&server)
        .await;

    let err = client(&server)
        .daily_sleep()
        .list(NOVEMBER)
        .all()
        .await
        .unwrap_err();

    let Error::Decode { path, .. } = &err else {
        panic!("{err:?}");
    };
    assert_eq!(path, "data[1].contributors.timing");
    for rendered in [err.to_string(), format!("{err:?}")] {
        assert!(
            rendered.contains("data[1].contributors.timing"),
            "{rendered}"
        );
        assert!(!rendered.contains("private-health-marker"), "{rendered}");
    }
}

/// Every message `error` can produce: `Display`, both `Debug` forms, and
/// each message along the `source()` chain.
fn everything_printed(error: &Error) -> Vec<String> {
    let mut printed = vec![
        error.to_string(),
        format!("{error:?}"),
        format!("{error:#?}"),
    ];
    let mut next = std::error::Error::source(error);
    while let Some(cause) = next {
        printed.push(cause.to_string());
        printed.push(format!("{cause:?}"));
        next = cause.source();
    }
    printed
}

#[tokio::test]
async fn decode_errors_never_show_the_value_that_failed() {
    use ouraring::{DecodeReason, JsonKind};

    const CANARY_STRING: &str = "CANARY-7f3a";
    const CANARY_INTEGER: &str = "424242";
    const CANARY_FLOAT: &str = "4242.75";
    const CANARY_DATE: &str = "1999-13-42";
    const CANARY_TIMESTAMP: &str = "2026-11-01T99:42:00+09:00";
    // `DecodeReason::InvalidType` is `#[non_exhaustive]`, so it is matched,
    // not built.
    type Expect = fn(&DecodeReason) -> bool;
    let with_field = |field: &str, value: Value| {
        let mut doc = sleep_doc("ok");
        doc[field] = value;
        doc
    };
    let mut missing_day = sleep_doc(CANARY_STRING);
    missing_day.as_object_mut().unwrap().remove("day");
    let page = |doc: Value| json!({ "data": [doc], "next_token": null }).to_string();
    let cases: Vec<(String, &str, Expect, &str)> = vec![
        (
            page(with_field("score", json!(CANARY_STRING))),
            CANARY_STRING,
            |r| {
                matches!(
                    r,
                    DecodeReason::InvalidType {
                        expected: JsonKind::Integer,
                        found: JsonKind::String,
                        ..
                    }
                )
            },
            "data[0].score",
        ),
        (
            page(with_field("id", json!(424_242))),
            CANARY_INTEGER,
            |r| {
                matches!(
                    r,
                    DecodeReason::InvalidType {
                        expected: JsonKind::String,
                        found: JsonKind::Integer,
                        ..
                    }
                )
            },
            "data[0].id",
        ),
        (
            page(with_field("score", json!(4242.75))),
            CANARY_FLOAT,
            |r| {
                matches!(
                    r,
                    DecodeReason::InvalidType {
                        expected: JsonKind::Integer,
                        found: JsonKind::Number,
                        ..
                    }
                )
            },
            "data[0].score",
        ),
        (
            page(with_field("day", json!(CANARY_DATE))),
            CANARY_DATE,
            |r| *r == DecodeReason::Unparseable,
            "data[0].day",
        ),
        (
            page(with_field("timestamp", json!(CANARY_TIMESTAMP))),
            CANARY_TIMESTAMP,
            |r| *r == DecodeReason::Unparseable,
            "data[0].timestamp",
        ),
        (
            page(missing_day),
            CANARY_STRING,
            |r| *r == DecodeReason::MissingField,
            "data[0].day",
        ),
        (
            format!(r#"{{"data": [{{"id": "{CANARY_STRING}"#),
            CANARY_STRING,
            |r| *r == DecodeReason::Truncated,
            "data[0].id",
        ),
    ];

    for (body, canary, expected_reason, expected_path) in cases {
        let server = MockServer::start().await;
        Mock::given(path(SLEEP_PATH))
            .respond_with(ResponseTemplate::new(200).set_body_raw(body.clone(), "application/json"))
            .mount(&server)
            .await;
        let err = within_test_timeout(client(&server).daily_sleep().list(NOVEMBER).all())
            .await
            .unwrap_err();

        for printed in everything_printed(&err) {
            assert!(!printed.contains(canary), "{body} leaked into: {printed}");
        }
        let Error::Decode {
            path, reason: got, ..
        } = &err
        else {
            panic!("{body}: {err:?}");
        };
        assert_eq!(path, expected_path, "{body}");
        assert!(expected_reason(got), "{body}: {got:?}");
        assert!(err.to_string().contains(&got.to_string()), "{err}");
    }
}

// --- sandbox and raw ---

#[tokio::test]
async fn sandbox_mode_uses_the_sandbox_prefix_for_typed_endpoints_only() {
    let server = MockServer::start().await;
    Mock::given(path("/v2/sandbox/usercollection/daily_sleep"))
        .respond_with(empty_page())
        .mount(&server)
        .await;
    Mock::given(path("/v2/usercollection/daily_sleep"))
        .respond_with(empty_page())
        .mount(&server)
        .await;
    let client = Client::builder()
        .sandbox(true)
        .base_url(&server.uri())
        .build()
        .unwrap();

    client.daily_sleep().list(NOVEMBER).all().await.unwrap();
    client
        .raw()
        .get("/v2/usercollection/daily_sleep", &[])
        .await
        .unwrap();

    let requests = requests(&server).await;
    assert_eq!(
        requests[0].url.path(),
        "/v2/sandbox/usercollection/daily_sleep"
    );
    assert_eq!(requests[1].url.path(), "/v2/usercollection/daily_sleep");
    // Sandbox mode without a token source still sends some bearer token.
    assert_eq!(header(&requests[0], "authorization"), "Bearer sandbox");
}

#[tokio::test]
async fn raw_get_returns_json_and_sends_the_query() {
    let server = MockServer::start().await;
    Mock::given(path("/v2/usercollection/personal_info"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "id": "me", "age": 40 })))
        .mount(&server)
        .await;
    let body = client(&server)
        .raw()
        .get("/v2/usercollection/personal_info", &[("fields", "age")])
        .await
        .unwrap();
    assert_eq!(body, json!({ "id": "me", "age": 40 }));
    assert_eq!(
        query_of(&requests(&server).await[0]),
        pairs(&[("fields", "age")])
    );
}

#[tokio::test]
async fn raw_list_follows_next_token() {
    let server = MockServer::start().await;
    Mock::given(path("/v2/usercollection/tag"))
        .and(query_param_is_missing("next_token"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "data": [1, 2], "next_token": "n" })),
        )
        .mount(&server)
        .await;
    Mock::given(path("/v2/usercollection/tag"))
        .and(query_param("next_token", "n"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "data": [3], "next_token": null })),
        )
        .mount(&server)
        .await;
    let items = within_test_timeout(
        client(&server)
            .raw()
            .list("/v2/usercollection/tag", &[("start_date", "2026-11-01")])
            .all(),
    )
    .await
    .unwrap();
    assert_eq!(items, [json!(1), json!(2), json!(3)]);
    let queries: Vec<_> = requests(&server).await.iter().map(query_of).collect();
    assert_eq!(
        queries,
        [
            pairs(&[("start_date", "2026-11-01")]),
            pairs(&[("start_date", "2026-11-01"), ("next_token", "n")]),
        ]
    );
}

#[tokio::test]
async fn raw_rejects_paths_that_could_leave_the_base_url() {
    let server = MockServer::start().await;
    let raw = client(&server).raw();
    let err = raw.get("@evil.example/v2", &[]).await.unwrap_err();
    assert!(matches!(err, Error::InvalidArgument { .. }), "{err:?}");
    let err = raw.list("/v2?x=1", &[]).all().await.unwrap_err();
    assert!(matches!(err, Error::InvalidArgument { .. }), "{err:?}");
    let err = raw.get_as::<Value>("/v2?x=1", &[]).await.unwrap_err();
    assert!(matches!(err, Error::InvalidArgument { .. }), "{err:?}");
    let err = raw
        .list_as::<Value>("/v2?x=1", &[])
        .all()
        .await
        .unwrap_err();
    assert!(matches!(err, Error::InvalidArgument { .. }), "{err:?}");
    assert!(requests(&server).await.is_empty());
}

#[derive(Debug, PartialEq, serde::Deserialize)]
struct OwnTag {
    id: String,
    score: u8,
}

#[tokio::test]
async fn raw_get_as_and_list_as_decode_into_the_callers_type() {
    let server = MockServer::start().await;
    Mock::given(path("/v2/usercollection/tag/t1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "id": "t1", "score": 7 })))
        .mount(&server)
        .await;
    Mock::given(path("/v2/usercollection/tag"))
        .and(query_param_is_missing("next_token"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "data": [{ "id": "a", "score": 1 }], "next_token": "n" })),
        )
        .mount(&server)
        .await;
    Mock::given(path("/v2/usercollection/tag"))
        .and(query_param("next_token", "n"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "data": [{ "id": "b", "score": 2 }], "next_token": null })),
        )
        .mount(&server)
        .await;
    let raw = client(&server).raw();
    let one: OwnTag = raw
        .get_as("/v2/usercollection/tag/t1", &[("fields", "score")])
        .await
        .unwrap();
    assert_eq!(
        one,
        OwnTag {
            id: "t1".to_owned(),
            score: 7
        }
    );
    let all = within_test_timeout(raw.list_as::<OwnTag>("/v2/usercollection/tag", &[]).all())
        .await
        .unwrap();
    let ids: Vec<&str> = all.iter().map(|tag| tag.id.as_str()).collect();
    assert_eq!(ids, ["a", "b"]);
    assert_eq!(
        query_of(&requests(&server).await[0]),
        pairs(&[("fields", "score")])
    );
}

#[tokio::test]
async fn raw_list_as_reports_where_the_callers_type_did_not_fit() {
    let server = MockServer::start().await;
    Mock::given(path("/v2/usercollection/tag"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(
                json!({ "data": [{ "id": "a", "score": 300 }], "next_token": null }),
            ),
        )
        .mount(&server)
        .await;
    let err = client(&server)
        .raw()
        .list_as::<OwnTag>("/v2/usercollection/tag", &[])
        .all()
        .await
        .unwrap_err();
    match err {
        Error::Decode { path, .. } => assert_eq!(path, "data[0].score"),
        other => panic!("{other:?}"),
    }
}
