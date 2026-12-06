//! End-to-end tests: the built binary against a wiremock server, with
//! `XDG_CONFIG_HOME` and `HOME` in a temporary directory.

mod common;

use std::io::{Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

use common::*;
use serde_json::{Value, json};
use wiremock::matchers::{
    body_string_contains, header, method, path, query_param, query_param_is_missing,
};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn token_response(access: &str, refresh: &str) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({
        "access_token": access,
        "refresh_token": refresh,
        "expires_in": 86400,
        "token_type": "bearer",
    }))
}

fn bearer(token: &str) -> wiremock::matchers::HeaderExactMatcher {
    header("authorization", format!("Bearer {token}").as_str())
}

/// `--since` / `--until` are inclusive whatever the endpoint does with
/// `start_date` / `end_date`: the request is a day wider on each side, and
/// the documents of other days are not printed.
#[tokio::test]
async fn list_follows_pages_and_prints_json_lines() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v2/usercollection/daily_sleep"))
        .and(query_param("start_date", "2026-10-31"))
        .and(query_param("end_date", "2026-11-04"))
        .and(query_param_is_missing("next_token"))
        .and(bearer(STORED_ACCESS))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [
                {"id": "early", "day": "2026-10-31"},
                {"id": "a", "day": "2026-11-01", "score": 80, "not_in_the_spec": {"kept": [1, 2]}},
                {"id": "b", "score": null},
            ],
            "next_token": "page-2",
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v2/usercollection/daily_sleep"))
        .and(query_param("start_date", "2026-10-31"))
        .and(query_param("next_token", "page-2"))
        .and(bearer(STORED_ACCESS))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [{"id": "c", "day": "2026-11-03"}, {"id": "late", "day": "2026-11-04"}],
            "next_token": null,
        })))
        .expect(1)
        .mount(&server)
        .await;
    let sandbox = Sandbox::new(&server.uri()).with_app();
    sandbox.store_valid_tokens();

    let output = sandbox.run(&[
        "list",
        "daily_sleep",
        "--since",
        "2026-11-01",
        "--until",
        "2026-11-03",
    ]);

    output.assert_success();
    assert_eq!(
        output.stdout,
        "{\"day\":\"2026-11-01\",\"id\":\"a\",\"not_in_the_spec\":{\"kept\":[1,2]},\"score\":80}\n\
         {\"id\":\"b\",\"score\":null}\n\
         {\"day\":\"2026-11-03\",\"id\":\"c\"}\n"
    );
    assert_eq!(output.stderr, "");
}

#[tokio::test]
async fn list_of_a_series_sends_whole_days_as_datetimes() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v2/usercollection/heartrate"))
        .and(query_param("start_datetime", "2026-11-01T00:00:00Z"))
        .and(query_param("end_datetime", "2026-11-03T00:00:00Z"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [{"bpm": 60, "source": "rest", "timestamp": "2026-11-01T00:00:00+00:00"}],
            "next_token": null,
        })))
        .expect(1)
        .mount(&server)
        .await;
    let sandbox = Sandbox::new(&server.uri()).with_app().env("TZ", "UTC");
    sandbox.store_valid_tokens();

    let output = sandbox.run(&[
        "list",
        "heartrate",
        "--since",
        "2026-11-01",
        "--until",
        "2026-11-02",
    ]);

    output.assert_success();
    assert_eq!(output.stdout.lines().count(), 1, "{output:#?}");
}

/// Oura includes both bounds of a series request, so the sample on the
/// instant two 30-day windows share comes back twice; it is printed once.
#[tokio::test]
async fn a_sample_on_a_window_boundary_is_printed_once() {
    let server = MockServer::start().await;
    let boundary = json!({"bpm": 2, "source": "rest", "timestamp": "2026-01-31T00:00:00+00:00"});
    Mock::given(method("GET"))
        .and(path("/v2/usercollection/heartrate"))
        .and(query_param("end_datetime", "2026-01-31T00:00:00Z"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [
                {"bpm": 1, "source": "rest", "timestamp": "2026-01-30T23:59:59+00:00"},
                boundary,
            ],
            "next_token": null,
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v2/usercollection/heartrate"))
        .and(query_param("start_datetime", "2026-01-31T00:00:00Z"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [boundary, {"bpm": 3, "source": "rest", "timestamp": "2026-02-01T00:00:00+00:00"}],
            "next_token": null,
        })))
        .expect(1)
        .mount(&server)
        .await;
    let sandbox = Sandbox::new(&server.uri()).with_app().env("TZ", "UTC");
    sandbox.store_valid_tokens();

    let output = sandbox.run(&[
        "list",
        "heartrate",
        "--since",
        "2026-01-01",
        "--until",
        "2026-02-10",
    ]);

    output.assert_success();
    let bpm: Vec<i64> = output
        .stdout
        .lines()
        .map(|line| {
            serde_json::from_str::<Value>(line).unwrap()["bpm"]
                .as_i64()
                .unwrap()
        })
        .collect();
    assert_eq!(bpm, [1, 2, 3]);
}

