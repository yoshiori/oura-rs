//! End-to-end tests of `ouraring verify`: the built binary against wiremock.
//!
//! `canaries_never_reach_the_output` is the test of the command's core
//! promise: whatever the responses hold, no value of theirs reaches stdout,
//! stderr or the report file.

mod common;

use std::path::{Path, PathBuf};

use common::*;
use ouraring::models::*;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use wiremock::matchers::{method, path, path_regex, query_param, query_param_is_missing};
use wiremock::{Mock, MockServer, ResponseTemplate};

const PREFIX: &str = "/v2/usercollection";
const SINCE: &str = "2026-11-01";
const UNTIL: &str = "2026-11-02";

struct Setup {
    server: MockServer,
    sandbox: Sandbox,
    dir: tempfile::TempDir,
}

impl Setup {
    async fn new() -> Self {
        let server = MockServer::start().await;
        let sandbox = Sandbox::new(&server.uri()).with_app().env("TZ", "UTC");
        sandbox.store_valid_tokens();
        Self {
            server,
            sandbox,
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn report_file(&self) -> PathBuf {
        self.dir.path().join("report.json")
    }

    /// Serves `documents` for every list request of `endpoint`.
    async fn list(&self, endpoint: &str, documents: Vec<Value>) {
        Mock::given(method("GET"))
            .and(path(format!("{PREFIX}/{endpoint}")))
            .respond_with(list_response(documents, None))
            .mount(&self.server)
            .await;
    }

    /// Serves `document` for every get-by-ID request of `endpoint`.
    async fn get(&self, endpoint: &str, document: Value) {
        Mock::given(method("GET"))
            .and(path_regex(format!("^{PREFIX}/{endpoint}/[^/]+$")))
            .respond_with(ResponseTemplate::new(200).set_body_json(document))
            .mount(&self.server)
            .await;
    }

    /// Runs `verify` over [`SINCE`]..[`UNTIL`] for `endpoints`, writing the
    /// JSON report too.
    fn verify(&self, endpoints: &str) -> Output {
        self.verify_with(&["--since", SINCE, "--until", UNTIL, "--endpoints", endpoints])
    }

    fn verify_with(&self, args: &[&str]) -> Output {
        let report = self.report_file();
        let mut all = vec!["verify", "--report", report.to_str().unwrap()];
        all.extend(args);
        self.sandbox.run(&all)
    }

    fn report(&self) -> Value {
        serde_json::from_slice(&std::fs::read(self.report_file()).unwrap()).unwrap()
    }
}

fn list_response(documents: Vec<Value>, next_token: Option<&str>) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({"data": documents, "next_token": next_token}))
}

fn daily_sleep(id: &str, day: &str) -> Value {
    json!({
        "id": id,
        "contributors": {
            "deep_sleep": 1, "efficiency": 2, "latency": 3, "rem_sleep": 4,
            "restfulness": 5, "timing": 6, "total_sleep": 7
        },
        "day": day,
        "score": 80,
        "timestamp": format!("{day}T00:00:00+00:00"),
    })
}

fn sample(timestamp: &str) -> Value {
    json!({"bpm": 60, "source": "rest", "timestamp": timestamp, "timestamp_unix": 1})
}

/// Valid daily_sleep documents for both days, and two heart rate samples.
async fn serve_clean(setup: &Setup) {
    setup
        .list(
            "daily_sleep",
            vec![
                daily_sleep("a", "2026-11-01"),
                daily_sleep("b", "2026-11-02"),
            ],
        )
        .await;
    setup
        .get("daily_sleep", daily_sleep("a", "2026-11-01"))
        .await;
    setup
        .list(
            "heartrate",
            vec![
                sample("2026-11-01T00:00:00+00:00"),
                sample("2026-11-01T00:05:00+00:00"),
            ],
        )
        .await;
}

fn assert_line(output: &Output, line: &str) {
    assert!(
        output.stdout.lines().any(|l| l == line),
        "no line {line:?} in:\n{}",
        output.stdout
    );
}

fn assert_contains(output: &Output, needle: &str) {
    assert!(
        output.stdout.contains(needle),
        "{needle:?} not in:\n{}",
        output.stdout
    );
}

