//! Webhook subscription management against a local mock server (no network).

use std::time::Duration;

use ouraring::webhook::{
    Admin, CreateSubscription, DataType, Operation, Subscription, UpdateSubscription,
};
use ouraring::{ClientSecret, CredentialKind, Error};
use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

const ID: &str = "5d3fe17b-f880-4d93-b9b6-afbfb76c1e78";
const CLIENT_ID: &str = "my-client-id";
const CLIENT_SECRET: &str = "very-secret-client";
const USER_AGENT: &str = "webhook-test/1.0";
/// Requests to the local mock server answer at once; anything slower is a bug.
const TEST_TIMEOUT: Duration = Duration::from_secs(5);

fn admin(server: &MockServer) -> Admin {
    Admin::new(CLIENT_ID, ClientSecret::new(CLIENT_SECRET))
        .with_user_agent(USER_AGENT)
        .with_timeout(TEST_TIMEOUT)
        .with_base_url(&server.uri())
        .expect("the mock server's URI is valid")
}

fn subscription_json() -> Value {
    json!({
        "id": ID,
        "callback_url": "https://example.com/hook",
        "event_type": "update",
        "data_type": "daily_sleep",
        "expiration_time": "2026-12-31T00:00:00Z"
    })
}

fn assert_is_subscription(subscription: &Subscription) {
    assert_eq!(subscription.id, ID);
    assert_eq!(subscription.callback_url, "https://example.com/hook");
    assert_eq!(subscription.event_type, Operation::Update);
    assert_eq!(subscription.data_type, DataType::DailySleep);
    assert_eq!(
        subscription.expiration_time,
        "2026-12-31T00:00:00Z".parse::<jiff::Timestamp>().unwrap()
    );
    assert!(subscription.extra().is_empty());
}

async fn mount(server: &MockServer, http_method: &str, at: &str, response: ResponseTemplate) {
    Mock::given(method(http_method))
        .and(path(at))
        .respond_with(response)
        .mount(server)
        .await;
}

async fn only_request(server: &MockServer) -> Request {
    let mut requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1, "expected exactly one request");
    requests.pop().unwrap()
}

/// Checks what every request must carry: both credentials, the user agent,
/// and no bearer token.
fn assert_authenticated(request: &Request) {
    let header = |name: &str| {
        request
            .headers
            .get(name)
            .unwrap_or_else(|| panic!("no {name} header"))
            .to_str()
            .unwrap()
            .to_owned()
    };
    assert_eq!(header("x-client-id"), CLIENT_ID);
    assert_eq!(header("x-client-secret"), CLIENT_SECRET);
    assert_eq!(header("user-agent"), USER_AGENT);
    assert!(request.headers.get("authorization").is_none());
}

fn assert_no_body(request: &Request) {
    assert!(request.body.is_empty(), "unexpected body");
    assert!(request.headers.get("content-type").is_none());
}

fn assert_json_body(request: &Request, expected: Value) {
    assert_eq!(
        request.headers.get("content-type").unwrap(),
        "application/json"
    );
    let body: Value = serde_json::from_slice(&request.body).unwrap();
    assert_eq!(body, expected);
}

#[tokio::test]
async fn list_gets_the_collection() {
    let server = MockServer::start().await;
    mount(
        &server,
        "GET",
        "/v2/webhook/subscription",
        ResponseTemplate::new(200).set_body_json(json!([subscription_json()])),
    )
    .await;

    let subscriptions = admin(&server).list().await.unwrap();

    assert_eq!(subscriptions.len(), 1);
    assert_is_subscription(&subscriptions[0]);
    let request = only_request(&server).await;
    assert_authenticated(&request);
    assert_no_body(&request);
    assert_eq!(request.url.query(), None);
}

#[tokio::test]
async fn create_accepts_an_expiration_time_without_offset_as_utc() {
    // Oura's spec says only `format: date-time`; a FastAPI-style naive
    // value must not turn a successful create into a decode error.
    let server = MockServer::start().await;
    let mut body = subscription_json();
    body["expiration_time"] = json!("2026-12-31T00:00:00.000000");
    mount(
        &server,
        "POST",
        "/v2/webhook/subscription",
        ResponseTemplate::new(201).set_body_json(body),
    )
    .await;

    let subscription = admin(&server)
        .create(&CreateSubscription::new(
            "https://example.com/hook",
            "verify-me",
            Operation::Update,
            DataType::DailySleep,
        ))
        .await
        .unwrap();

    assert_is_subscription(&subscription);
}