#[tokio::test]
async fn get_prints_one_document() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v2/usercollection/ring_configuration/ring-1"))
        .and(bearer(STORED_ACCESS))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"id": "ring-1", "color": "silver"})),
        )
        .expect(1)
        .mount(&server)
        .await;
    let sandbox = Sandbox::new(&server.uri()).with_app();
    sandbox.store_valid_tokens();

    let output = sandbox.run(&["get", "ring_configuration", "ring-1"]);

    output.assert_success();
    // stdout is a pipe here, so the document is compact.
    assert_eq!(output.stdout, "{\"color\":\"silver\",\"id\":\"ring-1\"}\n");
}

#[tokio::test]
async fn raw_sends_the_path_and_query_and_prints_the_response() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v2/usercollection/heartrate"))
        .and(query_param("latest", "true"))
        .and(query_param("x", "a=b"))
        .and(bearer(STORED_ACCESS))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"data": [], "next_token": null})),
        )
        .expect(1)
        .mount(&server)
        .await;
    let sandbox = Sandbox::new(&server.uri()).with_app();
    sandbox.store_valid_tokens();

    let output = sandbox.run(&[
        "raw",
        "/v2/usercollection/heartrate",
        "latest=true",
        "x=a=b",
    ]);

    output.assert_success();
    assert_eq!(output.stdout, "{\"data\":[],\"next_token\":null}\n");
}

/// Numbers that `serde_json::Value` would write differently (see the same
/// list in `tests/sync.rs`), as Oura might send them and as they are printed.
const ODD_NUMBERS: &str = "\"n1\": 1.10, \"n2\": 0.30000000000000004, \"n3\": 1e3, \"n4\": -0.0, \
     \"n5\": 98765432109876543210, \"n6\": 0.10000000000000001, \"n7\": [1.2345678901234567, 1E+2]";
const ODD_NUMBERS_PRINTED: &str = "\"n1\":1.10,\"n2\":0.30000000000000004,\"n3\":1e3,\"n4\":-0.0,\
     \"n5\":98765432109876543210,\"n6\":0.10000000000000001,\"n7\":[1.2345678901234567,1E+2]";

fn ok_text(body: String) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_raw(body, "application/json")
}

#[tokio::test]
async fn list_get_and_raw_print_numbers_as_oura_spelled_them() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v2/usercollection/daily_sleep"))
        .respond_with(ok_text(format!(
            "{{\"data\": [{{\"id\": \"a\", \"day\": \"2026-11-01\", {ODD_NUMBERS}}}], \
             \"next_token\": null}}"
        )))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v2/usercollection/ring_configuration/ring-1"))
        .respond_with(ok_text(format!("{{\"id\": \"ring-1\", {ODD_NUMBERS}}}")))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v2/usercollection/heartrate"))
        .respond_with(ok_text(format!(
            "{{\"next_token\": null, \"data\": [{{{ODD_NUMBERS}}}]}}"
        )))
        .mount(&server)
        .await;
    let sandbox = Sandbox::new(&server.uri()).with_app();
    sandbox.store_valid_tokens();

    let output = sandbox.run(&[
        "list",
        "daily_sleep",
        "--since",
        "2026-11-01",
        "--until",
        "2026-11-01",
    ]);
    output.assert_success();
    assert_eq!(
        output.stdout,
        format!("{{\"day\":\"2026-11-01\",\"id\":\"a\",{ODD_NUMBERS_PRINTED}}}\n")
    );

    let output = sandbox.run(&["get", "ring_configuration", "ring-1"]);
    output.assert_success();
    assert_eq!(
        output.stdout,
        format!("{{\"id\":\"ring-1\",{ODD_NUMBERS_PRINTED}}}\n")
    );

    let output = sandbox.run(&["raw", "/v2/usercollection/heartrate"]);
    output.assert_success();
    assert_eq!(
        output.stdout,
        format!("{{\"data\":[{{{ODD_NUMBERS_PRINTED}}}],\"next_token\":null}}\n")
    );
}