#[tokio::test]
async fn clean_data_gives_a_short_report_and_exit_0() {
    let setup = Setup::new().await;
    serve_clean(&setup).await;

    let output = setup.verify("daily_sleep,heartrate");

    output.assert_success();
    assert_line(
        &output,
        "- daily_sleep: 2 documents in 1 request, all decode, no unknown fields, no unknown \
         enum values",
    );
    assert_line(
        &output,
        "- heartrate: 2 documents in 1 request, all decode, no unknown fields, no unknown enum \
         values",
    );
    assert_contains(
        &output,
        "- get-by-ID of daily_sleep: decodes, equals the listed document",
    );
    assert_contains(&output, "- Pagination: next_token returned by no endpoint");
    assert_eq!(
        output.stdout.lines().last(),
        Some("Verdict: MATCH: every document fits its model (exit status 0)")
    );
    assert!(
        output
            .stderr
            .contains("ouraring: verify: daily_sleep: 2 documents")
    );
    let report = setup.report();
    assert_eq!(report["verdict"], "match");
    assert_eq!(report["endpoints"][0]["endpoint"], "daily_sleep");
    assert_eq!(report["endpoints"][0]["documents"], 2);
}

#[tokio::test]
async fn the_report_file_is_private_even_when_it_existed() {
    let setup = Setup::new().await;
    serve_clean(&setup).await;
    std::fs::write(setup.report_file(), "old").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(setup.report_file(), std::fs::Permissions::from_mode(0o644))
            .unwrap();
    }

    setup.verify("daily_sleep").assert_success();

    assert_eq!(file_mode(&setup.report_file()), 0o600);
    assert_eq!(setup.report()["verdict"], "match");
}

/// Each case breaks one heart rate sample and expects one decode failure.
#[tokio::test]
async fn decode_failures_name_the_path_and_category_but_no_value() {
    type Break = fn(&mut Map<String, Value>);
    let cases: [(&str, Break, &str); 5] = [
        (
            "missing required field",
            |s| {
                s.remove("bpm");
            },
            "  - decode failure at `bpm`: missing field (×1)",
        ),
        (
            "null in a required field",
            |s| {
                s.insert("bpm".into(), Value::Null);
            },
            "  - decode failure at `bpm`: null where a value is required (×1)",
        ),
        (
            "string where a number is expected",
            |s| {
                s.insert("bpm".into(), json!("CANARY sixty"));
            },
            "  - decode failure at `bpm`: type mismatch: got string, expected integer (×1)",
        ),
        (
            "fraction where an integer is expected",
            |s| {
                s.insert("bpm".into(), json!(987654321.125));
            },
            "  - decode failure at `bpm`: type mismatch: got float, expected integer (×1)",
        ),
        (
            "unparseable timestamp",
            |s| {
                s.insert("timestamp".into(), json!("CANARY 2026-11-01T25:61"));
            },
            "  - decode failure at `timestamp`: unparseable string (the model expects a date or \
             date-time) (×1)",
        ),
    ];
    for (name, break_it, expected) in cases {
        let setup = Setup::new().await;
        let mut broken = sample("2026-11-01T00:05:00+00:00");
        break_it(broken.as_object_mut().unwrap());
        setup
            .list(
                "heartrate",
                vec![sample("2026-11-01T00:00:00+00:00"), broken],
            )
            .await;

        let output = setup.verify("heartrate");

        assert_eq!(output.code(), Some(1), "{name}: {output:#?}");
        assert_line(
            &output,
            "- heartrate: 2 documents in 1 request, **1 do not decode**, no unknown fields, no \
             unknown enum values",
        );
        assert_line(&output, expected);
        assert!(
            output
                .stdout
                .contains("Verdict: MISMATCH: the models disagree with the responses of heartrate"),
            "{name}"
        );
        output.assert_no_secrets(&["CANARY", "987654321"]);
        let report = std::fs::read_to_string(setup.report_file()).unwrap();
        assert!(
            !report.contains("CANARY") && !report.contains("987654321"),
            "{name}"
        );
    }
}

#[tokio::test]
async fn unknown_fields_are_reported_with_their_types() {
    let setup = Setup::new().await;
    let mut odd = sample("2026-11-01T00:00:00+00:00");
    odd["new_thing"] = json!({"CANARY": "CANARY value"});
    let mut other = sample("2026-11-01T00:05:00+00:00");
    other["new_thing"] = json!("CANARY text");
    setup.list("heartrate", vec![odd, other]).await;

    let output = setup.verify("heartrate");

    assert_eq!(output.code(), Some(1), "{output:#?}");
    assert_line(
        &output,
        "  - unknown field `new_thing` (string ×1, object ×1), in 2 documents",
    );
    output.assert_no_secrets(&["CANARY"]);
}

