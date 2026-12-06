//! End-to-end tests of `ouraring sync`: the built binary against wiremock,
//! with the clock pinned by `OURARING_NOW` and the output in a tempdir.

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::*;
use serde_json::{Value, json};
use wiremock::matchers::{method, path, path_regex, query_param, query_param_is_missing};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// "Now" for every run: 2026-12-05 in UTC, so the local and UTC days agree.
const NOW: &str = "2026-12-05T12:00:00Z";
const PREFIX: &str = "/v2/usercollection";

/// Every endpoint `sync` fetches by default.
const SYNCED: [&str; 18] = [
    "daily_activity",
    "daily_cardiovascular_age",
    "daily_readiness",
    "daily_resilience",
    "daily_sleep",
    "daily_spo2",
    "daily_stress",
    "enhanced_tag",
    "heartrate",
    "rest_mode_period",
    "ring_battery_level",
    "ring_configuration",
    "session",
    "sleep",
    "sleep_time",
    "tag",
    "vO2_max",
    "workout",
];

struct Setup {
    server: MockServer,
    sandbox: Sandbox,
    _out_root: tempfile::TempDir,
    out: PathBuf,
}

impl Setup {
    async fn new() -> Self {
        let server = MockServer::start().await;
        let sandbox = Sandbox::new(&server.uri())
            .with_app()
            .env("TZ", "UTC")
            .env("OURARING_NOW", NOW);
        sandbox.store_valid_tokens();
        let out_root = tempfile::tempdir().unwrap();
        let out = out_root.path().join("oura");
        Self {
            server,
            sandbox,
            _out_root: out_root,
            out,
        }
    }

    fn sync(&self, extra: &[&str]) -> Output {
        let mut args = vec!["sync", "--out", self.out.to_str().unwrap()];
        args.extend_from_slice(extra);
        self.sandbox.run(&args)
    }

    fn file(&self, relative: &str) -> PathBuf {
        self.out.join(relative)
    }

    fn write(&self, relative: &str, text: &str) {
        let path = self.file(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn read(&self, relative: &str) -> String {
        fs::read_to_string(self.file(relative)).unwrap()
    }

    /// Every file under the output directory but the lock, by relative path.
    fn snapshot(&self) -> BTreeMap<String, Vec<u8>> {
        let mut files = BTreeMap::new();
        collect(&self.out, &self.out, &mut files);
        files.remove(".ouraring-sync.lock");
        files
    }

    /// Answers every endpoint not mounted otherwise with no documents.
    async fn mount_empty_fallback(&self) {
        Mock::given(method("GET"))
            .and(path_regex(r"^/v2/usercollection/[A-Za-z0-9_]+$"))
            .respond_with(ok(json!([])))
            .with_priority(u8::MAX)
            .mount(&self.server)
            .await;
    }

    async fn requests_to(&self, endpoint: &str) -> Vec<wiremock::Request> {
        let wanted = format!("{PREFIX}/{endpoint}");
        self.server
            .received_requests()
            .await
            .unwrap()
            .into_iter()
            .filter(|r| r.url.path() == wanted)
            .collect()
    }
}

fn collect(root: &Path, dir: &Path, files: &mut BTreeMap<String, Vec<u8>>) {
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        if path.is_dir() {
            collect(root, &path, files);
        } else {
            let relative = path
                .strip_prefix(root)
                .unwrap()
                .to_str()
                .unwrap()
                .to_owned();
            files.insert(relative, fs::read(&path).unwrap());
        }
    }
}

/// The file's inode, which changes when a file is replaced by a rename (on
/// other platforms a constant, and the assertions on it pass trivially).
fn inode(path: &Path) -> u64 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        fs::metadata(path).unwrap().ino()
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        0
    }
}

fn ok(data: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({"data": data, "next_token": null}))
}

fn query(request: &wiremock::Request) -> Vec<(String, String)> {
    request
        .url
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect()
}

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

fn daily_sleep_docs() -> Value {
    json!([
        {"id": "s2", "day": "2026-12-03", "score": 81, "extra_field": {"kept": true}},
        {"id": "s1", "day": "2026-12-01", "score": 80},
    ])
}

fn heartrate_samples() -> Value {
    json!([
        {"bpm": 61, "source": "awake", "timestamp": "2026-12-02T08:00:00+00:00"},
        {"bpm": 55, "source": "rest", "timestamp": "2026-12-01T23:00:00+00:00"},
        {"bpm": 54, "source": "sleep", "timestamp": "2026-12-01T23:00:00+00:00"},
        {"bpm": 60, "source": "awake", "timestamp": "2026-12-01T10:00:00+00:00"},
    ])
}

const DAILY_SLEEP_FILE: &str = "{\"day\":\"2026-12-01\",\"id\":\"s1\",\"score\":80}\n\
    {\"day\":\"2026-12-03\",\"extra_field\":{\"kept\":true},\"id\":\"s2\",\"score\":81}\n";
const HEARTRATE_DEC_1: &str = "{\"bpm\":60,\"source\":\"awake\",\"timestamp\":\"2026-12-01T10:00:00+00:00\"}\n\
     {\"bpm\":55,\"source\":\"rest\",\"timestamp\":\"2026-12-01T23:00:00+00:00\"}\n\
     {\"bpm\":54,\"source\":\"sleep\",\"timestamp\":\"2026-12-01T23:00:00+00:00\"}\n";