#[tokio::test]
async fn an_expired_token_is_refreshed_and_the_new_tokens_are_stored() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/oauth/token"))
        .and(body_string_contains("grant_type=refresh_token"))
        .and(body_string_contains(format!(
            "refresh_token={STORED_REFRESH}"
        )))
        .respond_with(token_response(NEW_ACCESS, NEW_REFRESH))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v2/usercollection/personal_info"))
        .and(bearer(NEW_ACCESS))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"id": "me", "age": 40})))
        .expect(1)
        .mount(&server)
        .await;
    let sandbox = Sandbox::new(&server.uri()).with_app();
    sandbox.store_tokens(STORED_ACCESS, STORED_REFRESH, "2020-01-01T00:00:00Z");

    let output = sandbox.run(&["list", "personal_info"]);

    output.assert_success();
    assert_eq!(output.stdout, "{\"age\":40,\"id\":\"me\"}\n");
    let stored = sandbox.stored_tokens();
    assert_eq!(stored["access_token"], NEW_ACCESS);
    assert_eq!(stored["refresh_token"], NEW_REFRESH);
    assert_eq!(file_mode(&sandbox.token_file()), 0o600);
}

#[tokio::test]
async fn without_tokens_the_user_is_told_to_log_in() {
    let server = MockServer::start().await;
    let sandbox = Sandbox::new(&server.uri()).with_app();

    let output = sandbox.run(&["list", "daily_sleep"]);

    output.assert_failure(1, "run `ouraring login`");
    assert_eq!(output.stdout, "");
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn credentials_can_come_from_client_env() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/oauth/revoke"))
        .and(query_param("access_token", STORED_ACCESS))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    let sandbox = Sandbox::new(&server.uri());
    sandbox.store_valid_tokens();
    let client_env = sandbox.config_dir().join("client.env");
    std::fs::write(
        &client_env,
        format!("# test app\nOURA_CLIENT_ID={CLIENT_ID}\nOURA_CLIENT_SECRET=\"{CLIENT_SECRET}\"\n"),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&client_env, std::fs::Permissions::from_mode(0o644)).unwrap();
    }

    let output = sandbox.run(&["logout"]);

    output.assert_success();
    #[cfg(unix)]
    assert!(
        output.stderr.contains("ouraring: warning:") && output.stderr.contains("chmod 600"),
        "{output:#?}"
    );
}

/// The `state` query parameter of the authorize URL printed on stderr.
fn state_of(url_line: &str) -> String {
    let query = url_line.trim().split_once('?').unwrap().1;
    query
        .split('&')
        .find_map(|pair| pair.strip_prefix("state="))
        .unwrap()
        .to_owned()
}

async fn mount_code_exchange(server: &MockServer, code: &str, expected_calls: u64) {
    Mock::given(method("POST"))
        .and(path("/oauth/token"))
        .and(body_string_contains("grant_type=authorization_code"))
        .and(body_string_contains(format!("code={code}&")))
        .and(body_string_contains(format!(
            "client_secret={CLIENT_SECRET}"
        )))
        .and(body_string_contains("code_verifier="))
        .respond_with(token_response(NEW_ACCESS, NEW_REFRESH))
        .expect(expected_calls)
        .mount(server)
        .await;
}

/// The PKCE verifier the CLI sent to the token endpoint, if it sent one.
async fn sent_verifiers(server: &MockServer) -> Vec<String> {
    server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter_map(|request| {
            String::from_utf8_lossy(&request.body)
                .split('&')
                .find_map(|pair| pair.strip_prefix("code_verifier="))
                .map(str::to_owned)
        })
        .collect()
}