/// `producer_timestamp` is outside spec 1.43, but Oura is known to send it:
/// it gets its own line and does not fail the verdict.
#[tokio::test]
async fn known_fields_outside_the_spec_do_not_fail_the_verdict() {
    let setup = Setup::new().await;
    let mut with_producer = sample("2026-11-01T00:00:00+00:00");
    with_producer["producer_timestamp"] = Value::Null;
    let mut set = sample("2026-11-01T00:05:00+00:00");
    set["producer_timestamp"] = json!("2026-11-01T00:05:03+00:00");
    setup.list("heartrate", vec![with_producer, set]).await;

    let output = setup.verify("heartrate");

    output.assert_success();
    assert_line(
        &output,
        "  - known field outside the spec `producer_timestamp` (null ×1, string ×1), in 2 \
         documents (seen before: sandbox (null, 2026-12-05) and production (2026-12-06))",
    );
    assert!(!output.stdout.contains("unknown field `"), "{output:#?}");
    let report = setup.report();
    assert_eq!(
        report["endpoints"][0]["known_fields"][0]["path"],
        "producer_timestamp"
    );
    assert_eq!(report["endpoints"][0]["unknown_fields"], json!([]));

    // The same field on an endpoint where it is not known is unknown.
    let setup = Setup::new().await;
    let mut document = daily_sleep("a", "2026-11-01");
    document["producer_timestamp"] = Value::Null;
    setup.list("daily_sleep", vec![document.clone()]).await;
    setup.get("daily_sleep", document).await;
    let output = setup.verify("daily_sleep");
    assert_eq!(output.code(), Some(1), "{output:#?}");
    assert_line(
        &output,
        "  - unknown field `producer_timestamp` (null ×1), in 1 document",
    );
}

#[tokio::test]
async fn unknown_enum_values_are_printed_only_when_they_look_like_tokens() {
    let setup = Setup::new().await;
    let mut token = sample("2026-11-01T00:00:00+00:00");
    token["source"] = json!("meditation");
    let mut not_token = sample("2026-11-01T00:05:00+00:00");
    not_token["source"] = json!("CANARY me@example.com");
    setup.list("heartrate", vec![token, not_token]).await;

    let output = setup.verify("heartrate");

    assert_eq!(output.code(), Some(1), "{output:#?}");
    assert_line(
        &output,
        "  - unknown HeartRateSource value at `source`: `meditation` (×1)",
    );
    assert_line(
        &output,
        "  - unknown HeartRateSource value at `source`: <non-token string, 21 chars> (×1)",
    );
    output.assert_no_secrets(&["CANARY", "example.com"]);
    assert_eq!(
        setup.report()["endpoints"][0]["unknown_enum_values"][0]["value"],
        "meditation"
    );
}

#[tokio::test]
async fn collections_are_listed_in_chunks_sharing_a_day_and_deduplicated_by_id() {
    let setup = Setup::new().await;
    // Every chunk answers with the same two documents.
    serve_clean(&setup).await;

    let output = setup.verify_with(&[
        "--since",
        "2026-01-01",
        "--until",
        "2026-07-01",
        "--endpoints",
        "daily_sleep",
    ]);

    output.assert_success();
    assert_line(
        &output,
        "- daily_sleep: 2 documents in 3 requests, all decode, no unknown fields, no unknown \
         enum values",
    );
    let ranges: Vec<(String, String)> = setup
        .server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.path() == format!("{PREFIX}/daily_sleep"))
        .take(3)
        .map(|r| {
            let query: std::collections::HashMap<_, _> = r.url.query_pairs().collect();
            (
                query["start_date"].to_string(),
                query["end_date"].to_string(),
            )
        })
        .collect();
    assert_eq!(
        ranges,
        [
            ("2026-01-01".to_owned(), "2026-04-01".to_owned()),
            ("2026-04-01".to_owned(), "2026-06-30".to_owned()),
            ("2026-06-30".to_owned(), "2026-07-01".to_owned()),
        ]
    );
}