const HEARTRATE_DEC_2: &str =
    "{\"bpm\":61,\"source\":\"awake\",\"timestamp\":\"2026-12-02T08:00:00+00:00\"}\n";
const RING_FILE: &str =
    "{\"color\":\"silver\",\"id\":\"r1\"}\n{\"color\":\"black\",\"id\":\"r2\"}\n";

/// The three kinds of endpoint, answering whatever range is asked.
async fn mount_three(setup: &Setup) {
    Mock::given(method("GET"))
        .and(path(format!("{PREFIX}/daily_sleep")))
        .respond_with(ok(daily_sleep_docs()))
        .mount(&setup.server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("{PREFIX}/heartrate")))
        .respond_with(ok(heartrate_samples()))
        .mount(&setup.server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("{PREFIX}/ring_configuration")))
        .and(query_param_is_missing("start_date"))
        .respond_with(ok(json!([
            {"id": "r2", "color": "black"},
            {"id": "r1", "color": "silver"},
        ])))
        .mount(&setup.server)
        .await;
}

const THREE: &str = "daily_sleep,heartrate,ring_configuration";

#[tokio::test]
async fn first_sync_writes_the_expected_files() {
    let setup = Setup::new().await;
    mount_three(&setup).await;

    let output = setup.sync(&["--since", "2026-12-01", "--endpoints", THREE]);

    output.assert_success();
    assert_eq!(output.stdout, "");
    assert_eq!(
        output.stderr,
        "ouraring: daily_sleep: 2 fetched, 2 new, 0 updated, 2 total\n\
         ouraring: heartrate: 4 fetched, 4 new, 0 updated, 0 removed, 2 day files written\n\
         ouraring: ring_configuration: 2 fetched, 2 new, 0 updated, 2 total\n\
         ouraring: synced 3 endpoints into "
            .to_owned()
            + setup.out.to_str().unwrap()
            + "\n"
    );
    let expected: BTreeMap<String, Vec<u8>> = [
        ("daily_sleep.jsonl", DAILY_SLEEP_FILE),
        ("heartrate/2026-12-01.jsonl", HEARTRATE_DEC_1),
        ("heartrate/2026-12-02.jsonl", HEARTRATE_DEC_2),
        ("ring_configuration.jsonl", RING_FILE),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.as_bytes().to_vec()))
    .collect();
    assert_eq!(setup.snapshot(), expected);
    // Today is included: end_date is tomorrow. The start is a day early,
    // since daily_activity and sleep answer as if shifted by one day.
    let requests = setup.requests_to("daily_sleep").await;
    assert_eq!(requests.len(), 1);
    assert_eq!(
        query(&requests[0]),
        pairs(&[("start_date", "2026-11-30"), ("end_date", "2026-12-06")])
    );
    let requests = setup.requests_to("heartrate").await;
    assert_eq!(requests.len(), 1);
    assert_eq!(
        query(&requests[0]),
        pairs(&[
            ("start_datetime", "2026-12-01T00:00:00Z"),
            ("end_datetime", "2026-12-06T00:00:00Z")
        ])
    );
    assert_eq!(query(&setup.requests_to("ring_configuration").await[0]), []);
}

#[tokio::test]
async fn files_and_directories_are_private() {
    let setup = Setup::new().await;
    mount_three(&setup).await;

    setup
        .sync(&["--since", "2026-12-01", "--endpoints", THREE])
        .assert_success();

    assert_eq!(file_mode(&setup.out), 0o700);
    assert_eq!(file_mode(&setup.file("heartrate")), 0o700);
    for file in setup.snapshot().keys() {
        assert_eq!(file_mode(&setup.file(file)), 0o600, "{file}");
    }
    assert_eq!(file_mode(&setup.file(".ouraring-sync.lock")), 0o600);
}

#[tokio::test]
async fn a_second_run_requests_only_the_overlap_and_changes_nothing() {
    let setup = Setup::new().await;
    mount_three(&setup).await;
    setup
        .sync(&["--since", "2026-11-01", "--endpoints", THREE])
        .assert_success();
    let before = setup.snapshot();
    let unchanged = [
        "daily_sleep.jsonl",
        "heartrate/2026-12-02.jsonl",
        "ring_configuration.jsonl",
    ];
    let inodes_before: Vec<u64> = unchanged.iter().map(|f| inode(&setup.file(f))).collect();
    setup.server.reset().await;
    mount_three(&setup).await;

    let output = setup.sync(&["--endpoints", THREE]);

    output.assert_success();
    assert_eq!(setup.snapshot(), before);
    // Not even rewritten with the same bytes: a rewrite is a rename, which
    // gives the path a new inode.
    let inodes_after: Vec<u64> = unchanged.iter().map(|f| inode(&setup.file(f))).collect();
    assert_eq!(inodes_after, inodes_before, "{unchanged:?}");
    assert!(
        output
            .stderr
            .contains("daily_sleep: 2 fetched, 0 new, 0 updated, 2 total"),
        "{output:#?}"
    );
    assert!(
        output
            .stderr
            .contains("heartrate: 4 fetched, 0 new, 0 updated, 0 removed, 0 day files written"),
        "{output:#?}"
    );
    // 7 days before the newest stored day (2026-12-03), and one more, through
    // tomorrow.
    let requests = setup.requests_to("daily_sleep").await;
    assert_eq!(requests.len(), 1);
    assert_eq!(
        query(&requests[0]),
        pairs(&[("start_date", "2026-11-25"), ("end_date", "2026-12-06")])
    );
    // 2 UTC days before the newest day file (2026-12-02).
    let requests = setup.requests_to("heartrate").await;
    assert_eq!(requests.len(), 1);
    assert_eq!(
        query(&requests[0]),
        pairs(&[
            ("start_datetime", "2026-11-30T00:00:00Z"),
            ("end_datetime", "2026-12-06T00:00:00Z")
        ])
    );
}

