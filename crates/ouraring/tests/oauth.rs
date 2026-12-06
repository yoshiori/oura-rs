//! OAuth token requests against a local mock server, and the file token
//! store against a temporary directory (no network).

use std::time::Duration;

use jiff::{SignedDuration, Timestamp};
use ouraring::oauth::{App, FileTokenStore, PkceVerifier, RefreshToken, TokenSet, TokenStore};
use ouraring::{AccessToken, ClientSecret, Error, OAuthErrorCode};
use serde_json::json;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

const TOKEN_PATH: &str = "/oauth/token";
const REVOKE_PATH: &str = "/oauth/revoke";
const REDIRECT_URI: &str = "http://localhost:8080/callback";

fn app(server: &MockServer) -> App {
    let uri = server.uri();
    App::new(
        "client-id",
        ClientSecret::new("client-secret"),
        REDIRECT_URI,
    )
    .with_user_agent("oauth-test/1.0")
    .with_endpoints(
        &format!("{uri}/oauth/authorize"),
        &format!("{uri}{TOKEN_PATH}"),
        &format!("{uri}{REVOKE_PATH}"),
    )
    .expect("valid test endpoints")
}

fn token_response() -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({
        "access_token": "new-access",
        "token_type": "bearer",
        "expires_in": 86400,
        "refresh_token": "new-refresh",
        "scope": "deprecated and ignored"
    }))
}

fn form(request: &Request) -> Vec<(String, String)> {
    let body = std::str::from_utf8(&request.body).unwrap();
    reqwest::Url::parse(&format!("http://form/?{body}"))
        .unwrap()
        .query_pairs()
        .into_owned()
        .collect()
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

async fn only_request(server: &MockServer) -> Request {
    let mut requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1);
    requests.pop().unwrap()
}

fn assert_expires_in_a_day(tokens: &TokenSet, before: Timestamp, after: Timestamp) {
    let day = SignedDuration::from_hours(24);
    let expires_at = tokens.expires_at().unwrap();
    assert!(expires_at >= before + day && expires_at <= after + day);
}

#[tokio::test]
async fn exchange_code_posts_the_documented_form() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(TOKEN_PATH))
        .respond_with(token_response())
        .mount(&server)
        .await;
    let verifier = PkceVerifier::new("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk").unwrap();

    let before = Timestamp::now();
    let tokens = app(&server)
        .exchange_code("the code", &verifier)
        .await
        .unwrap();
    let after = Timestamp::now();

    assert_eq!(tokens.access_token(), &AccessToken::new("new-access"));
    assert_eq!(
        tokens.refresh_token(),
        Some(&RefreshToken::new("new-refresh"))
    );
    assert_expires_in_a_day(&tokens, before, after);
    let request = only_request(&server).await;
    assert_eq!(
        header(&request, "content-type"),
        "application/x-www-form-urlencoded"
    );
    assert_eq!(header(&request, "user-agent"), "oauth-test/1.0");
    assert_eq!(
        form(&request),
        pairs(&[
            ("grant_type", "authorization_code"),
            ("code", "the code"),
            ("redirect_uri", REDIRECT_URI),
            ("client_id", "client-id"),
            ("client_secret", "client-secret"),
            (
                "code_verifier",
                "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"
            ),
        ])
    );
    assert!(request.url.query().is_none());
}

#[tokio::test]
async fn refresh_posts_the_documented_form() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(TOKEN_PATH))
        .respond_with(token_response())
        .mount(&server)
        .await;

    let before = Timestamp::now();
    let tokens = app(&server)
        .refresh(&RefreshToken::new("old-refresh"))
        .await
        .unwrap();
    let after = Timestamp::now();

    assert_eq!(tokens.access_token(), &AccessToken::new("new-access"));
    assert_expires_in_a_day(&tokens, before, after);
    let request = only_request(&server).await;
    assert_eq!(header(&request, "user-agent"), "oauth-test/1.0");
    assert_eq!(
        form(&request),
        pairs(&[
            ("grant_type", "refresh_token"),
            ("refresh_token", "old-refresh"),
            ("client_id", "client-id"),
            ("client_secret", "client-secret"),
        ])
    );
}

#[tokio::test]
async fn default_user_agent_is_sent() {
    let server = MockServer::start().await;
    Mock::given(path(TOKEN_PATH))
        .respond_with(token_response())
        .mount(&server)
        .await;
    let uri = server.uri();
    App::new("id", ClientSecret::new("secret"), REDIRECT_URI)
        .with_endpoints(&uri, &format!("{uri}{TOKEN_PATH}"), &uri)
        .unwrap()
        .refresh(&RefreshToken::new("r"))
        .await
        .unwrap();
    assert_eq!(
        header(&only_request(&server).await, "user-agent"),
        concat!("ouraring/", env!("CARGO_PKG_VERSION"))
    );
}