#[tokio::test]
async fn pagination_is_detected() {
    let setup = Setup::new().await;
    Mock::given(method("GET"))
        .and(path(format!("{PREFIX}/daily_sleep")))
        .and(query_param_is_missing("next_token"))
        .respond_with(list_response(
            vec![daily_sleep("a", "2026-11-01")],
            Some("page-2"),
        ))
        .mount(&setup.server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("{PREFIX}/daily_sleep")))
        .and(query_param("next_token", "page-2"))
        .respond_with(list_response(vec![daily_sleep("b", "2026-11-02")], None))
        .mount(&setup.server)
        .await;
    setup
        .get("daily_sleep", daily_sleep("a", "2026-11-01"))
        .await;

    let output = setup.verify("daily_sleep");

    output.assert_success();
    assert_contains(
        &output,
        "- Pagination: next_token returned by daily_sleep (1 of 2 pages)",
    );
    let report = setup.report();
    assert_eq!(report["endpoints"][0]["pages_with_next_token"], 1);
}

#[tokio::test]
async fn end_date_probe_tells_inclusive_from_exclusive() {
    // Inclusive: every request returns both days, so [d, d] has day d.
    let setup = Setup::new().await;
    serve_clean(&setup).await;
    let output = setup.verify("daily_sleep");
    output.assert_success();
    assert_contains(
        &output,
        "- end_date is **inclusive** (daily_sleep, for a day d with data): [d, d] returned 2 \
         documents (day d: yes); [d, d+1] returned 2 (day d: yes, day d+1: yes)",
    );
    assert_eq!(
        setup.report()["probes"]["end_date"][0]["end_date"],
        "inclusive"
    );

    // Shifted (production's daily_activity and sleep): a request returns
    // the days after start_date through end_date.
    let setup = Setup::new().await;
    for (start, end, documents) in [
        (
            "2026-11-01",
            "2026-11-02",
            vec![daily_sleep("b", "2026-11-02")],
        ),
        ("2026-11-02", "2026-11-02", vec![]),
        (
            "2026-11-02",
            "2026-11-03",
            vec![daily_sleep("c", "2026-11-03")],
        ),
    ] {
        Mock::given(method("GET"))
            .and(path(format!("{PREFIX}/daily_sleep")))
            .and(query_param("start_date", start))
            .and(query_param("end_date", end))
            .respond_with(list_response(documents, None))
            .mount(&setup.server)
            .await;
    }
    setup
        .get("daily_sleep", daily_sleep("b", "2026-11-02"))
        .await;
    let output = setup.verify("daily_sleep");
    output.assert_success();
    assert_contains(
        &output,
        "- end_date is **shifted by one day** (daily_sleep, for a day d with data): [d, d] \
         returned 0 documents (day d: no); [d, d+1] returned 1 (day d: no, day d+1: yes)",
    );
    assert_eq!(
        setup.report()["probes"]["end_date"][0]["end_date"],
        "shifted"
    );

    // Exclusive: a request returns the days before end_date only.
    let setup = Setup::new().await;
    for (start, end, documents) in [
        ("2026-11-01", "2026-11-01", vec![]),
        (
            "2026-11-01",
            "2026-11-02",
            vec![daily_sleep("a", "2026-11-01")],
        ),
    ] {
        Mock::given(method("GET"))
            .and(path(format!("{PREFIX}/daily_sleep")))
            .and(query_param("start_date", start))
            .and(query_param("end_date", end))
            .respond_with(list_response(documents, None))
            .mount(&setup.server)
            .await;
    }
    setup
        .get("daily_sleep", daily_sleep("a", "2026-11-01"))
        .await;
    let output = setup.verify("daily_sleep");
    output.assert_success();
    assert_contains(
        &output,
        "- end_date is **exclusive** (daily_sleep, for a day d with data): [d, d] returned 0 \
         documents (day d: no); [d, d+1] returned 1 (day d: yes, day d+1: no)",
    );
}