/// Oura includes both bounds of a series request, so the sample on the
/// instant two windows share comes in both responses; it is counted and
/// stored once.
#[tokio::test]
async fn a_sample_on_a_window_boundary_is_stored_once() {
    let setup = Setup::new().await;
    let boundary = json!({"bpm": 2, "source": "rest", "timestamp": "2026-10-31T00:00:00+00:00"});
    Mock::given(method("GET"))
        .and(path(format!("{PREFIX}/heartrate")))
        .and(query_param("end_datetime", "2026-10-31T00:00:00Z"))
        .respond_with(ok(json!([
            {"bpm": 1, "source": "rest", "timestamp": "2026-10-30T23:59:59+00:00"},
            boundary,
        ])))
        .mount(&setup.server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("{PREFIX}/heartrate")))
        .and(query_param("start_datetime", "2026-10-31T00:00:00Z"))
        .respond_with(ok(json!([boundary])))
        .mount(&setup.server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("{PREFIX}/heartrate")))
        .and(query_param("start_datetime", "2026-11-30T00:00:00Z"))
        .respond_with(ok(json!([])))
        .mount(&setup.server)
        .await;

    let output = setup.sync(&["--endpoints", "heartrate", "--since", "2026-10-01"]);

    output.assert_success();
    assert!(
        output
            .stderr
            .contains("heartrate: 2 fetched, 2 new, 0 updated, 0 removed, 2 day files written"),
        "{output:#?}"
    );
    assert_eq!(setup.read("heartrate/2026-10-31.jsonl").lines().count(), 1);
    assert_eq!(setup.requests_to("heartrate").await.len(), 3);
}

#[tokio::test]
async fn since_on_a_later_run_backfills_but_never_starts_later() {
    let setup = Setup::new().await;
    setup.write("daily_sleep.jsonl", DAILY_SLEEP_FILE);
    Mock::given(method("GET"))
        .and(path(format!("{PREFIX}/daily_sleep")))
        .respond_with(ok(daily_sleep_docs()))
        .mount(&setup.server)
        .await;

    setup
        .sync(&["--endpoints", "daily_sleep", "--since", "2026-06-01"])
        .assert_success();
    setup
        .sync(&["--endpoints", "daily_sleep", "--since", "2026-12-04"])
        .assert_success();

    let starts: Vec<String> = setup
        .requests_to("daily_sleep")
        .await
        .iter()
        .map(|r| query(r)[0].1.clone())
        .collect();
    assert_eq!(starts, ["2026-05-31", "2026-11-25"]);
}

#[tokio::test]
async fn a_revised_document_replaces_the_stored_line_and_others_stay() {
    let setup = Setup::new().await;
    setup.write(
        "daily_sleep.jsonl",
        "{\"day\":\"2026-10-01\",\"id\":\"old\",\"score\":70}\n\
         {\"day\":\"2026-12-01\",\"id\":\"s1\",\"score\":80}\n",
    );
    Mock::given(method("GET"))
        .and(path(format!("{PREFIX}/daily_sleep")))
        .respond_with(ok(json!([
            {"id": "s1", "day": "2026-12-01", "score": 85},
            {"id": "s3", "day": "2026-12-04", "score": 90},
        ])))
        .mount(&setup.server)
        .await;
    // A consumer that is reading the file while sync runs.
    let mut reader = fs::File::open(setup.file("daily_sleep.jsonl")).unwrap();

    let output = setup.sync(&["--endpoints", "daily_sleep"]);

    output.assert_success();
    assert!(
        output
            .stderr
            .contains("daily_sleep: 2 fetched, 1 new, 1 updated, 3 total"),
        "{output:#?}"
    );
    // It still reads the complete old file: the new one replaced it whole.
    let mut old = String::new();
    std::io::Read::read_to_string(&mut reader, &mut old).unwrap();
    assert!(old.contains("\"score\":80"), "{old}");
    assert_eq!(
        setup.read("daily_sleep.jsonl"),
        "{\"day\":\"2026-10-01\",\"id\":\"old\",\"score\":70}\n\
         {\"day\":\"2026-12-01\",\"id\":\"s1\",\"score\":85}\n\
         {\"day\":\"2026-12-04\",\"id\":\"s3\",\"score\":90}\n"
    );
}