#[tokio::test]
async fn create_posts_the_request_body() {
    let server = MockServer::start().await;
    mount(
        &server,
        "POST",
        "/v2/webhook/subscription",
        ResponseTemplate::new(201).set_body_json(subscription_json()),
    )
    .await;

    let subscription = admin(&server)
        .create(&CreateSubscription::new(
            "https://example.com/hook",
            "verify-me",
            Operation::Update,
            DataType::DailySleep,
        ))
        .await
        .unwrap();

    assert_is_subscription(&subscription);
    let request = only_request(&server).await;
    assert_authenticated(&request);
    assert_json_body(
        &request,
        json!({
            "callback_url": "https://example.com/hook",
            "verification_token": "verify-me",
            "event_type": "update",
            "data_type": "daily_sleep"
        }),
    );
}

#[tokio::test]
async fn get_fetches_one_subscription() {
    let server = MockServer::start().await;
    mount(
        &server,
        "GET",
        &format!("/v2/webhook/subscription/{ID}"),
        ResponseTemplate::new(200).set_body_json(subscription_json()),
    )
    .await;

    let subscription = admin(&server).get(ID).await.unwrap();

    assert_is_subscription(&subscription);
    let request = only_request(&server).await;
    assert_authenticated(&request);
    assert_no_body(&request);
}

#[tokio::test]
async fn update_puts_only_the_fields_set() {
    let server = MockServer::start().await;
    mount(
        &server,
        "PUT",
        &format!("/v2/webhook/subscription/{ID}"),
        ResponseTemplate::new(200).set_body_json(subscription_json()),
    )
    .await;
    let admin = admin(&server);

    let subscription = admin
        .update(
            ID,
            &UpdateSubscription::new("verify-me").with_callback_url("https://example.com/hook"),
        )
        .await
        .unwrap();
    assert_is_subscription(&subscription);
    admin
        .update(
            ID,
            &UpdateSubscription::new("verify-me")
                .with_callback_url("https://example.com/new")
                .with_event_type(Operation::Delete)
                .with_data_type(DataType::Workout),
        )
        .await
        .unwrap();

    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 2);
    for request in &requests {
        assert_authenticated(request);
    }
    assert_json_body(
        &requests[0],
        json!({"verification_token": "verify-me", "callback_url": "https://example.com/hook"}),
    );
    assert_json_body(
        &requests[1],
        json!({
            "verification_token": "verify-me",
            "callback_url": "https://example.com/new",
            "event_type": "delete",
            "data_type": "workout"
        }),
    );
}

#[tokio::test]
async fn renew_puts_without_a_body() {
    let server = MockServer::start().await;
    mount(
        &server,
        "PUT",
        &format!("/v2/webhook/subscription/renew/{ID}"),
        ResponseTemplate::new(200).set_body_json(subscription_json()),
    )
    .await;

    let subscription = admin(&server).renew(ID).await.unwrap();

    assert_is_subscription(&subscription);
    let request = only_request(&server).await;
    assert_authenticated(&request);
    assert_no_body(&request);
}

#[tokio::test]
async fn delete_accepts_an_empty_204() {
    let server = MockServer::start().await;
    mount(
        &server,
        "DELETE",
        &format!("/v2/webhook/subscription/{ID}"),
        ResponseTemplate::new(204),
    )
    .await;

    admin(&server).delete(ID).await.unwrap();

    let request = only_request(&server).await;
    assert_authenticated(&request);
    assert_no_body(&request);
}

#[tokio::test]
async fn unknown_fields_and_values_do_not_break_parsing() {
    let server = MockServer::start().await;
    let mut body = subscription_json();
    body["data_type"] = json!("heartrate");
    body["status"] = json!("active");
    mount(
        &server,
        "GET",
        &format!("/v2/webhook/subscription/{ID}"),
        ResponseTemplate::new(200).set_body_json(body),
    )
    .await;

    let subscription = admin(&server).get(ID).await.unwrap();

    assert!(
        matches!(&subscription.data_type, DataType::Unknown(v) if v.as_str() == "heartrate"),
        "{:?}",
        subscription.data_type
    );
    assert_eq!(subscription.extra()["status"], "active");
}

/// A response and the check its error must pass.
type ErrorCase = (ResponseTemplate, fn(&Error) -> bool);