/// Endpoints disagree on `end_date`, so each daily collection is probed on
/// its own day field.
#[tokio::test]
async fn end_date_is_probed_per_endpoint() {
    let setup = Setup::new().await;
    serve_clean(&setup).await;
    let tag = |id: &str, day: &str| {
        json!({"id": id, "start_day": day, "start_time": format!("{day}T08:00:00+09:00"),
               "end_day": null, "end_time": null, "tag_type_code": "tag_generic_nocaffeine",
               "comment": null, "custom_name": null})
    };
    setup
        .list(
            "enhanced_tag",
            vec![tag("t1", "2026-11-01"), tag("t2", "2026-11-02")],
        )
        .await;
    setup.get("enhanced_tag", tag("t1", "2026-11-01")).await;

    let output = setup.verify("daily_sleep,enhanced_tag");

    output.assert_success();
    assert_contains(&output, "- end_date is **inclusive** (daily_sleep,");
    assert_contains(&output, "- end_date is **inclusive** (enhanced_tag,");
    let report = setup.report();
    let probed: Vec<&str> = report["probes"]["end_date"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["endpoint"].as_str().unwrap())
        .collect();
    assert_eq!(probed, ["daily_sleep", "enhanced_tag"]);
}

#[tokio::test]
async fn end_datetime_probe_and_stability() {
    let setup = Setup::new().await;
    serve_clean(&setup).await;

    let output = setup.verify("heartrate");

    output.assert_success();
    assert_contains(
        &output,
        "- end_datetime is **inclusive**, start_datetime is **inclusive** (heartrate, for a \
         sample at t): [t-1h, t] returned 2 samples (t: yes); [t, t+1h] returned 2 (t: yes)",
    );
    assert_contains(
        &output,
        "- Stability (heartrate, one 2-day window fetched twice): 2 then 2 samples; 0 only in \
         the first, 0 only in the second, 0 changed",
    );
    assert_contains(
        &output,
        "- heartrate: timestamp_unix set in 2 of 2 samples (null in 0); producer_timestamp set \
         in 0 (null in 0)",
    );
    // The scan (one 2-day window) plus two end_datetime and two stability requests.
    assert_eq!(setup.server.received_requests().await.unwrap().len(), 5);
}

#[tokio::test]
async fn get_by_id_mismatch_lists_the_differing_paths() {
    let setup = Setup::new().await;
    setup
        .list("daily_sleep", vec![daily_sleep("a", "2026-11-01")])
        .await;
    let mut fetched = daily_sleep("a", "2026-11-01");
    fetched["score"] = json!(81);
    fetched["contributors"]["timing"] = json!(99);
    setup.get("daily_sleep", fetched).await;

    let output = setup.verify("daily_sleep");

    // A changed document is not a model finding.
    output.assert_success();
    assert_contains(
        &output,
        "- get-by-ID of daily_sleep: decodes, differs from the listed document at \
         `contributors.timing`, `score`",
    );
    output.assert_no_secrets(&["81", "99"]);
}

#[tokio::test]
async fn a_rate_limit_stops_the_run_and_says_what_to_rerun() {
    let setup = Setup::new().await;
    serve_clean(&setup).await;
    Mock::given(method("GET"))
        .and(path(format!("{PREFIX}/tag")))
        .respond_with(ResponseTemplate::new(429))
        .mount(&setup.server)
        .await;

    let output = setup.verify("daily_sleep,tag,workout");

    assert_eq!(output.code(), Some(1), "{output:#?}");
    assert_line(
        &output,
        "- daily_sleep: 2 documents in 1 request, all decode, no unknown fields, no unknown \
         enum values",
    );
    assert_contains(
        &output,
        "**Stopped** at tag: rate limited (HTTP 429). Not attempted: workout. Rerun later with \
         `--endpoints tag,workout`.",
    );
    assert_contains(&output, "Verdict: INCOMPLETE");
    assert!(
        output
            .stderr
            .contains("ouraring: verify: stopped at tag: rate limited")
    );
    assert!(
        output
            .stderr
            .contains("not every endpoint could be checked")
    );
    // Nothing was requested after the rate limit: no workout, no probes.
    let requests = setup.server.received_requests().await.unwrap();
    assert!(requests.iter().all(|r| !r.url.path().contains("workout")));
    assert_eq!(requests.len(), 2);
    let report = setup.report();
    assert_eq!(report["verdict"], "incomplete");
    assert_eq!(report["stopped"]["endpoint"], "tag");
    assert_eq!(report["stopped"]["not_attempted"], json!(["workout"]));
}