#[tokio::test]
async fn manual_login_exchanges_the_pasted_redirect_and_saves_the_tokens() {
    let server = MockServer::start().await;
    mount_code_exchange(&server, "the-code", 1).await;
    let sandbox = Sandbox::new(&server.uri()).with_app();

    let mut running = sandbox.spawn(&["login", "--manual", "--scopes", "daily,heartrate"]);
    let url = running.wait_for_stderr("/oauth/authorize?");
    assert!(url.contains("scope=daily%20heartrate"), "{url}");
    let state = state_of(&url);
    running.write_stdin(&format!(
        "http://localhost:8765/callback?code=the-code&state={state}\n"
    ));
    let output = running.finish();

    output.assert_success();
    assert_eq!(output.stdout, "");
    let stored = sandbox.stored_tokens();
    assert_eq!(stored["access_token"], NEW_ACCESS);
    assert_eq!(stored["refresh_token"], NEW_REFRESH);
    assert_eq!(file_mode(&sandbox.token_file()), 0o600);
    let verifiers = sent_verifiers(&server).await;
    assert_eq!(verifiers.len(), 1);
    output.assert_no_secrets(&[verifiers[0].as_str(), "the-code"]);
}

/// Copying from the address bar can lose the start of the address,
/// `?code=` included; what is left (`<code>&state=...`) still logs in.
#[tokio::test]
async fn manual_login_accepts_a_paste_that_lost_the_code_key() {
    let server = MockServer::start().await;
    mount_code_exchange(&server, "the-code", 1).await;
    let sandbox = Sandbox::new(&server.uri()).with_app();

    let mut running = sandbox.spawn(&["login", "--manual"]);
    let url = running.wait_for_stderr("/oauth/authorize?");
    let state = state_of(&url);
    running.write_stdin(&format!("the-code&state={state}\n"));
    let output = running.finish();

    output.assert_success();
    assert_eq!(output.stdout, "");
    assert_eq!(sandbox.stored_tokens()["access_token"], NEW_ACCESS);
    let verifiers = sent_verifiers(&server).await;
    assert_eq!(verifiers.len(), 1);
    output.assert_no_secrets(&[verifiers[0].as_str(), "the-code"]);
}

/// A paste that lost the `code=` key is still checked for the state first.
#[tokio::test]
async fn manual_login_rejects_a_paste_that_lost_the_code_key_with_another_state() {
    let server = MockServer::start().await;
    mount_code_exchange(&server, "the-code", 0).await;
    let sandbox = Sandbox::new(&server.uri()).with_app();

    let mut running = sandbox.spawn(&["login", "--manual"]);
    running.wait_for_stderr("/oauth/authorize?");
    running.write_stdin("the-code&state=forged-state\n");
    let output = running.finish();

    output.assert_failure(1, "`state` does not match");
    output.assert_no_secrets(&["the-code"]);
    assert!(!sandbox.token_file().exists());
}

#[tokio::test]
async fn manual_login_rejects_a_redirect_with_another_state() {
    let server = MockServer::start().await;
    mount_code_exchange(&server, "the-code", 0).await;
    let sandbox = Sandbox::new(&server.uri()).with_app();

    let mut running = sandbox.spawn(&["login", "--manual"]);
    running.wait_for_stderr("/oauth/authorize?");
    running.write_stdin("code=the-code&state=forged-state\n");
    let output = running.finish();

    output.assert_failure(1, "`state` does not match");
    output.assert_no_secrets(&["the-code"]);
    assert!(!sandbox.token_file().exists());
}

/// `state` protects error redirects too (RFC 6749 §10.12): a forged
/// `?error=access_denied` is a state mismatch, not the user declining.
#[tokio::test]
async fn manual_login_checks_the_state_of_an_error_redirect() {
    let server = MockServer::start().await;
    mount_code_exchange(&server, "the-code", 0).await;
    let sandbox = Sandbox::new(&server.uri()).with_app();

    let mut running = sandbox.spawn(&["login", "--manual"]);
    running.wait_for_stderr("/oauth/authorize?");
    running.write_stdin("error=access_denied&state=forged-state\n");
    let forged = running.finish();

    forged.assert_failure(1, "`state` does not match");
    assert!(!forged.stderr.contains("access_denied"), "{forged:#?}");

    let mut running = sandbox.spawn(&["login", "--manual"]);
    let url = running.wait_for_stderr("/oauth/authorize?");
    let state = state_of(&url);
    running.write_stdin(&format!("error=access_denied&state={state}\n"));
    let declined = running.finish();

    declined.assert_failure(1, "(access_denied)");
    assert!(!sandbox.token_file().exists());
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// Sends one GET like a browser would and returns the response.
fn browser_get(port: u16, target: &str) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    write!(
        stream,
        "GET {target} HTTP/1.1\r\nHost: localhost:{port}\r\nUser-Agent: test\r\n\r\n"
    )
    .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    response
}