#[tokio::test]
async fn oauth_error_bodies_become_oauth_errors() {
    let server = MockServer::start().await;
    // The body Oura returned to a probe with a dummy client on 2026-12-05.
    Mock::given(path(TOKEN_PATH))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "status": 400,
            "error": "invalid_client",
            "error_description": "Invalid client_id."
        })))
        .mount(&server)
        .await;

    let err = app(&server)
        .refresh(&RefreshToken::new("old-refresh"))
        .await
        .unwrap_err();

    assert!(
        matches!(&err, Error::OAuth { error: OAuthErrorCode::InvalidClient, description, .. }
            if description.as_deref() == Some("Invalid client_id.")),
        "{err:?}"
    );
    for rendered in [err.to_string(), format!("{err:?}")] {
        assert!(!rendered.contains("old-refresh"), "{rendered}");
        assert!(!rendered.contains("client-secret"), "{rendered}");
    }
}

#[tokio::test]
async fn non_json_error_bodies_become_api_errors() {
    let server = MockServer::start().await;
    Mock::given(path(TOKEN_PATH))
        .respond_with(ResponseTemplate::new(502).set_body_string("<html>Bad Gateway</html>"))
        .mount(&server)
        .await;

    let err = app(&server)
        .refresh(&RefreshToken::new("r"))
        .await
        .unwrap_err();

    assert!(
        matches!(&err, Error::Api { status: 502, body, .. } if body == "<html>Bad Gateway</html>"),
        "{err:?}"
    );
}

/// Nothing relies on `scope` in a token response: Oura may leave it out.
#[tokio::test]
async fn a_token_response_without_scope_is_accepted() {
    let server = MockServer::start().await;
    Mock::given(path(TOKEN_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "access_token": "new-access",
            "token_type": "bearer",
            "expires_in": 86400,
            "refresh_token": "new-refresh",
        })))
        .mount(&server)
        .await;

    let tokens = app(&server).refresh(&RefreshToken::new("r")).await.unwrap();

    assert_eq!(tokens.access_token(), &AccessToken::new("new-access"));
}

#[tokio::test]
async fn malformed_success_bodies_are_decode_errors_without_the_body() {
    let server = MockServer::start().await;
    Mock::given(path(TOKEN_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "refresh_token": "leaked-refresh",
            "expires_in": "soon"
        })))
        .mount(&server)
        .await;

    let err = app(&server)
        .refresh(&RefreshToken::new("r"))
        .await
        .unwrap_err();

    assert!(matches!(err, Error::Decode { .. }), "{err:?}");
    assert!(!format!("{err} {err:?}").contains("leaked-refresh"));
}

#[tokio::test]
async fn revoke_posts_the_access_token_as_documented() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(REVOKE_PATH))
        .respond_with(ResponseTemplate::new(200))
        .mount(&server)
        .await;

    app(&server)
        .revoke(&AccessToken::new("to-revoke"))
        .await
        .unwrap();

    let request = only_request(&server).await;
    assert_eq!(request.url.query(), Some("access_token=to-revoke"));
    assert_eq!(header(&request, "user-agent"), "oauth-test/1.0");
}

#[tokio::test]
async fn revoke_reports_a_rejected_token() {
    let server = MockServer::start().await;
    // What Oura answered to `POST /oauth/revoke?access_token=<dummy>` on 2026-12-05.
    Mock::given(path(REVOKE_PATH))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "status": 401,
            "error": "invalid_token",
            "error_description": "The access token provided is expired, revoked, malformed, or invalid for other reasons."
        })))
        .mount(&server)
        .await;

    let err = app(&server)
        .revoke(&AccessToken::new("to-revoke"))
        .await
        .unwrap_err();

    assert!(
        matches!(
            &err,
            Error::OAuth {
                error: OAuthErrorCode::InvalidToken,
                ..
            }
        ),
        "{err:?}"
    );
    let Error::OAuth { error, .. } = &err else {
        unreachable!()
    };
    assert_eq!(error.as_str(), "invalid_token");
    assert!(!format!("{err} {err:?}").contains("to-revoke"));
}

#[tokio::test]
async fn transport_errors_do_not_leak_the_revoked_token() {
    // Nothing listens on port 9 (discard) of localhost in CI.
    let app = App::new("id", ClientSecret::new("secret"), REDIRECT_URI)
        .with_endpoints(
            "http://127.0.0.1:9",
            "http://127.0.0.1:9",
            "http://127.0.0.1:9/r",
        )
        .unwrap()
        .with_timeout(Duration::from_secs(5));
    let err = app
        .revoke(&AccessToken::new("to-revoke"))
        .await
        .unwrap_err();
    assert!(matches!(err, Error::Transport { .. }), "{err:?}");
    assert!(!format!("{err} {err:?}").contains("to-revoke"));
}

// --- FileTokenStore ---