#[tokio::test]
async fn a_missing_scope_fails_its_endpoint_and_the_run_goes_on() {
    let setup = Setup::new().await;
    serve_clean(&setup).await;
    Mock::given(method("GET"))
        .and(path(format!("{PREFIX}/daily_resilience")))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "detail": "Token is not authorized access stress scope."
        })))
        .expect(1)
        .mount(&setup.server)
        .await;
    Mock::given(method("POST"))
        .and(path("/oauth/token"))
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .mount(&setup.server)
        .await;

    let output = setup.verify("daily_resilience,daily_sleep");

    assert_eq!(output.code(), Some(1), "{output:#?}");
    assert_line(
        &output,
        "- daily_resilience: **failed** after 1 request: the login lacks the `stress` scope \
         (HTTP 401); log in again granting it (0 documents seen before)",
    );
    assert_line(
        &output,
        "- daily_sleep: 2 documents in 1 request, all decode, no unknown fields, no unknown \
         enum values",
    );
    assert!(!output.stdout.contains("**Stopped**"), "{}", output.stdout);
    assert_contains(&output, "Verdict: INCOMPLETE");
    let report = setup.report();
    assert_eq!(report["verdict"], "incomplete");
    assert_eq!(report["stopped"], Value::Null);
    assert_eq!(
        report["endpoints"][0]["status"],
        json!({"status": "failed", "error": {"kind": "missing_scope", "scope": "stress"}})
    );
}

#[tokio::test]
async fn usage_errors() {
    let setup = Setup::new().await;
    let output = setup.sandbox.run(&["verify"]);
    assert_eq!(output.code(), Some(2));
    assert!(output.stderr.contains("--since"), "{output:#?}");
    setup
        .sandbox
        .run(&["verify", "--since", "2026-11-02", "--until", "2026-11-01"])
        .assert_failure(2, "is after --until");
    setup
        .sandbox
        .run(&["verify", "--since", "2026-11-01", "--endpoints", "nope"])
        .assert_failure(2, "unknown endpoint `nope`");
    assert!(setup.server.received_requests().await.unwrap().is_empty());
}

// --- Canaries -----------------------------------------------------------------

/// Substrings of every value the canary responses hold. None may appear in
/// the output, in any case.
const NEEDLES: [&str; 6] = [
    "canary",
    "987654321",
    "1987-06-05",
    "04:03:02",
    "19870605",
    "someone@",
];
const CANARY_STRING: &str = "CANARY string value";
const CANARY_INTEGER: i64 = 987654321;
const CANARY_FLOAT: f64 = 987654321.125;
const CANARY_DATE: &str = "1987-06-05";
const CANARY_DATETIME: &str = "1987-06-05T04:03:02.125+09:00";
const CANARY_EMAIL: &str = "canary.someone@example.invalid";

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../ouraring/tests/fixtures")
}

fn fixture(file: &str) -> Value {
    serde_json::from_slice(&std::fs::read(fixtures().join(file)).unwrap()).unwrap()
}

/// A real-shaped document of each endpoint, from the library's fixtures.
fn base_document(endpoint: &str) -> Value {
    match endpoint {
        "personal_info" => fixture("personal_info_spec.json"),
        "heartrate" => fixture("heartrate_spec.json")["data"][0].clone(),
        _ => fixture(&format!("sandbox/{endpoint}_list.json"))["data"][0].clone(),
    }
}

fn fits<T: DeserializeOwned>(document: &Value) -> bool {
    serde_json::from_value::<T>(document.clone()).is_ok()
}

/// Whether `document` decodes into the model of `endpoint`.
fn decodes(endpoint: &str, document: &Value) -> bool {
    match endpoint {
        "daily_activity" => fits::<DailyActivity>(document),
        "daily_cardiovascular_age" => fits::<DailyCardiovascularAge>(document),
        "daily_readiness" => fits::<DailyReadiness>(document),
        "daily_resilience" => fits::<DailyResilience>(document),
        "daily_sleep" => fits::<DailySleep>(document),
        "daily_spo2" => fits::<DailySpo2>(document),
        "daily_stress" => fits::<DailyStress>(document),
        "enhanced_tag" => fits::<EnhancedTag>(document),
        "heartrate" => fits::<HeartRate>(document),
        "personal_info" => fits::<PersonalInfo>(document),
        "rest_mode_period" => fits::<RestModePeriod>(document),
        "ring_battery_level" => fits::<RingBatteryLevel>(document),
        "ring_configuration" => fits::<RingConfiguration>(document),
        "session" => fits::<Session>(document),
        "sleep" => fits::<Sleep>(document),
        "sleep_time" => fits::<SleepTime>(document),
        "tag" => fits::<Tag>(document),
        "vO2_max" => fits::<Vo2Max>(document),
        "workout" => fits::<Workout>(document),
        other => panic!("no model for {other}"),
    }
}