#[tokio::test]
async fn full_refetches_from_since_and_keeps_older_documents() {
    let setup = Setup::new().await;
    setup.write(
        "tag.jsonl",
        "{\"day\":\"2026-01-01\",\"id\":\"t0\"}\n{\"day\":\"2026-12-04\",\"id\":\"t1\"}\n",
    );
    Mock::given(method("GET"))
        .and(path(format!("{PREFIX}/tag")))
        .and(query_param("start_date", "2026-10-31"))
        .and(query_param("end_date", "2026-12-06"))
        .respond_with(ok(json!([{"id": "t1", "day": "2026-12-04", "x": 1}])))
        .expect(1)
        .mount(&setup.server)
        .await;

    setup
        .sync(&["--endpoints", "tag", "--full", "--since", "2026-11-01"])
        .assert_success();

    assert_eq!(
        setup.read("tag.jsonl"),
        "{\"day\":\"2026-01-01\",\"id\":\"t0\"}\n{\"day\":\"2026-12-04\",\"id\":\"t1\",\"x\":1}\n"
    );
}

#[tokio::test]
async fn pages_are_followed() {
    let setup = Setup::new().await;
    Mock::given(method("GET"))
        .and(path(format!("{PREFIX}/workout")))
        .and(query_param_is_missing("next_token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [{"id": "w2", "day": "2026-12-02"}],
            "next_token": "page-2",
        })))
        .expect(1)
        .mount(&setup.server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("{PREFIX}/workout")))
        .and(query_param("next_token", "page-2"))
        .and(query_param("start_date", "2026-11-30"))
        .respond_with(ok(json!([{"id": "w1", "day": "2026-12-01"}])))
        .expect(1)
        .mount(&setup.server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("{PREFIX}/heartrate")))
        .and(query_param_is_missing("next_token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [{"bpm": 50, "source": "rest", "timestamp": "2026-12-02T00:00:00Z"}],
            "next_token": "hr-2",
        })))
        .expect(1)
        .mount(&setup.server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("{PREFIX}/heartrate")))
        .and(query_param("next_token", "hr-2"))
        .respond_with(ok(
            json!([{"bpm": 51, "source": "rest", "timestamp": "2026-12-02T00:05:00Z"}]),
        ))
        .expect(1)
        .mount(&setup.server)
        .await;

    setup
        .sync(&["--endpoints", "workout,heartrate", "--since", "2026-12-01"])
        .assert_success();

    assert_eq!(
        setup.read("workout.jsonl"),
        "{\"day\":\"2026-12-01\",\"id\":\"w1\"}\n{\"day\":\"2026-12-02\",\"id\":\"w2\"}\n"
    );
    assert_eq!(setup.read("heartrate/2026-12-02.jsonl").lines().count(), 2);
}

#[tokio::test]
async fn a_failing_endpoint_is_left_untouched_while_the_others_complete() {
    let setup = Setup::new().await;
    let spo2 = "{\"day\":\"2026-11-01\",\"id\":\"o1\"}\n";
    setup.write("daily_spo2.jsonl", spo2);
    Mock::given(method("GET"))
        .and(path(format!("{PREFIX}/daily_spo2")))
        .respond_with(
            ResponseTemplate::new(403).set_body_json(json!({"detail": "missing scope spo2"})),
        )
        .mount(&setup.server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("{PREFIX}/daily_stress")))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({"detail": "Not Found"})))
        .mount(&setup.server)
        .await;
    mount_three(&setup).await;
    setup.mount_empty_fallback().await;

    let output = setup.sync(&["--since", "2026-12-01"]);

    output.assert_failure(1, "2 of 18 endpoints failed (daily_spo2, daily_stress)");
    assert!(
        output.stderr.contains("ouraring: daily_spo2: failed: "),
        "{output:#?}"
    );
    assert_eq!(setup.read("daily_spo2.jsonl"), spo2);
    assert!(!setup.file("daily_stress.jsonl").exists());
    // Endpoints after the failures were still synced.
    assert_eq!(setup.read("daily_sleep.jsonl"), DAILY_SLEEP_FILE);
    assert_eq!(setup.read("ring_configuration.jsonl"), RING_FILE);
    assert_eq!(setup.read("workout.jsonl"), "");
    for endpoint in SYNCED {
        assert_eq!(setup.requests_to(endpoint).await.len(), 1, "{endpoint}");
    }
}

#[tokio::test]
async fn the_rate_limit_stops_the_run() {
    let setup = Setup::new().await;
    Mock::given(method("GET"))
        .and(path(format!("{PREFIX}/daily_readiness")))
        .respond_with(ResponseTemplate::new(429))
        .mount(&setup.server)
        .await;
    setup.mount_empty_fallback().await;

    let output = setup.sync(&["--since", "2026-12-01"]);

    output.assert_failure(1, "stopped after daily_readiness failed");
    assert!(
        output.stderr.contains("not attempted: daily_resilience, "),
        "{output:#?}"
    );
    assert!(
        output
            .stderr
            .contains("ouraring: daily_cardiovascular_age: 0 fetched"),
        "{output:#?}"
    );
    // Endpoints before it completed; none after it was requested.
    assert!(setup.file("daily_activity.jsonl").exists());
    assert!(!setup.file("daily_readiness.jsonl").exists());
    for endpoint in &SYNCED[3..] {
        assert!(
            setup.requests_to(endpoint).await.is_empty(),
            "{endpoint} was requested"
        );
        assert!(!setup.file(&format!("{endpoint}.jsonl")).exists());
    }
}