fn tokens(access: &str) -> TokenSet {
    TokenSet::new(
        AccessToken::new(access),
        Some(RefreshToken::new(format!("{access}-refresh"))),
        Some("2026-12-06T00:00:00Z".parse().unwrap()),
    )
}

fn file_names(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[tokio::test]
async fn file_store_round_trips_and_overwrites() {
    let dir = tempfile::tempdir().unwrap();
    let store = FileTokenStore::new(dir.path().join("tokens.json"));

    store.save(&tokens("first")).await.unwrap();
    assert_eq!(store.load().await.unwrap(), Some(tokens("first")));
    store.save(&tokens("second")).await.unwrap();
    assert_eq!(store.load().await.unwrap(), Some(tokens("second")));
}

#[tokio::test]
async fn file_store_reads_a_missing_file_as_nothing_stored() {
    let dir = tempfile::tempdir().unwrap();
    let store = FileTokenStore::new(dir.path().join("absent/tokens.json"));
    assert_eq!(store.load().await.unwrap(), None);
}

#[tokio::test]
async fn file_store_reports_a_corrupt_file_with_its_path_but_not_its_content() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("tokens.json");
    std::fs::write(
        &file,
        r#"{"access_token": 42, "refresh_token": "secret-in-file"}"#,
    )
    .unwrap();

    let err = FileTokenStore::new(&file).load().await.unwrap_err();

    assert!(matches!(err, Error::TokenStore { .. }), "{err:?}");
    let message = err.to_string();
    assert!(message.contains(&file.display().to_string()), "{message}");
    assert!(message.contains("delete it and log in again"), "{message}");
    assert!(!format!("{message} {err:?}").contains("secret-in-file"));
}

#[tokio::test]
async fn file_store_save_is_atomic_and_leaves_no_temporary_file() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("tokens.json");
    let store = FileTokenStore::new(&file);

    store.save(&tokens("first")).await.unwrap();
    store.save(&tokens("second")).await.unwrap();

    assert_eq!(file_names(dir.path()), ["tokens.json"]);
    let content: TokenSet = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(content, tokens("second"));
}

#[tokio::test]
async fn file_store_reports_unwritable_locations_with_the_path() {
    let dir = tempfile::tempdir().unwrap();
    let blocker = dir.path().join("not-a-dir");
    std::fs::write(&blocker, "").unwrap();
    let file = blocker.join("tokens.json");

    let err = FileTokenStore::new(&file)
        .save(&tokens("t"))
        .await
        .unwrap_err();

    assert!(matches!(err, Error::TokenStore { .. }), "{err:?}");
    assert!(
        err.to_string().contains(&file.display().to_string()),
        "{err}"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn file_store_creates_a_private_file_and_private_directories() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let parent = dir.path().join("new/nested");
    let file = parent.join("tokens.json");
    let store = FileTokenStore::new(&file);

    store.save(&tokens("t")).await.unwrap();
    drop(store.lock().await.unwrap());

    let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&file), 0o600);
    assert_eq!(mode(&parent), 0o700);
    assert_eq!(mode(&dir.path().join("new")), 0o700);
    assert_eq!(mode(&parent.join("tokens.json.lock")), 0o600);
}

#[cfg(unix)]
#[tokio::test]
async fn file_store_replaces_a_readable_file_with_a_private_one() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("tokens.json");
    std::fs::write(&file, "{}").unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();

    FileTokenStore::new(&file).save(&tokens("t")).await.unwrap();

    let mode = std::fs::metadata(&file).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
}

#[tokio::test]
async fn file_store_lock_excludes_other_stores_on_the_same_file() {
    const LOCK_TEST_TIMEOUT: Duration = Duration::from_secs(5);
    const STILL_WAITING: Duration = Duration::from_millis(200);
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("tokens.json");
    let (first, second) = (FileTokenStore::new(&file), FileTokenStore::new(&file));
    let (acquired_tx, mut acquired_rx) = tokio::sync::mpsc::unbounded_channel();

    let held = tokio::time::timeout(LOCK_TEST_TIMEOUT, first.lock())
        .await
        .expect("an unlocked file was not locked in time")
        .unwrap();
    let waiter = tokio::spawn(async move {
        let lock = second.lock().await.unwrap();
        acquired_tx.send(()).unwrap();
        drop(lock);
    });

    // While the first lock is held, the second store keeps waiting...
    assert!(
        tokio::time::timeout(STILL_WAITING, acquired_rx.recv())
            .await
            .is_err(),
        "the second store entered while the first held the lock"
    );
    // ...and gets in once it is released.
    drop(held);
    tokio::time::timeout(LOCK_TEST_TIMEOUT, acquired_rx.recv())
        .await
        .expect("the lock was not handed over after release")
        .unwrap();
    waiter.await.unwrap();
    assert_eq!(file_names(dir.path()), ["tokens.json.lock"]);
}
