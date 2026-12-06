//! Every endpoint in `ENDPOINTS` has a typed `Client` method that requests
//! its path and decodes its response (local mock server, no network).

mod common;
mod typed_calls;

use std::path::PathBuf;

use jiff::civil::date;
use ouraring::{Client, DateRange, ENDPOINTS, Error, Pages};
use serde::de::DeserializeOwned;
use serde_json::json;
use wiremock::matchers::{method, path, query_param, query_param_is_missing};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

use common::within_test_timeout;
use typed_calls::call_typed_method;

const PREFIX: &str = "/v2/usercollection";

fn client(server: &MockServer) -> Client {
    Client::builder()
        .access_token("test-token")
        .base_url(&server.uri())
        .build()
        .unwrap()
}

fn fixture(file: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(file);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The recorded response for an endpoint: the sandbox list fixture, or the
/// hand-written one for `personal_info`, which the sandbox lacks.
fn response_for(name: &str) -> String {
    match name {
        "personal_info" => fixture("personal_info_spec.json"),
        _ => fixture(&format!("sandbox/{name}_list.json")),
    }
}

/// A range that holds the day of every fixture document.
fn every_fixture_day() -> DateRange {
    DateRange::new(date(2000, 1, 1), date(2100, 1, 1))
}

async fn count<T: DeserializeOwned>(pages: Pages<T>) -> usize {
    within_test_timeout(pages.all()).await.unwrap().len()
}

#[tokio::test]
async fn every_endpoint_has_a_typed_method_for_its_path() {
    let server = MockServer::start().await;
    for endpoint in ENDPOINTS {
        Mock::given(method("GET"))
            .and(path(format!("{PREFIX}/{}", endpoint.name)))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_raw(response_for(endpoint.name), "application/json"),
            )
            .mount(&server)
            .await;
    }
    let client = client(&server);
    for endpoint in ENDPOINTS {
        // Wide enough that nothing is filtered: some fixtures are not dated
        // in November 2026.
        let decoded = call_typed_method(&client, endpoint.name, every_fixture_day())
            .await
            .unwrap_or_else(|e| panic!("{}: {e}", endpoint.name));
        assert!(decoded > 0, "{}: decoded nothing", endpoint.name);
        let requests = server.received_requests().await.unwrap();
        assert_eq!(
            requests.last().unwrap().url.path(),
            format!("{PREFIX}/{}", endpoint.name),
            "the typed method for {} requested the wrong path",
            endpoint.name
        );
    }
    assert_eq!(
        server.received_requests().await.unwrap().len(),
        ENDPOINTS.len()
    );
}

#[tokio::test]
async fn personal_info_is_refused_in_sandbox_mode_without_a_request() {
    let server = MockServer::start().await;
    let client = Client::builder()
        .sandbox(true)
        .base_url(&server.uri())
        .build()
        .unwrap();
    let err = client.personal_info().await.unwrap_err();
    assert!(matches!(err, Error::InvalidArgument { .. }), "{err:?}");
    assert!(err.to_string().contains("sandbox"), "{err}");
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn personal_info_decodes_every_field() {
    let server = MockServer::start().await;
    Mock::given(path(format!("{PREFIX}/personal_info")))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_raw(fixture("personal_info_spec.json"), "application/json"),
        )
        .mount(&server)
        .await;
    let info = client(&server).personal_info().await.unwrap();
    assert_eq!(info.id, "8f9a5221-639e-4a85-81cb-4065ef23f979");
    assert_eq!(info.age, Some(31));
    assert_eq!(info.weight, Some(74.8));
    assert_eq!(info.height, Some(1.8));
    assert_eq!(info.biological_sex.as_deref(), Some("female"));
    assert_eq!(info.email.as_deref(), Some("example@example.com"));
    assert!(info.extra().is_empty());
}

fn ring(id: &str) -> serde_json::Value {
    json!({
        "id": id, "color": "glossy_black", "design": "horizon", "firmware_version": "1.2.3",
        "hardware_type": "gen3", "set_up_at": "2026-12-04T00:00:00.000+00:00", "size": 12
    })
}

#[tokio::test]
async fn listing_sends_no_range_and_follows_next_token() {
    let server = MockServer::start().await;
    let ring_path = format!("{PREFIX}/ring_configuration");
    Mock::given(path(&ring_path))
        .and(query_param_is_missing("next_token"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"data": [ring("a")], "next_token": "t1"})),
        )
        .mount(&server)
        .await;
    Mock::given(path(&ring_path))
        .and(query_param("next_token", "t1"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"data": [ring("b")], "next_token": null})),
        )
        .mount(&server)
        .await;

    let rings = within_test_timeout(client(&server).ring_configuration().list().all())
        .await
        .unwrap();

    let ids: Vec<&str> = rings.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, ["a", "b"]);
    let queries: Vec<Option<String>> = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .map(|r: &Request| r.url.query().map(str::to_owned))
        .collect();
    assert_eq!(queries, [None, Some("next_token=t1".to_owned())]);
}

#[tokio::test]
async fn listing_gets_one_document_by_id() {
    let server = MockServer::start().await;
    Mock::given(path(format!("{PREFIX}/ring_configuration/ring-1")))
        .respond_with(ResponseTemplate::new(200).set_body_json(ring("ring-1")))
        .mount(&server)
        .await;
    let ring = client(&server)
        .ring_configuration()
        .get("ring-1")
        .await
        .unwrap();
    assert_eq!(ring.id, "ring-1");
}

#[tokio::test]
async fn listing_rejects_a_bad_id_without_a_request() {
    let server = MockServer::start().await;
    let err = client(&server)
        .ring_configuration()
        .get("../personal_info")
        .await
        .unwrap_err();
    assert!(matches!(err, Error::InvalidArgument { .. }), "{err:?}");
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn sandbox_mode_uses_the_sandbox_prefix_for_every_list() {
    let server = MockServer::start().await;
    Mock::given(path("/v2/sandbox/usercollection/vO2_max"))
        .respond_with(
            ResponseTemplate::new(200).set_body_raw(response_for("vO2_max"), "application/json"),
        )
        .mount(&server)
        .await;
    Mock::given(path("/v2/sandbox/usercollection/ring_configuration"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_raw(response_for("ring_configuration"), "application/json"),
        )
        .mount(&server)
        .await;
    let client = Client::builder()
        .sandbox(true)
        .base_url(&server.uri())
        .build()
        .unwrap();
    assert!(count(client.vo2_max().list(every_fixture_day())).await > 0);
    assert!(count(client.ring_configuration().list()).await > 0);
}