#[tokio::test]
async fn a_corrupt_stored_line_fails_that_endpoint_without_touching_the_file() {
    let setup = Setup::new().await;
    let corrupt = "{\"day\":\"2026-11-01\",\"id\":\"a\"}\n{\"day\":\"2026-11-02\",\"id\":\n\
                   {\"day\":\"2026-11-03\",\"id\":\"c\"}\n";
    setup.write("daily_sleep.jsonl", corrupt);
    // 2026-12-01 differs from what Oura sends, so it would be rewritten; the
    // later 2026-12-02 is corrupt.
    let stale_day =
        "{\"bpm\":59,\"source\":\"awake\",\"timestamp\":\"2026-12-01T10:00:00+00:00\"}\n";
    setup.write("heartrate/2026-12-01.jsonl", stale_day);
    let corrupt_day =
        "{\"bpm\":61,\"source\":\"awake\",\"timestamp\":\"2026-12-02T08:00:00+00:00\"}\nnot json\n";
    setup.write("heartrate/2026-12-02.jsonl", corrupt_day);
    mount_three(&setup).await;

    let output = setup.sync(&["--endpoints", THREE]);

    output.assert_failure(1, "2 of 3 endpoints failed (daily_sleep, heartrate)");
    let daily_sleep_file = setup.file("daily_sleep.jsonl");
    assert!(
        output.stderr.contains(&format!(
            "daily_sleep: failed: {} line 2: not valid JSON",
            daily_sleep_file.display()
        )),
        "{output:#?}"
    );
    assert!(
        output
            .stderr
            .contains("2026-12-02.jsonl line 2: not valid JSON"),
        "{output:#?}"
    );
    assert_eq!(setup.read("daily_sleep.jsonl"), corrupt);
    assert_eq!(setup.read("heartrate/2026-12-02.jsonl"), corrupt_day);
    // The days the corrupt file shares a window with are not written either.
    assert_eq!(setup.read("heartrate/2026-12-01.jsonl"), stale_day);
    // A corrupt collection is found before it is fetched.
    assert!(setup.requests_to("daily_sleep").await.is_empty());
    assert_eq!(setup.read("ring_configuration.jsonl"), RING_FILE);
}

#[tokio::test]
async fn personal_info_is_never_requested_or_written() {
    let setup = Setup::new().await;
    Mock::given(method("GET"))
        .and(path(format!("{PREFIX}/personal_info")))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"id": "me", "email": "someone@example.com"})),
        )
        .mount(&setup.server)
        .await;
    setup.mount_empty_fallback().await;

    for list in ["personal_info", "daily_sleep,personal_info"] {
        let output = setup.sync(&["--since", "2026-12-01", "--endpoints", list]);
        output.assert_failure(2, "`personal_info` is never synced");
        assert!(output.stderr.contains("personal identifying data"));
    }
    assert!(setup.server.received_requests().await.unwrap().is_empty());
    assert!(!setup.out.exists());

    setup.sync(&["--since", "2026-12-01"]).assert_success();

    assert!(setup.requests_to("personal_info").await.is_empty());
    let files: Vec<String> = setup.snapshot().into_keys().collect();
    assert!(files.iter().all(|f| !f.contains("personal")), "{files:?}");
    assert_eq!(files.len(), SYNCED.len() - 2);
    for endpoint in SYNCED {
        assert_eq!(setup.requests_to(endpoint).await.len(), 1, "{endpoint}");
    }
}

#[tokio::test]
async fn a_first_run_needs_since() {
    let setup = Setup::new().await;
    setup.write("daily_sleep.jsonl", DAILY_SLEEP_FILE);

    let output = setup.sync(&["--endpoints", THREE]);

    output.assert_failure(
        2,
        "nothing is stored yet for heartrate; pass --since YYYY-MM-DD",
    );
    assert!(output.stderr.contains("--since 2026-11-05"), "{output:#?}");
    assert!(setup.server.received_requests().await.unwrap().is_empty());
    for args in [
        &["--full"][..],
        &["--since", "2026-12-06"],
        &["--endpoints", "nope", "--since", "2026-12-01"],
    ] {
        let output = setup.sync(args);
        assert_eq!(output.code(), Some(2), "{output:#?}");
    }
    assert!(setup.server.received_requests().await.unwrap().is_empty());
    assert_eq!(setup.read("daily_sleep.jsonl"), DAILY_SLEEP_FILE);
}

#[tokio::test]
async fn an_endpoint_without_data_counts_as_synced() {
    let setup = Setup::new().await;
    setup.mount_empty_fallback().await;

    setup
        .sync(&[
            "--endpoints",
            "tag,ring_battery_level",
            "--since",
            "2026-01-01",
        ])
        .assert_success();
    assert_eq!(setup.read("tag.jsonl"), "");
    assert!(setup.file("ring_battery_level").is_dir());

    // No --since needed now; only the overlap is requested.
    setup
        .sync(&["--endpoints", "tag,ring_battery_level"])
        .assert_success();
    let tags = setup.requests_to("tag").await;
    assert_eq!(tags.len(), 2);
    assert_eq!(
        query(&tags[1])[0],
        pairs(&[("start_date", "2026-11-27")])[0]
    );
    // The first run asked in 30-day windows from 2026-01-01; the second asks once.
    let battery = setup.requests_to("ring_battery_level").await;
    assert_eq!(battery.len(), 12 + 1);
    assert_eq!(
        query(&battery[12])[0],
        pairs(&[("start_datetime", "2026-12-03T00:00:00Z")])[0]
    );
}