#[tokio::test]
async fn login_receives_the_redirect_on_the_local_port() {
    let server = MockServer::start().await;
    mount_code_exchange(&server, "listener-code", 1).await;
    let port = free_port();
    let sandbox = Sandbox::new(&server.uri()).with_app().env(
        "OURA_REDIRECT_URI",
        &format!("http://localhost:{port}/callback"),
    );

    let mut running = sandbox.spawn(&["login", "--scopes", "daily"]);
    let url = running.wait_for_stderr("/oauth/authorize?");
    let state = state_of(&url);
    running.wait_for_stderr("Waiting for the redirect");
    let favicon = browser_get(port, "/favicon.ico");
    assert!(favicon.starts_with("HTTP/1.1 404 "), "{favicon}");
    let page = browser_get(port, &format!("/callback?code=listener-code&state={state}"));
    let output = running.finish();

    assert!(page.starts_with("HTTP/1.1 200 OK\r\n"), "{page}");
    assert!(page.contains("Logged in to Oura"), "{page}");
    output.assert_success();
    assert_eq!(sandbox.stored_tokens()["access_token"], NEW_ACCESS);
    let verifiers = sent_verifiers(&server).await;
    assert_eq!(verifiers.len(), 1);
    output.assert_no_secrets(&[verifiers[0].as_str(), "listener-code"]);
    assert!(!page.contains(&verifiers[0]) && !page.contains(NEW_ACCESS));
}

/// A busy port (8765 by default) fails before the user approves anything,
/// and the message names the way out.
#[tokio::test]
async fn login_on_a_busy_port_fails_before_showing_the_url() {
    let server = MockServer::start().await;
    let busy = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = busy.local_addr().unwrap().port();
    let sandbox = Sandbox::new(&server.uri()).with_app().env(
        "OURA_REDIRECT_URI",
        &format!("http://localhost:{port}/callback"),
    );

    let output = sandbox.run(&["login"]);

    output.assert_failure(1, &format!("could not listen on 127.0.0.1:{port}"));
    assert!(
        output.stderr.contains("ouraring login --manual"),
        "{output:#?}"
    );
    assert!(!output.stderr.contains("/oauth/authorize"), "{output:#?}");
    drop(busy);
}

#[tokio::test]
async fn login_on_the_local_port_rejects_another_state() {
    let server = MockServer::start().await;
    mount_code_exchange(&server, "listener-code", 0).await;
    let port = free_port();
    let sandbox = Sandbox::new(&server.uri())
        .with_app()
        .env("OURA_REDIRECT_URI", &format!("http://127.0.0.1:{port}/cb"));

    let mut running = sandbox.spawn(&["login"]);
    running.wait_for_stderr("Waiting for the redirect");
    let page = browser_get(port, "/cb?code=listener-code&state=forged");
    let output = running.finish();

    assert!(page.starts_with("HTTP/1.1 400 "), "{page}");
    output.assert_failure(1, "`state` does not match");
    output.assert_no_secrets(&["listener-code"]);
    assert!(!sandbox.token_file().exists());
}

#[tokio::test]
async fn login_gives_up_after_the_timeout() {
    let server = MockServer::start().await;
    let sandbox = Sandbox::new(&server.uri()).with_app().env(
        "OURA_REDIRECT_URI",
        &format!("http://localhost:{}/cb", free_port()),
    );

    let output = sandbox.run(&["login", "--timeout", "1"]);

    output.assert_failure(1, "no login redirect arrived within 1 seconds");
}

#[tokio::test]
async fn logout_revokes_and_deletes_the_tokens() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/oauth/revoke"))
        .and(query_param("access_token", STORED_ACCESS))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    let sandbox = Sandbox::new(&server.uri()).with_app();
    sandbox.store_valid_tokens();
    std::fs::write(sandbox.lock_file(), "").unwrap();

    let output = sandbox.run(&["logout"]);

    output.assert_success();
    assert!(!sandbox.token_file().exists());
    assert!(!sandbox.lock_file().exists());
}