#[tokio::test]
async fn error_statuses_map_to_errors() {
    let path = format!("/v2/webhook/subscription/{ID}");
    let cases: Vec<ErrorCase> = vec![
        (
            // What Oura answered to a GET without credentials on 2026-12-05.
            ResponseTemplate::new(401).set_body_json(
                json!({"detail": "Missing x-client-id or x-client-secret headers."}),
            ),
            |e| {
                matches!(e, Error::Unauthorized { detail, credentials: CredentialKind::ClientCredentials, .. }
                    if detail == "Missing x-client-id or x-client-secret headers.")
            },
        ),
        (
            ResponseTemplate::new(403).set_body_raw(
                r#"{"detail":"Webhook with specified id does not exist."}"#,
                "application/json",
            ),
            |e| matches!(e, Error::Forbidden { detail, credentials: CredentialKind::ClientCredentials, .. } if detail.contains("does not exist")),
        ),
        (
            ResponseTemplate::new(404).set_body_json(json!({"detail": "Not Found"})),
            |e| matches!(e, Error::NotFound { detail, .. } if detail == "Not Found"),
        ),
        (
            ResponseTemplate::new(422).set_body_json(json!({"detail": [
                {"type": "missing", "loc": ["body", "verification_token"], "msg": "Field required"}
            ]})),
            |e| {
                matches!(e, Error::Validation { errors, .. }
                    if errors.len() == 1 && errors[0].loc == ["body", "verification_token"])
            },
        ),
        (
            ResponseTemplate::new(429)
                .insert_header("retry-after", "1")
                .insert_header("x-ratelimit-tier", "client"),
            |e| {
                matches!(e, Error::RateLimited { retry_after, tier, .. }
                    if *retry_after == Some(Duration::from_secs(1)) && tier.as_deref() == Some("client"))
            },
        ),
        (
            ResponseTemplate::new(500).set_body_string("boom"),
            |e| matches!(e, Error::Api { status: 500, body, .. } if body == "boom"),
        ),
    ];
    for (response, expected) in cases {
        let server = MockServer::start().await;
        mount(&server, "GET", &path, response).await;

        let err = admin(&server).get(ID).await.unwrap_err();

        assert!(expected(&err), "{err:?}");
        assert!(!err.to_string().contains(CLIENT_SECRET), "{err}");
        // 429 is not retried.
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
    }
}

#[tokio::test]
async fn invalid_ids_send_no_request() {
    let server = MockServer::start().await;
    let admin = admin(&server);
    let update = UpdateSubscription::new("verify-me");
    for id in ["", "..", "a/b", "a?b=1", "a#b", "a b", "../../oauth/token"] {
        for result in [
            admin.get(id).await.map(drop),
            admin.update(id, &update).await.map(drop),
            admin.renew(id).await.map(drop),
            admin.delete(id).await,
        ] {
            let err = result.unwrap_err();
            assert!(
                matches!(err, Error::InvalidArgument { .. }),
                "{id:?}: {err:?}"
            );
        }
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[test]
fn invalid_base_url_is_rejected_when_set() {
    let err = Admin::new(CLIENT_ID, ClientSecret::new(CLIENT_SECRET))
        .with_base_url("http://127.0.0.1:1/?x=1")
        .unwrap_err();

    assert!(matches!(err, Error::InvalidConfig { .. }), "{err:?}");
    assert!(err.to_string().contains("base URL"), "{err}");
    assert!(!err.to_string().contains(CLIENT_SECRET), "{err}");
}

#[tokio::test]
async fn base_url_path_prefix_is_kept() {
    let server = MockServer::start().await;
    mount(
        &server,
        "GET",
        "/proxy/v2/webhook/subscription",
        ResponseTemplate::new(200).set_body_json(json!([])),
    )
    .await;
    let admin = admin(&server)
        .with_base_url(&format!("{}/proxy/", server.uri()))
        .unwrap();

    assert!(admin.list().await.unwrap().is_empty());
}

#[test]
fn debug_shows_no_secret() {
    let admin = Admin::new(CLIENT_ID, ClientSecret::new(CLIENT_SECRET));
    let create = CreateSubscription::new(
        "https://example.com/hook",
        "very-secret-verification",
        Operation::Create,
        DataType::Tag,
    );
    let update = UpdateSubscription::new("very-secret-verification");
    for debug in [
        format!("{admin:?}"),
        format!("{create:?}"),
        format!("{update:?}"),
    ] {
        assert!(!debug.contains("very-secret"), "{debug}");
    }
}