/// The JSON pointers of every scalar (and null) in `value`.
fn leaves(value: &Value, at: &str, out: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (key, child) in map {
                leaves(child, &format!("{at}/{key}"), out);
            }
        }
        Value::Array(items) => {
            for (i, child) in items.iter().enumerate() {
                leaves(child, &format!("{at}/{i}"), out);
            }
        }
        _ => out.push(at.to_owned()),
    }
}

/// Replaces every scalar of the base document by a canary of a kind the
/// model accepts there: a string where a string is (enum values included,
/// which then land in `Unknown`), a date or date-time where one is, the
/// canary numbers where numbers are, and canaries in `null` fields where
/// the model takes one. Adds unknown fields holding canaries too.
fn canary_document(endpoint: &str, id: &str) -> Value {
    let mut document = base_document(endpoint);
    let mut pointers = Vec::new();
    leaves(&document, "", &mut pointers);
    for pointer in pointers {
        let original = document.pointer(&pointer).unwrap().clone();
        let candidates: Vec<Value> = if pointer == "/id" {
            vec![json!(id)]
        } else if pointer == "/email" {
            vec![json!(CANARY_EMAIL)]
        } else {
            match &original {
                Value::Bool(_) => vec![],
                Value::Number(n) if n.is_f64() => vec![json!(CANARY_FLOAT)],
                Value::Number(_) => vec![json!(CANARY_INTEGER), json!(CANARY_FLOAT)],
                _ => vec![
                    json!(CANARY_STRING),
                    json!(CANARY_DATE),
                    json!(CANARY_DATETIME),
                    json!(CANARY_INTEGER),
                    json!(CANARY_FLOAT),
                ],
            }
        };
        for candidate in candidates {
            *document.pointer_mut(&pointer).unwrap() = candidate;
            if decodes(endpoint, &document) {
                break;
            }
            *document.pointer_mut(&pointer).unwrap() = original.clone();
        }
    }
    let object = document.as_object_mut().unwrap();
    object.insert("zz_extra_text".into(), json!(CANARY_STRING));
    object.insert("zz_extra_number".into(), json!(CANARY_FLOAT));
    object.insert("zz_extra_nested".into(), json!({"inner_key": CANARY_DATE}));
    assert!(decodes(endpoint, &document), "{endpoint}: {document}");
    document
}

/// Copies of `good` that each break one scalar with a canary of the wrong
/// kind, kept when the model rejects them.
fn failing_documents(endpoint: &str, good: &Value) -> Vec<Value> {
    let mut pointers = Vec::new();
    leaves(good, "", &mut pointers);
    let mut failing = Vec::new();
    for (i, pointer) in pointers.iter().enumerate() {
        let original = good.pointer(pointer).unwrap();
        let wrong = match original {
            Value::String(_) => vec![
                json!(CANARY_FLOAT),
                json!(format!("canary {CANARY_DATETIME}x")),
            ],
            Value::Number(_) | Value::Bool(_) => vec![json!(CANARY_STRING)],
            _ => vec![json!(CANARY_STRING), json!(CANARY_FLOAT)],
        };
        for (j, value) in wrong.into_iter().enumerate() {
            let mut document = good.clone();
            if pointer != "/id" && document.get("id").is_some() {
                document["id"] = json!(format!("canaryid-fail-{i}-{j}"));
            }
            *document.pointer_mut(pointer).unwrap() = value;
            if !decodes(endpoint, &document) {
                failing.push(document);
            }
        }
    }
    failing
}

fn assert_no_needles(what: &str, text: &str) {
    let lower = text.to_lowercase();
    for needle in NEEDLES.iter().chain(&SECRETS) {
        assert!(
            !lower.contains(&needle.to_lowercase()),
            "{needle:?} leaked into {what}:\n{text}"
        );
    }
}