#[tokio::test]
async fn a_second_run_fails_fast_while_another_holds_the_lock() {
    let setup = Setup::new().await;
    setup.mount_empty_fallback().await;
    fs::create_dir_all(&setup.out).unwrap();
    let lock = fs::File::create(setup.file(".ouraring-sync.lock")).unwrap();
    lock.lock().unwrap();

    let started = Instant::now();
    let output = setup.sync(&["--since", "2026-12-01"]);

    output.assert_failure(1, "another `ouraring sync` is writing to");
    assert!(started.elapsed() < Duration::from_secs(10));
    assert!(setup.server.received_requests().await.unwrap().is_empty());
    assert!(setup.snapshot().is_empty());

    drop(lock);
    setup.sync(&["--since", "2026-12-01"]).assert_success();
}

#[tokio::test]
async fn temporary_files_left_by_a_crash_are_removed_and_never_read() {
    let setup = Setup::new().await;
    setup.write("daily_sleep.jsonl", DAILY_SLEEP_FILE);
    // What a run killed between writing and renaming leaves behind.
    setup.write(".daily_sleep.jsonl.4242.tmp", "{\"day\":\"2026-12-0");
    setup.write(
        ".tag.jsonl.4242.tmp",
        "{\"day\":\"2026-12-04\",\"id\":\"ghost\"}\n",
    );
    setup.write("heartrate/.2026-12-04.jsonl.4242.tmp", "{\"bpm\":");
    setup.write("heartrate/2026-12-02.jsonl", HEARTRATE_DEC_2);
    mount_three(&setup).await;
    setup.mount_empty_fallback().await;

    let output = setup.sync(&[
        "--endpoints",
        "daily_sleep,heartrate,tag",
        "--since",
        "2026-12-01",
    ]);

    output.assert_success();
    assert_eq!(
        setup.snapshot().into_keys().collect::<Vec<_>>(),
        [
            "daily_sleep.jsonl",
            "heartrate/2026-12-01.jsonl",
            "heartrate/2026-12-02.jsonl",
            "tag.jsonl"
        ]
    );
    assert_eq!(setup.read("tag.jsonl"), "");
    // The leftover day did not count as stored: heartrate resumed from the
    // newest real day file (2026-12-02), not from 2026-12-04.
    assert_eq!(
        query(&setup.requests_to("heartrate").await[0])[0],
        pairs(&[("start_datetime", "2026-11-30T00:00:00Z")])[0]
    );
}

#[tokio::test]
async fn quiet_prints_nothing_on_success_but_still_reports_failures() {
    let setup = Setup::new().await;
    mount_three(&setup).await;

    let output = setup.sync(&["--endpoints", THREE, "--since", "2026-12-01", "-q"]);

    output.assert_success();
    assert_eq!(output.stderr, "");
    assert_eq!(output.stdout, "");

    setup.write("daily_sleep.jsonl", "garbage\n");
    let output = setup.sync(&["--endpoints", THREE, "--quiet"]);
    output.assert_failure(1, "1 of 3 endpoints failed (daily_sleep)");
    assert!(
        output.stderr.contains("daily_sleep: failed:"),
        "{output:#?}"
    );
    assert!(!output.stderr.contains("heartrate:"), "{output:#?}");
}

#[tokio::test]
async fn without_a_login_the_run_stops_at_the_first_endpoint() {
    let server = MockServer::start().await;
    let sandbox = Sandbox::new(&server.uri())
        .with_app()
        .env("OURARING_NOW", NOW);
    let out = tempfile::tempdir().unwrap();

    let output = sandbox.run(&[
        "sync",
        "--out",
        out.path().to_str().unwrap(),
        "--since",
        "2026-12-01",
    ]);

    output.assert_failure(1, "stopped after daily_activity failed");
    assert!(
        output.stderr.contains("run `ouraring login`"),
        "{output:#?}"
    );
    assert_eq!(output.stderr.matches("failed:").count(), 1, "{output:#?}");
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_rejected_login_stops_the_run() {
    let setup = Setup::new().await;
    // The refresh yields the same access token, so the library gives up with
    // `Error::Unauthorized` instead of retrying.
    Mock::given(method("POST"))
        .and(path("/oauth/token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "access_token": STORED_ACCESS,
            "refresh_token": STORED_REFRESH,
            "expires_in": 86400,
            "token_type": "bearer",
        })))
        .mount(&setup.server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("{PREFIX}/daily_activity")))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({"detail": "invalid token"})))
        .mount(&setup.server)
        .await;
    setup.mount_empty_fallback().await;

    let output = setup.sync(&["--since", "2026-12-01"]);

    output.assert_failure(1, "stopped after daily_activity failed");
    assert!(
        output.stderr.contains("run `ouraring login`"),
        "{output:#?}"
    );
    assert_eq!(output.stderr.matches("failed:").count(), 1, "{output:#?}");
    for endpoint in &SYNCED[1..] {
        assert!(
            setup.requests_to(endpoint).await.is_empty(),
            "{endpoint} was requested"
        );
    }
}