#[tokio::test]
async fn logout_accepts_a_token_oura_already_considers_invalid() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/oauth/revoke"))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "status": 401,
            "error": "invalid_token",
            "error_description": "The access token provided is expired, revoked, malformed, or invalid for other reasons.",
        })))
        .expect(1)
        .mount(&server)
        .await;
    let sandbox = Sandbox::new(&server.uri()).with_app();
    sandbox.store_valid_tokens();

    let output = sandbox.run(&["logout"]);

    output.assert_success();
    assert!(!sandbox.token_file().exists());
}

#[tokio::test]
async fn logout_deletes_the_tokens_even_when_revoking_fails() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/oauth/revoke"))
        .respond_with(ResponseTemplate::new(500).set_body_string("boom"))
        .expect(1)
        .mount(&server)
        .await;
    let sandbox = Sandbox::new(&server.uri()).with_app();
    sandbox.store_valid_tokens();
    std::fs::write(sandbox.lock_file(), "").unwrap();

    let output = sandbox.run(&["logout"]);

    output.assert_failure(1, "revoking the login at Oura failed");
    assert!(!sandbox.token_file().exists());
    assert!(!sandbox.lock_file().exists());
}

#[tokio::test]
async fn sandbox_list_uses_the_sandbox_path_without_any_configuration() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v2/sandbox/usercollection/vO2_max"))
        .and(query_param("start_date", "2026-10-31"))
        .and(query_param("end_date", "2026-11-05"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [{"id": "v"}],
            "next_token": null,
        })))
        .expect(1)
        .mount(&server)
        .await;
    let sandbox = Sandbox::new(&server.uri());

    let output = sandbox.run(&[
        "--sandbox",
        "list",
        "vo2_max",
        "--since",
        "2026-11-01",
        "--until",
        "2026-11-04",
    ]);

    output.assert_success();
    assert_eq!(output.stdout, "{\"id\":\"v\"}\n");
    assert!(!sandbox.config_dir().exists());
}

#[tokio::test]
async fn a_closed_stdout_ends_the_listing_quietly() {
    let server = MockServer::start().await;
    let items: Vec<Value> = (0..5000)
        .map(|i| json!({"id": format!("doc-{i}")}))
        .collect();
    Mock::given(method("GET"))
        .and(path("/v2/sandbox/usercollection/daily_sleep"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"data": items, "next_token": null})),
        )
        .mount(&server)
        .await;
    let sandbox = Sandbox::new(&server.uri());

    let output = sandbox
        .spawn_with_closed_stdout(&["--sandbox", "list", "daily_sleep"])
        .finish();

    output.assert_success();
    assert_eq!(output.stderr, "");
}

#[tokio::test]
async fn usage_errors_exit_2_before_any_request() {
    let server = MockServer::start().await;
    let sandbox = Sandbox::new(&server.uri()).with_app();
    sandbox.store_valid_tokens();

    for (args, message) in [
        (&["list", "sleeps"][..], "valid endpoints: daily_activity"),
        (
            &["get", "daily_sleep", "../personal_info"],
            "invalid document ID",
        ),
        (&["raw", "/oauth/token"], "must start with `/v2/`"),
        (&["--sandbox", "login"], "does not take --sandbox"),
        (&["--sandbox", "logout"], "does not take --sandbox"),
        (&["--sandbox", "list", "personal_info"], "sandbox has no"),
        (
            &["list", "ring_configuration", "--since", "2026-11-01"],
            "drop --since",
        ),
    ] {
        sandbox.run(args).assert_failure(2, message);
    }
    // clap's own usage errors.
    let output = sandbox.run(&["list", "daily_sleep", "--since", "2026-1-1"]);
    assert_eq!(output.code(), Some(2), "{output:#?}");
    assert!(server.received_requests().await.unwrap().is_empty());
    assert!(sandbox.token_file().exists());
}

#[tokio::test]
#[ignore = "talks to Oura's sandbox over the network"]
async fn live_sandbox_list_prints_json_lines() {
    let sandbox = Sandbox::new("https://api.ouraring.com");

    let output = sandbox.run(&[
        "--sandbox",
        "list",
        "daily_sleep",
        "--since",
        "2026-11-01",
        "--until",
        "2026-11-04",
    ]);

    output.assert_success();
    let lines: Vec<&str> = output.stdout.lines().collect();
    assert!(!lines.is_empty(), "{output:#?}");
    for line in lines {
        let document: Value = serde_json::from_str(line).unwrap();
        assert!(document["day"].is_string(), "{line}");
    }
}