/// Every endpoint answers with canary-filled documents that decode, and with
/// documents where one canary sits in a field that fails to decode (wrong
/// type, bad date). The run must find all of it and print none of it.
#[tokio::test]
async fn canaries_never_reach_the_output() {
    let setup = Setup::new().await;
    let mut failures = 0;
    for endpoint in ouraring::ENDPOINTS {
        let name = endpoint.name;
        let good = canary_document(name, &format!("canaryid-{name}"));
        if name == "personal_info" {
            Mock::given(method("GET"))
                .and(path(format!("{PREFIX}/{name}")))
                .respond_with(ResponseTemplate::new(200).set_body_json(&good))
                .mount(&setup.server)
                .await;
            continue;
        }
        let failing = failing_documents(name, &good);
        assert!(!failing.is_empty(), "{name}");
        failures += failing.len();
        let mut documents = vec![good.clone()];
        documents.extend(failing);
        setup.list(name, documents).await;
        setup.get(name, good).await;
    }

    let output = setup.verify_with(&["--since", "1987-06-01", "--until", "1987-06-30"]);

    assert_eq!(output.code(), Some(1), "{output:#?}");
    // The findings are there, without their values.
    assert!(
        output
            .stdout
            .contains("unknown field `zz_extra_text` (string ×1)")
    );
    assert!(
        output
            .stdout
            .contains("unknown field `zz_extra_nested` (object ×1)")
    );
    assert!(output.stdout.contains("<non-token string, 19 chars>"));
    assert!(
        output
            .stdout
            .contains("type mismatch: got float, expected string")
    );
    assert!(output.stdout.contains("unparseable string"));
    assert!(
        output
            .stdout
            .contains("- personal_info: decodes; keys: `age` set")
    );
    assert!(output.stdout.contains("end_date is **inclusive**"));
    assert!(output.stdout.contains("get-by-ID of daily_activity"));
    let report = std::fs::read_to_string(setup.report_file()).unwrap();
    let parsed: Value = serde_json::from_str(&report).unwrap();
    let counted: u64 = parsed["endpoints"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|e| e["decode_failures"].as_array().unwrap())
        .map(|f| f["count"].as_u64().unwrap())
        .sum();
    assert_eq!(counted, failures as u64);
    // None of the values.
    assert_no_needles("stdout", &output.stdout);
    assert_no_needles("stderr", &output.stderr);
    assert_no_needles("the report file", &report);
}

/// personal_info is a single object, so each of its failures needs a run.
#[tokio::test]
async fn personal_info_canaries_in_failing_fields_never_reach_the_output() {
    let good = canary_document("personal_info", "canaryid-personal");
    for failing in failing_documents("personal_info", &good) {
        let setup = Setup::new().await;
        Mock::given(method("GET"))
            .and(path(format!("{PREFIX}/personal_info")))
            .respond_with(ResponseTemplate::new(200).set_body_json(&failing))
            .mount(&setup.server)
            .await;

        let output = setup.verify("personal_info");

        assert_eq!(output.code(), Some(1), "{output:#?}");
        assert!(
            output
                .stdout
                .contains("- personal_info: 1 document in 1 request, **1 do not decode**")
        );
        assert!(
            output
                .stdout
                .contains("- personal_info: **does not decode**; keys: `age`")
        );
        let report = std::fs::read_to_string(setup.report_file()).unwrap();
        assert_no_needles("stdout", &output.stdout);
        assert_no_needles("stderr", &output.stderr);
        assert_no_needles("the report file", &report);
    }
}

// --- Live --------------------------------------------------------------------

/// Runs against Oura's sandbox; prints the report. It should show the known
/// sandbox deviations (see `crates/ouraring/tests/fixtures/README.md`).
#[test]
#[ignore = "network: talks to the Oura sandbox"]
fn sandbox_verify() {
    let root = tempfile::tempdir().unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_ouraring"))
        .args([
            "--sandbox",
            "verify",
            "--since",
            "2026-10-01",
            "--until",
            "2026-11-30",
        ])
        .env_clear()
        .env("XDG_CONFIG_HOME", root.path())
        .env("HOME", root.path())
        .env("TZ", "UTC")
        .output()
        .unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    println!("{stdout}");
    eprintln!("{}", String::from_utf8_lossy(&output.stderr));
    // Its only deviations are known (producer_timestamp) or accepted by the
    // models (no timestamp_unix), and the get-by-ID failures are probes.
    assert_eq!(output.status.code(), Some(0));
    assert!(stdout.contains("Verdict: MATCH"));
    assert!(stdout.contains("known field outside the spec `producer_timestamp` (null"));
    assert!(stdout.contains("- heartrate: timestamp_unix set in 0 of"));
    assert!(stdout.contains("failed: HTTP 500"));
    assert!(stdout.contains("- personal_info: not in the sandbox, not checked"));
}