/// Oura answers a missing scope with 401; that is a problem of the endpoint,
/// not of the login, so the other endpoints are still synced and the token
/// is not refreshed.
#[tokio::test]
async fn a_missing_scope_fails_only_its_endpoint() {
    let setup = Setup::new().await;
    Mock::given(method("POST"))
        .and(path("/oauth/token"))
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .mount(&setup.server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("{PREFIX}/daily_resilience")))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "detail": "Token is not authorized access stress scope."
        })))
        .expect(1)
        .mount(&setup.server)
        .await;
    for endpoint in ["ring_battery_level", "ring_configuration"] {
        Mock::given(method("GET"))
            .and(path(format!("{PREFIX}/{endpoint}")))
            .respond_with(ResponseTemplate::new(401).set_body_json(json!({
                "detail": "Token is not authorized access ring_configuration scope."
            })))
            .expect(1)
            .mount(&setup.server)
            .await;
    }
    setup.mount_empty_fallback().await;

    let output = setup.sync(&["--since", "2026-12-01"]);

    output.assert_failure(
        1,
        "3 of 18 endpoints failed (daily_resilience, ring_battery_level, ring_configuration)",
    );
    assert!(
        output.stderr.contains(
            "ouraring: daily_resilience: failed: the Oura login was not granted the `stress` \
             scope"
        ),
        "{output:#?}"
    );
    assert!(
        output
            .stderr
            .contains("with this CLI, run `ouraring login` (its default scopes include `stress`)"),
        "{output:#?}"
    );
    assert!(!output.stderr.contains("stopped after"), "{output:#?}");
    for endpoint in SYNCED {
        assert_eq!(setup.requests_to(endpoint).await.len(), 1, "{endpoint}");
    }
    assert!(setup.file("daily_sleep.jsonl").exists());
}

/// A response body written by hand, so that its numbers reach the CLI
/// spelled exactly as here (`json!` would normalize them).
fn ok_text(data: &str) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_raw(
        format!("{{\"data\": {data}, \"next_token\": null}}"),
        "application/json",
    )
}

/// Numbers that `serde_json::Value` would write differently: a trailing
/// zero, a float that only round-trips with every digit, an exponent, a
/// negative zero, an integer beyond `u64`, and 17-digit floats (one is the
/// f64 closest to 0.1, so it would come back as `0.1`).
const ODD_NUMBERS: &str = "\"n1\": 1.10, \"n2\": 0.30000000000000004, \"n3\": 1e3, \"n4\": -0.0, \
     \"n5\": 98765432109876543210, \"n6\": 0.10000000000000001, \"n7\": [1.2345678901234567, 1E+2]";
/// [`ODD_NUMBERS`] as a stored line has them: every token as sent, keys sorted.
const ODD_NUMBERS_STORED: &str = "\"n1\":1.10,\"n2\":0.30000000000000004,\"n3\":1e3,\"n4\":-0.0,\
     \"n5\":98765432109876543210,\"n6\":0.10000000000000001,\"n7\":[1.2345678901234567,1E+2]";

#[tokio::test]
async fn numbers_are_stored_as_oura_spelled_them_and_a_rerun_changes_nothing() {
    let setup = Setup::new().await;
    let mount = || async {
        Mock::given(method("GET"))
            .and(path(format!("{PREFIX}/daily_sleep")))
            .respond_with(ok_text(&format!(
                "[{{\"id\": \"s1\", \"day\": \"2026-12-01\", {ODD_NUMBERS}}}]"
            )))
            .mount(&setup.server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("{PREFIX}/heartrate")))
            .respond_with(ok_text(&format!(
                "[{{\"timestamp\": \"2026-12-01T10:00:00+00:00\", \"source\": \"awake\", \
                 \"bpm\": 60.50, {ODD_NUMBERS}}}]"
            )))
            .mount(&setup.server)
            .await;
    };
    mount().await;

    setup
        .sync(&[
            "--since",
            "2026-12-01",
            "--endpoints",
            "daily_sleep,heartrate",
        ])
        .assert_success();

    assert_eq!(
        setup.read("daily_sleep.jsonl"),
        format!("{{\"day\":\"2026-12-01\",\"id\":\"s1\",{ODD_NUMBERS_STORED}}}\n")
    );
    assert_eq!(
        setup.read("heartrate/2026-12-01.jsonl"),
        format!(
            "{{\"bpm\":60.50,{ODD_NUMBERS_STORED},\"source\":\"awake\",\
             \"timestamp\":\"2026-12-01T10:00:00+00:00\"}}\n"
        )
    );

    // The same numbers again: nothing is updated or rewritten.
    let before = setup.snapshot();
    let files = ["daily_sleep.jsonl", "heartrate/2026-12-01.jsonl"];
    let inodes_before: Vec<u64> = files.iter().map(|f| inode(&setup.file(f))).collect();
    setup.server.reset().await;
    mount().await;

    let output = setup.sync(&["--endpoints", "daily_sleep,heartrate"]);

    output.assert_success();
    assert!(
        output
            .stderr
            .contains("daily_sleep: 1 fetched, 0 new, 0 updated, 1 total"),
        "{output:#?}"
    );
    assert!(
        output
            .stderr
            .contains("heartrate: 1 fetched, 0 new, 0 updated, 0 removed, 0 day files written"),
        "{output:#?}"
    );
    assert_eq!(setup.snapshot(), before);
    let inodes_after: Vec<u64> = files.iter().map(|f| inode(&setup.file(f))).collect();
    assert_eq!(inodes_after, inodes_before);
}

/// ouraring 0.3 wrote numbers as `serde_json::Value` spells them. Such a
/// file still merges: a refetched document whose spelling differs is
/// replaced by Oura's spelling (once), one whose spelling agrees is left
/// alone, and lines that were not refetched stay byte for byte.
#[tokio::test]
async fn a_file_written_by_0_3_still_merges_and_takes_oura_spelling_once() {
    let setup = Setup::new().await;
    let old_file = "{\"day\":\"2026-10-01\",\"id\":\"old\",\"x\":1.0}\n\
                    {\"a\":1.1,\"day\":\"2026-12-01\",\"id\":\"s1\"}\n\
                    {\"a\":1.5,\"day\":\"2026-12-02\",\"id\":\"s2\"}\n";
    setup.write("daily_sleep.jsonl", old_file);
    Mock::given(method("GET"))
        .and(path(format!("{PREFIX}/daily_sleep")))
        .respond_with(ok_text(
            "[{\"id\": \"s1\", \"day\": \"2026-12-01\", \"a\": 1.10}, \
              {\"id\": \"s2\", \"day\": \"2026-12-02\", \"a\": 1.5}]",
        ))
        .mount(&setup.server)
        .await;

    let output = setup.sync(&["--endpoints", "daily_sleep"]);

    output.assert_success();
    assert!(
        output
            .stderr
            .contains("daily_sleep: 2 fetched, 0 new, 1 updated, 3 total"),
        "{output:#?}"
    );
    assert_eq!(
        setup.read("daily_sleep.jsonl"),
        "{\"day\":\"2026-10-01\",\"id\":\"old\",\"x\":1.0}\n\
         {\"a\":1.10,\"day\":\"2026-12-01\",\"id\":\"s1\"}\n\
         {\"a\":1.5,\"day\":\"2026-12-02\",\"id\":\"s2\"}\n"
    );

    // The next run finds Oura's spelling stored and writes nothing.
    let inode_before = inode(&setup.file("daily_sleep.jsonl"));
    let output = setup.sync(&["--endpoints", "daily_sleep"]);
    output.assert_success();
    assert!(
        output
            .stderr
            .contains("daily_sleep: 2 fetched, 0 new, 0 updated, 3 total"),
        "{output:#?}"
    );
    assert_eq!(inode(&setup.file("daily_sleep.jsonl")), inode_before);
}

#[tokio::test]
async fn sandbox_sync_uses_the_sandbox_paths() {
    let setup = Setup::new().await;
    Mock::given(method("GET"))
        .and(path_regex(r"^/v2/sandbox/usercollection/[A-Za-z0-9_]+$"))
        .respond_with(ok(json!([])))
        .mount(&setup.server)
        .await;
    let sandbox = Sandbox::new(&setup.server.uri()).env("OURARING_NOW", NOW);

    sandbox
        .run(&[
            "--sandbox",
            "sync",
            "--out",
            setup.out.to_str().unwrap(),
            "--since",
            "2026-12-01",
        ])
        .assert_success();

    let requests = setup.server.received_requests().await.unwrap();
    assert_eq!(requests.len(), SYNCED.len());
    assert!(!sandbox.config_dir().exists());
}

/// Runs against Oura's real sandbox: a first run, then an incremental one
/// that must leave every file byte for byte as the first wrote it.
///
/// `daily_cardiovascular_age` and `vO2_max` are left out: the sandbox dates
/// every one of their documents 2021-01-01 whatever range is asked, so the
/// second run resumes from 2020-12-25 and (correctly) stores the years of
/// fake documents the sandbox then makes up.
#[test]
#[ignore = "talks to Oura's sandbox over the network"]
fn live_sandbox_sync_twice_is_stable() {
    let sandbox = Sandbox::new("https://api.ouraring.com");
    let out_root = tempfile::tempdir().unwrap();
    let out = out_root.path().join("oura");
    let endpoints = SYNCED
        .into_iter()
        .filter(|e| !matches!(*e, "daily_cardiovascular_age" | "vO2_max"))
        .collect::<Vec<_>>()
        .join(",");
    let sync = |extra: &[&str]| {
        let mut args = vec![
            "--sandbox",
            "sync",
            "--out",
            out.to_str().unwrap(),
            "--endpoints",
            &endpoints,
        ];
        args.extend_from_slice(extra);
        let started = Instant::now();
        let output = sandbox.run(&args);
        output.assert_success();
        eprintln!("run took {:?}:\n{}", started.elapsed(), output.stderr);
        let mut files = BTreeMap::new();
        collect(&out, &out, &mut files);
        files
    };

    let before = sync(&["--since", "2026-11-01"]);
    let after = sync(&[]);

    assert!(before.len() > 10, "{:?}", before.keys());
    assert_eq!(
        before.keys().collect::<Vec<_>>(),
        after.keys().collect::<Vec<_>>()
    );
    for (file, bytes) in &before {
        assert!(after[file] == *bytes, "{file} changed");
    }
}
