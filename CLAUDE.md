# CLAUDE.md

Guidance for Claude Code (and other contributors) working in this repository.

`ouraring` is an unofficial, typed async Rust client for the Oura Ring API v2;
`ouraring-cli` is a small command-line tool (binary `ouraring`) built on it.

## Commands

```sh
cargo build --workspace
cargo test --workspace --all-features
cargo test -p ouraring <test_name>            # a single test (substring match)
cargo test --workspace --no-fail-fast -- --ignored  # live sandbox tests (network); without
                                              # --no-fail-fast the known get-by-ID 500 skips the CLI's
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo clippy -p ouraring --no-default-features --all-targets -- -D warnings  # no TLS backend
cargo test -p ouraring --no-default-features   # includes tests/no_tls.rs
cargo fmt --all --check
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --all-features
cargo package --list -p ouraring --allow-dirty  # check what ships to crates.io
cargo package -p ouraring -p ouraring-cli --allow-dirty  # together: the CLI needs the unpublished lib
cargo semver-checks -p ouraring   # API vs the newest crates.io release (CI job `semver`)
cargo run -p ouraring-cli -- --sandbox list daily_sleep  # try the CLI against the sandbox
```

MSRV is 1.89 (checked in CI); develop on stable. There is no `rust-toolchain.toml`.

## Repository layout

- `Cargo.toml`: workspace root; shared package metadata and lints
- `crates/ouraring/`: the library crate
- `crates/ouraring-cli/`: the CLI crate (binary `ouraring`)
- `spec/openapi-<version>.json`: the Oura OpenAPI spec, the source of truth for types
- `.github/workflows/ci.yml`: fmt, clippy, test (stable and MSRV), doc, package,
  semver (`cargo semver-checks` of `ouraring` against its newest crates.io release)
- `LICENSE-MIT`, `LICENSE-APACHE`: symlinked into each crate so they ship in the package
- `CHANGELOG.md`: Keep a Changelog; add entries under `[Unreleased]`

## Library architecture (`crates/ouraring/src/`)

One small module per concern:

- `client.rs`: `Client` (an `Arc<Inner>`, cheap to clone) and `ClientBuilder`
- `http.rs`: the request pipeline, `Client::get_json`, used by every endpoint, and
  the status-to-`Error` mapping and decoding shared with `webhook::Admin`
- `auth.rs`: `AccessToken`, `TokenSource` (also for `Arc<T>`, forwarding both
  methods), `StaticToken`, and the private `DynTokenSource` that type-erases a
  source (boxed futures) so `Client` is not generic
- `retry.rs`: `RetryPolicy` (HTTP 429 handling)
- `error.rs`: `Error`, `ValidationIssue`, `Result`
- `pages.rs`: `Pages<T>` / `Page<T>`, the lazy pager that follows `next_token`.
  `next_page` returns items buffered by `next` before requesting more; a
  response that repeats the token just sent ends paging with `Error::InvalidResponse`.
  Paging tests wrap calls in `within_test_timeout` so a looping pager fails instead of hanging
- `endpoint.rs`: `Document` / `Sample` / `Record` (sealed), `Collection<T>`, `Series<T>`,
  `Listing<T>`, `Raw`, the `ENDPOINTS` table, and the allow-lists for document IDs and raw paths
- `range.rs`: `DateRange`, `DateTimeRange`, and the 30-day window split
- `offset_datetime.rs`: `OffsetDateTime` (instant + UTC offset; jiff's
  `ZonedDateTime` cannot parse offset-only strings)
- `models/`: response types; `models/mod.rs` holds the model macros
- `oauth/`: the public `ouraring::oauth` module (see "OAuth2" below)
- `webhook/`: the public `ouraring::webhook` module (see "Webhooks" below)

### OAuth2 (`oauth/`)

- `app.rs`: `App` (client credentials, endpoints) runs authorize / exchange /
  refresh / revoke. Token requests are form posts with the client credentials
  in the body; error bodies `{"error", "error_description"}` become
  `Error::OAuth`, anything else `Error::Api`. Revoke is `POST
  /oauth/revoke?access_token=..` (GET answers 405).
- `pkce.rs`: `PkceVerifier`, `AuthorizationRequest`, random `state`
  (`getrandom`, 256 bits), constant-time compare. `redirect.rs`: `parse_redirect`.
- `token_set.rs`: `TokenSet` and its stored JSON shape (flat; only ever add
  optional fields, pinned by a golden test).
- `store.rs`: `TokenStore` (`load`, `save`, `lock` returning a `StoreLock`
  guard; default no-op; also for `Arc<S>`, forwarding `lock` too), `MemoryTokenStore`. `file_store.rs`: `FileTokenStore`
  (temp file + fsync + rename, 0600 / 0700, `File::lock` on `<path>.lock` in
  `spawn_blocking`).
- `refreshing.rs`: `RefreshingTokenSource`; clones share the `Arc`ed state
  mutex, so they act as one source. Its tests (fake clock via the
  `#[cfg(test)]` `with_clock`) live in `refreshing/tests.rs`.

The refresh ordering is the invariant everything else serves. Oura's refresh
tokens are single-use, so a refreshed token set that is not persisted locks
the user out. Inside the in-process mutex, then the store's `lock()`:

1. Save tokens left unsaved by an earlier failed save (never refresh again).
2. Reload the store: if another source or process already refreshed, adopt.
3. Refresh; **save before** updating memory or returning. A failed save
   returns the error and keeps the tokens as `unsaved`.
4. `invalid_grant`: reload once more (a store without a lock may have been
   rotated), else `Error::ReauthRequired`.

The critical section runs in a `tokio::spawn`ed task holding both guards, so a
cancelled request cannot drop freshly refreshed tokens. Each safeguard has a
test that fails without it (unsaved retry, mutex, reload, spawn, file lock).

### Webhooks (`webhook/`)

- `admin.rs`: `Admin`, a second self-contained HTTP user like `oauth::App`
  (own lazily built `reqwest::Client`). Configuration errors surface where
  they are made: `App::with_endpoints` / `Admin::with_base_url` return
  `Result`; `new` stays infallible, so empty credentials and a bad user agent
  fail at call time (like `ClientBuilder::build`). It sends
  `x-client-id` / `x-client-secret` (the secret header marked sensitive),
  never `Authorization`. IDs go through `validate_document_id`. Errors use
  the shared `http::error_from_response` (with `CredentialKind::ClientCredentials`, so 401/403 messages give webhook advice) and bodies `http::decode_response`;
  429 is not retried. Spec 1.43 says Oura answers 403 (not 404) for an unknown
  subscription ID; no subscription call has been made against production yet
  (the module docs list what is unverified).
- `model.rs`: `Subscription` (response rules; `expiration_time` also accepts
  a date-time without offset, as UTC, since the spec says only `date-time`), `Operation`, `DataType`
  (`string_enum!`, reached through `crate::models::{string_enum, impl_extra}`),
  and the serialize-only request types (private fields, `with_*` for optional
  ones, `None` left out of the JSON, verification token redacted in `Debug`).
- `verification.rs`: `challenge_response`, the pure answer to Oura's
  verification GET. No event type and no signature check: the docs show both
  only by example (see the module docs).
- `tests/spec_conformance.rs` checks the request bodies (`requests()`) and that
  the `/v2/webhook/*` operations equal what `Admin` sends to a mock server.

### Request pipeline (`http.rs`)

1. Get a token from the `TokenSource`.
2. `GET {base_url}{path}?{query}` with `Authorization: Bearer` and `User-Agent`.
3. 401: if its `detail` starts with "Token is not authorized" AND has a
   "scope" word (Oura's answer for a missing scope, matched loosely, scope =
   the word before "scope"), `Error::InsufficientScope` with no renew and no
   retry. The prefix alone is not enough: Oura's text for an expired token is
   unknown, and a wrong scope error would stop refreshing for good, while a
   wrong `Unauthorized` costs one refresh. Otherwise call
   `renew(&rejected)` once; a different token is retried once, otherwise
   `Error::Unauthorized`. A second 401 is never renewed again.
4. 429: if `Retry-After` parses as integer seconds, retries remain and the wait
   is at most `max_wait`, sleep and retry; otherwise `Error::RateLimited` with
   all five rate-limit headers.
5. Other non-2xx: 400/403/404 (`{"detail": "..."}`), 422 (detail array) and
   anything else (`Error::Api`, body truncated to 1 KiB).
6. Decode with `serde_path_to_error`. `Error::Decode` carries the JSON path
   (plus the field name for a missing field) and a `DecodeReason`, never the
   body or serde's message: serde quotes the failing value, which is health
   data. `decode_reason.rs` reads the message's fixed words (`invalid type: `,
   the `Unexpected` word, the `, expected ` tail, `missing field \``) into
   closed enums and drops it; unrecognised custom errors (jiff,
   `OffsetDateTime`) become `Unparseable`. The canary test in
   `tests/client.rs` (`decode_errors_never_show_the_value_that_failed`) checks
   `Display`, `Debug` and the `source()` chain. The CLI's `verify/decode.rs`
   keeps its own richer classification (it has the raw node); the two are
   deliberately not shared.

Typed endpoints build their path as `<prefix>/<T::PATH>`, where the prefix is
`/v2/usercollection` or, in sandbox mode, `/v2/sandbox/usercollection`.
`Raw` sends the path and query it is given verbatim and filters nothing.

`Collection::list(range)` means "the documents whose `Document::day()` is in
`range`", with Rust's range semantics (`DateRange` implements `RangeBounds`).
Oura's bounds differ per endpoint (production 2026-12-06: most include both
`start_date` and `end_date`; `daily_activity` and `sleep` are shifted by one
day, apparently filtering on a UTC instant; the sandbox excludes `end_date`),
so the request is one day wider on each side
(`DateRange::widened_query`) and `Pages` drops the documents outside `range`
(`Pages::filtered`); a page can be empty while more follow, and `next_token`
is Oura's. An empty range sends nothing; a bound at `Date::MIN` / `MAX` is
`Error::InvalidArgument`.

`Series::list(range)` means "the samples whose `Sample::timestamp()` is in
`range`": `DateTimeRange` is `a..b` or `a..=b` (`end_included`, `RangeBounds`).
`DateTimeRange::windows` partitions it into windows of at most 30 days
(`[a,b)`, ..., the last ending as the range does). Production includes both
`start_datetime` and `end_datetime`, so a sample on a shared instant comes in
two responses; `Pages::filtered_by_window` keeps each window's own part, so it
is yielded once. An included end is requested one second late (inclusive
ranges are split one second shorter so that stays within 30 days). The CLI's
`list` (`Keep::Window`) and `sync` (`window.contains` before bucketing, and in
`merge_day`) filter the same way; `verify` scans unfiltered on purpose, to
count the boundary duplicates.

### Adding an endpoint and its model

Every `/v2/usercollection/*` endpoint of spec 1.43 is implemented. For a new one:

1. Read the schema in `spec/openapi-<version>.json` (use `node -e`; there is no python).
2. Add `models/<name>.rs` and re-export the types from `models/mod.rs`.
3. Implement `Document` (date collection), `Sample` (datetime series) or `Record`
   (listed without a range) with `document!(Type, "path", day_field)` /
   `sample!` / `record!(Type, "path")`. The day field is the document's
   required date (`day`, or `start_day`).
4. Add the `Client` method returning `Collection<T>`, `Series<T>` or `Listing<T>`,
   and its row in `ENDPOINTS` (`endpoint.rs`, with the same `day_field`; a unit
   test lists every `Document` type) and in the crate docs' endpoint table.
5. Map each new schema in `tests/spec_conformance.rs` (`models()`) and add its
   `Model` impl in `tests/model_walk/mod.rs`, listing the fields that hold structs or enums;
   do the same in the CLI's `src/verify/model.rs` (its tests fail until you do).
6. Add the method to `tests/typed_calls/mod.rs`.
7. Record a sandbox fixture (see below), parse it in `tests/fixtures.rs` and add a
   row to `tests/fixtures/README.md`.

### Spec conformance test (`tests/spec_conformance.rs`)

It reads the single `spec/openapi-*.json`, synthesizes JSON from each component
schema ("full": every property, non-null, one instance per enum value; "minimal":
required properties only, nullable ones `null`) and checks the mapped Rust type:
it deserializes, nothing lands in `extra()` or `Unknown`, it re-serializes to the
spec's keys and round-trips. A required non-null property must not be an `Option`
unless it is in `LOOSER_THAN_SPEC` with the evidence. Every schema must be in
`models()` or in `IGNORED` with a reason; stale entries fail too. It also checks
that `ENDPOINTS` equals the spec's `/v2/usercollection/*` list paths and kinds.
Failure messages name the schema and the field path.

### Bumping the spec

1. Replace `spec/openapi-<old>.json` with the new file (only one may exist).
2. `cargo test -p ouraring --test spec_conformance` and fix each message: add
   fields, variants and models, or ignore new schemas with a reason.
3. Re-record the sandbox fixtures and run `cargo test -p ouraring -- --ignored`.
4. Update the version in the model docs that mention it ("spec 1.43") and the CHANGELOG.

### Model rules

- Name: the schema name without `Public` / `Model` (`PublicDailySleep` -> `DailySleep`).
- Fields follow the spec exactly: required and non-null -> plain type;
  `anyOf [T, null]` or not required -> `Option<T>`; `integer` -> `i64`, `number` -> `f64`.
  Deviations need evidence from real responses, a doc comment saying so, and an
  entry in the conformance test's `LOOSER_THAN_SPEC` (so far `HeartRate::timestamp_unix`
  and `RingBatteryLevel::timestamp_unix`, both from the sandbox).
- Field names are the JSON keys verbatim, so the spec's `type` is `r#type`.
- Types: `ISODate` / `format: date` -> `jiff::civil::Date`, `UtcDateTime` /
  `format: date-time` -> `jiff::Timestamp`, `LocalizedDateTime` / `LocalDateTime`
  -> `OffsetDateTime`, `PublicSample` -> `TimeSeries` (not `Sample`, the trait).
- `PersonalInfo` implements `Debug` by hand so personal data never reaches logs.
- Structs: `#[non_exhaustive]`, `#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]`,
  public fields documented with the spec's `description`, plus a private
  `#[serde(flatten)] extra: serde_json::Map<String, Value>` exposed through
  `impl_extra!`. No `skip_serializing_if`: absent fields serialize as `null`,
  a documented 1.x promise pinned by a golden test in `models/mod.rs`. No `Eq`/`Hash` on anything with `f64`,
  no `Default` on response types.
- String enums: the `string_enum!` macro only (adds `Unknown(UnknownValue)`, `as_str`,
  `Display`, `FromStr`, `From<&str>`, serde through the string). No `#[serde(untagged)]`.
  `UnknownValue` (`unknown.rs`) has a private field and no public constructor:
  parsing is the only way to get one, and it never holds a known value.

### Fixtures

`crates/ouraring/tests/fixtures/` holds response bodies; its `README.md` says
where each came from. Record sandbox responses with
`curl -A "ouraring-dev/0.1" -H "Authorization: Bearer sandbox" "https://api.ouraring.com/v2/sandbox/usercollection/<path>"`.
The sandbox needs any non-empty bearer token, never paginates, has no
`personal_info`, and (as of 2026-12-05) answers 500 to every get-by-ID.

### Errors (`error.rs`)

- `Display` and `Error` are written by hand (no `thiserror`): `Transport`,
  `TokenSource` and `TokenStore` name the wrapped error's message, and
  `source()` returns *its* source, so a chain walk prints each message once;
  `Decode` shows the path and its `DecodeReason` and has no source (nothing
  value-bearing is stored, so `Debug` is safe too).
- No user data reaches an error: `Api { body }` keeps at most 1 KiB of a
  *non-2xx* body (error pages), `BadRequest` / `NotFound` keep Oura's
  `detail` message.
- `Display` texts are not stable API. Anything a caller may branch on gets a
  field: `ReauthReason`, `OAuthErrorCode`, `CredentialKind`.
- All variants are `#[non_exhaustive]`. The only public constructors are
  `token_source` / `token_store`, for trait implementors; none are added for
  downstream tests.
- Every fallible public function has `# Errors` (clippy `missing_errors_doc`);
  link to `Error#errors-of-a-request` instead of repeating the list.

### Stability policy (a promise to users; see "Stability" in `lib.rs`)

- Full semver for the crate's own API: `Client`, `ClientBuilder`, the
  handles, `Pages`, the ranges, `Error` and the types it carries,
  `TokenSource`, `RetryPolicy`, `OffsetDateTime`, `ENDPOINTS`, `oauth`, and
  `webhook::Admin` with its request types. `Display` texts are not API.
- The one exception: the response models (`models`, `webhook::Subscription`)
  are corrected in a minor release, even when a field's type changes, when
  Oura's API changes or real data shows a model disagrees with it (otherwise
  users get an `Error::Decode` they cannot fix). List such changes in the
  CHANGELOG under a `### Model corrections` heading, never under another one.
  New fields and variants are additive (`#[non_exhaustive]`, `Unknown`).
- Nothing outside the models may use this exception. Keep the "what the
  models have been checked against" paragraph (lib.rs, crate README) true
  when a new verification runs.

### Design decisions kept for 1.0

Settled; do not change without a new decision:

- `Raw::get` / `Raw::list` take `query: &[(&str, &str)]`: simple and explicit,
  and a generic parameter would break type inference for `&[]`. They return
  `serde_json::Value`; `get_as` / `list_as` decode into any `T` (added 0.4.0,
  so the CLI can keep numbers as text). The library enables no serde_json
  feature beyond the defaults: `arbitrary_precision` or `preserve_order`
  would change `Value` for every user through feature unification, and a
  caller who wants `RawValue` enables `raw_value` in its own build.
- `OffsetDateTime` keeps its name; its equality semantics are documented.
- Model fields named `type` stay `r#type`, so Rust names equal JSON names.
- `TokenSource` / `TokenStore` stay RPITIT traits open for implementation
  (not dyn-compatible; an enum wrapper is the answer, as their docs show).
- `Pages` has no `Stream` impl; a future `stream` feature will add
  `into_stream()` instead of pulling in `futures-core` by default.
- Document and subscription IDs stay `&str` (no newtype).
- `DateRange` and `DateTimeRange` are closed (decided 0.3.0): built with
  `new(start, end)` (half-open) or `From<Range>` / `From<RangeInclusive>`,
  read only through `RangeBounds` (`start_bound`, `end_bound`, `contains`),
  with no `start()` / `end()` accessors and no `Default`, so open ends can be
  accepted later without a break. No `From<RangeFrom>` / `RangeTo*` /
  `RangeFull` / `(Bound, Bound)` until an open end has a defined meaning:
  Oura fills a missing `start_date` / `end_date` with its own default, which
  is not the Rust range's meaning. Compile-fail doctests on `DateRange` pin
  this.
- Range equality (decided 0.4.0): two `DateRange`s are equal iff they
  contain the same days (`a..=b == a..b+1`; all empty ranges, reversed ones
  included, are equal), and `Hash` hashes that normalized form (first and
  last day, or none). The bounds and `Debug` still report the range as
  written. `DateTimeRange` compares the bounds as written (`a..=b != a..b'`;
  instants have no natural successor). Both rules are documented on the
  types with doctests; `range.rs` tests every pair of small ranges, also at
  `Date::MIN` / `Date::MAX`.
- `EndpointInfo::day_field` stays: tools working by name need it, and
  `Document::DAY_FIELD` is the typed side of the same fact. A unit test in
  `endpoint.rs` asserts they agree for every endpoint.
- `Error::InsufficientScope` keeps `scope: Option<Scope>` (`None`: Oura named
  no readable scope) and has no `credentials` field (only access tokens have
  scopes).
- `ValidationIssue::kind` stays `kind`: it is part of an error, not a response
  model, so the "field names are JSON keys" rule does not apply (its doc says so).
- `ClientSecret` stays exported from both the crate root and `oauth`.

## CLI architecture (`crates/ouraring-cli/src/`)

`main.rs` only gathers the outside world (arguments, environment snapshot,
today and the system time zone, whether stdout is a terminal, the standard
streams) into `run::Context` / `run::Io` and maps the result to an exit code.
Everything else takes those as arguments, so it is testable without the clock
or the real home directory.

- `cli.rs`: clap definitions. The help texts are user documentation; a test
  checks that `list --help` names every `ENDPOINTS` entry.
- `run.rs`: dispatches a command: plan first (usage errors before any I/O),
  then load the configuration and build the client.
- `config.rs`: `Env` snapshot, config directory (`$XDG_CONFIG_HOME/ouraring`,
  else `~/.config/ouraring`), the `client.env` parser, credential resolution
  (environment wins), the permission warning. Only `load` touches the disk.
  The `OURARING_*` URL overrides, `OURARING_NO_BROWSER` and `OURARING_NOW`
  (pins the clock) exist for the integration tests and are read from the
  environment only.
- `json.rs`: `Json`, the value every command prints or stores. It keeps each
  number as its source text (serde_json's `RawValue`, the CLI's `raw_value`
  feature) and is otherwise what `serde_json::Value` is: keys sorted, last
  repeated key wins, serde_json's string escapes, nesting limited like
  `Value`'s. So output equals what serde_json writes for a `Value` except
  that numbers keep Oura's spelling. Never enable `arbitrary_precision`
  instead: cargo unifies it into the library, and it changes `Value`
  equality and serde's error messages (the `verify` classification tests
  fail with it).
- `plan.rs`: pure planners. `list` goes through `Raw::list_as::<Json>` so unknown fields
  and number spellings survive: collections ask for a day more on each side and each `Request`'s
  `Keep` drops the documents whose `EndpointInfo::day_field` is outside
  `--since..=--until` (one without a parseable day is kept), as
  `Collection::list` does; series turn them into whole days
  in the local time zone split by `DateTimeRange::windows`, listings take no
  range, `personal_info` is one object. Also the `get` ID allow-list and the
  `raw` `/v2/` check.
- `connect.rs`: builds `App` (with endpoint overrides) and `Client`
  (`RefreshingTokenSource` over `FileTokenStore`, or the sandbox).
- `login.rs`: `login` (loopback listener or `--manual` paste; `parse_redirect`
  checks `state`, then exchange and save) and `logout` (revoke, then delete
  `tokens.json` and its `.lock` whatever the revoke did; `invalid_token` counts
  as revoked).
- `callback.rs`: the redirect listener: a hand-written request-line parser
  (bounded to 8 KiB, 10 s per connection), 404 for other paths, overall timeout.
- `data.rs` / `output.rs`: print JSON Lines (flushed per page) or one document,
  as `Json` (`Raw::get_as` / `list_as`), so numbers print as Oura sent them;
  a closed pipe (`BrokenPipe`) ends output quietly with exit 0.
- `error.rs`: `CliError`: `Usage` exits 2 (like clap), everything else 1;
  `ReauthRequired` / `Unauthorized` point to `ouraring login`.
- `sync/`: `ouraring sync --out DIR`.
  - `plan.rs` (pure): `select` turns names into `Target`s whose `SyncKind` has
    no variant for `EndpointKind::Single`, so `personal_info` cannot be synced
    (naming it is a usage error). `plan` turns the stored state (`Missing`,
    `Empty` = synced without data, `Newest(day)`) into the requests:
    `COLLECTION_OVERLAP_DAYS` (7) / `SERIES_OVERLAP_DAYS` (2) before the newest
    day, `--since` only earlier, `--full` from `--since`, always through
    tomorrow (series in UTC days, split by `DateTimeRange::windows`).
    Collection requests start one day earlier still, because production's
    `daily_activity` and `sleep` leave out the `start_date` day; whatever
    comes back is merged (nothing is filtered). Also the day field per
    collection (from `EndpointInfo::day_field`) and the heart-rate key
    (`timestamp` + `source`).
  - `merge.rs` (pure): strict parsing of stored files (a bad line or repeated
    key is an error with its line number, never dropped); documents merge by
    `id`, sorted by (day, id) with undated first; samples bucket by UTC date,
    and inside the fetched window the response replaces what is stored while
    the rest of the day is kept. Stored lines stay byte for byte; a fetched
    line is `Json::to_line` (sorted keys, no whitespace, numbers as sent), and
    "changed" means the bytes differ. A line written by 0.3 (numbers as
    `Value` spells them) is replaced once when Oura's spelling differs.
    Nothing compares numbers: keys are `id`, the day field, `timestamp`,
    `source`.
  - `store.rs`: the directory: 0700/0600, the `try_lock` on
    `.ouraring-sync.lock`, leftover `.<name>.<pid>.tmp` cleanup, atomic
    write (temp, fsync, rename, fsync dir), day-file names read without
    opening the files.
  - `mod.rs`: the run: state and plan first (usage errors before any request),
    then one endpoint at a time; a failure is reported and the next endpoint
    runs, except `RateLimited` / `ReauthRequired` / `Unauthorized`, which stop
    the run. Series are fetched and written one 30-day window at a time.
- `verify/`: the hidden `ouraring verify` (see "Verifying against real data").
  - `safe.rs`: the only types that take response data into the report:
    `JsonType` (a node's type), `SafePath` (keys kept only if they look like
    field names, indices as `[]`) and `EnumValue` (kept only if it matches
    `^[A-Za-z0-9_.-]{1,40}$`, else its length).
  - `decode.rs`: decodes with `serde_path_to_error` and turns a failure into a
    closed `Category` built from the raw node's type and the fixed parts of
    serde's message; the message itself is never kept (it quotes values).
  - `model.rs`: endpoint name -> model, and the walk that finds `extra()` keys
    and `Unknown` values. It copies the library's test-only `model_walk`
    (tests cannot be shared across crates, and the walk must not become
    library API); a unit test checks it against the spec, so a model field
    holding a struct or enum must be listed in its `struct_model!` line.
  - `tally.rs`: per-path presence/null/absent counts and JSON types, and
    whether the model accepts a field that was always set being absent or
    null (asked by editing one sample document, kept in memory only).
  - `report.rs`: the report (no `String` field anywhere), its Markdown and the
    verdict. `mod.rs`: the scan, the probes and the request counting.

Output contract: data only on stdout, everything else on stderr as
`ouraring: <message>`. Never print tokens, the client secret or the PKCE
verifier; the integration tests assert this on every run.

`tests/cli.rs` runs the built binary (`CARGO_BIN_EXE_ouraring`) with a cleared
environment, `XDG_CONFIG_HOME` / `HOME` in a tempdir and every URL pointed at
wiremock; `tests/common` bounds every run with a timeout. `tests/sync.rs` does
the same for `sync` with `OURARING_NOW` and `TZ=UTC`, and asserts the query
parameters each run sent. `tests/verify.rs` covers `verify`; its canary tests
fill every field of every endpoint (from the library's fixtures) with canary
values, also in fields that fail to decode, and assert none reaches stdout,
stderr or the report file.

## CLI conventions shared with withings-cli

`withings-cli` (binary `withings`, repository withings-cli) and `ouraring-cli`
(binary `ouraring`, repository oura-rs) follow one contract, so that scripts,
timers and agents can treat them alike. The same text is kept in both
repositories' CLAUDE.md; change it in both. `<bin>` is `withings` or
`ouraring`, `<BIN>` is `WITHINGS` or `OURARING`.

- **Commands.** `login` and `logout` manage the login; `raw` calls any API path
  or action with `key=value` parameters and prints the response as one JSON
  document (pretty when stdout is a terminal, compact otherwise).
- **Days.** `--since` and `--until` take a day written exactly `YYYY-MM-DD`
  (anything else is a usage error). Unless a command is listed below as
  different, they are days in the local time zone, both included, `--until`
  defaults to today and `--since` to 6 days before `--until`: the default is
  the last 7 days, today included. `--since` after `--until` is a usage
  error.
- **Output.** Data, and only data, goes to stdout; listings default to JSON
  Lines (one compact JSON object per line, flushed per page or batch).
  Everything else goes to stderr: errors and warnings as
  `<bin>: <what happened>; <what to do>` (warnings as `<bin>: warning: ...`),
  and prompts and progress messages.
- **Exit status.** 0 on success, 1 on any failure, 2 on invalid arguments
  (clap's own errors and the CLI's usage errors alike), decided before any
  request is sent where possible.
- **Closed pipe.** A closed stdout (`<bin> ... | head`) ends output quietly
  with exit status 0.
- **Configuration.** `client.env` (`KEY=value` lines, `#` comments, optional
  quotes; a malformed line is an error naming its line number, never its
  content) and `tokens.json` live in `$XDG_CONFIG_HOME/<bin>` (a relative
  `XDG_CONFIG_HOME` is ignored), else `~/.config/<bin>`. `client.env` holds
  the application's `<SERVICE>_CLIENT_ID`, `<SERVICE>_CLIENT_SECRET` and
  optional `<SERVICE>_REDIRECT_URI`, where `<SERVICE>` is `WITHINGS` or
  `OURA` (not `OURARING`); environment variables of the same names win over
  the file. A `client.env` that other users can read or write gets a
  warning. `tokens.json` is mode 0600, written atomically, with a
  `tokens.json.lock` so processes refresh one at a time; new tokens are
  saved before they are used. `logout` deletes both files.
- **Login.** The default redirect URI is `http://localhost:8765/callback`.
  `login` binds `127.0.0.1` before it shows the URL (a busy port fails at
  once), opens a browser unless `<BIN>_NO_BROWSER` is set to a non-empty
  value, and takes `--port`, `--timeout` (default 300 seconds) and `--scopes`
  (comma-separated; an unknown name is requested as is, with a warning).
  `login --manual` reads the redirect from stdin instead. It also accepts a
  paste that lost the start of the address up to and including `code=`
  (`<code>&state=...`): only a first item without `=` is taken as the code,
  and only when there is no `code` parameter. The redirect's `state` is
  checked before its `error` and `code`, so a forged error redirect is a
  state mismatch (RFC 6749 §10.12).
- **Testing overrides.** `<BIN>_API_BASE_URL`, `<BIN>_AUTHORIZE_URL`,
  `<BIN>_TOKEN_URL` (and any other endpoint URL), `<BIN>_NO_BROWSER` and
  `<BIN>_NOW` (an RFC 3339 instant) exist for the integration tests. They are
  read from the environment only, never from `client.env`.
- **Secrets.** Tokens, the client secret, authorization codes (and PKCE
  verifiers) are never printed, not even in an error message. The
  integration tests check every run's output for the tokens and the client
  secret, and the login tests also for the code (and verifier).
- **Tests.** Integration tests run the built binary (`CARGO_BIN_EXE_<bin>`)
  with a cleared environment, `HOME` / `XDG_CONFIG_HOME` in a temporary
  directory, the clock pinned with `<BIN>_NOW` where the run depends on it,
  every URL pointed at a `wiremock` server, and a timeout on every run. They
  never reach the real API, except `ouraring`'s `#[ignore]`d tests, which
  talk to Oura's sandbox and run only when asked for.

Deliberate differences, each because of the API behind the tool:

- `withings` keeps `-f jsonl|json|table` (default `jsonl`; `ouraring` prints
  JSON Lines only and has no table) and named data commands (`measure`,
  `activity`, `sleep`, `workouts`, `sleep-detail`, `intraday`) instead of
  `list <endpoint>`, because every Withings service takes different parameters.
  `measure` has no default range (no days means the whole history).
- Both have `sync --out DIR [--quiet]`, which keeps a local copy as JSON Lines
  with the same safeguards: files replaced atomically and only when their
  bytes change, a lock file `.<bin>-sync.lock` in `DIR`, a corrupt stored
  line reported by its line number and never dropped, a failing part
  reported while the others sync (exit status 1), and the rate limit or a
  missing or rejected login stopping the run. They differ where the APIs do.
  `ouraring sync` selects `--endpoints`, requires `--since` on a first run
  (a usage error otherwise), then resumes each endpoint from what is stored,
  writes keys sorted, and files time series by UTC day. `withings sync`
  selects `--only` parts, writes keys in the order received, refetches the
  whole measure history and the last `--days` (default 3) local days of
  `sleep` and `intraday` on every run (the same bytes as `measure`,
  `sleep-detail` and `intraday` print), asks for `activity` 180 days per
  request, and needs `--since` only for the first run of `activity` and
  `workouts`: that part fails while the others sync, and the command exits 2
  only when every selected part needs it. The hidden `ouraring verify`
  requires `--since`.
- `withings` has no PKCE and no revoke: Withings documents no PKCE, and its
  revoke call needs a signed request. `withings logout` only deletes the local
  files; `ouraring logout` revokes at Oura first.
- `withings login` has the visible alias `auth` (the command's earlier name).
- `withings` needs `--manual` in practice: Withings refuses `localhost`
  callback URLs, so the redirect URI is a public HTTPS page.

## Verifying against real data

The models come from the spec and the sandbox, which deviates from the spec.
`ouraring verify` checks them against one real account:

```sh
ouraring login                                 # once, as the account owner
ouraring verify --since 2023-01-01 --report verify.json   # the account's first day
ouraring verify --since 2023-01-01 --endpoints heartrate,tag  # rerun some
ouraring --sandbox verify --since 2026-10-01 --until 2026-11-30
cargo test -p ouraring-cli --test verify -- --ignored --nocapture  # the sandbox run
```

It lists every endpoint over the range (daily collections in 90-day chunks
that share a day, deduplicated by `id`; series in the 30-day windows), decodes
each document into its model, then runs the probes. Exit status 0 only for
`Verdict: MATCH`; a rate limit or a rejected login stops the run cleanly and
the report names the `--endpoints` to rerun. A 3-year account needs about 300
requests (15 × 13 chunks, 2 × 37 windows, 16 get-by-ID, about 34 probe requests, plus
any extra pages), well under Oura's 5000 per 5 minutes.

The report (Markdown on stdout, JSON with `--report`, mode 0600) holds no
response value, so it can be pasted into an issue: paths, JSON types, counts,
booleans, and unknown enum values only when they look like tokens. Object keys
and enum values are treated as API vocabulary; a key that does not look like a
field name prints as `<key>`.

- **Endpoints**: documents, requests, and the findings that fail the verdict:
  `decode failure at <path>: <category>` (a required field missing or null, a
  type mismatch, an unparseable date), `unknown field <path> (<types>)` (landed
  in `extra()`), `unknown <Enum> value at <path>` (landed in `Unknown`).
  Fields in `report::KNOWN_BEYOND_SPEC` (endpoint, field, evidence; so far
  `producer_timestamp` of `heartrate` and `ring_battery_level`) print as
  `known field outside the spec` instead and do not fail the verdict; a unit
  test fails once the spec lists one of them.
- **Probes**: `end_date` per daily collection (inclusive, exclusive, or
  shifted by one day, as production's `daily_activity` and `sleep` are; on
  a day whose next day has data when there is one), `end_datetime`
  inclusivity, samples on shared window
  boundaries, which endpoints paginate, `timestamp_unix` / `producer_timestamp`
  presence, a series window fetched twice, get-by-ID against the listed
  document, `personal_info` keys.
- **Field statistics** (informational): fields always set although the model
  accepts null or absence (candidates for tightening), fields never set,
  fields sometimes null or absent, `f64` fields that only received integers.
  A model field that never appears at all is not listed.

Turning a finding into a model change:

1. Read the field in `spec/openapi-<version>.json`; never edit the spec.
2. A required field that is null or absent in real data: make it `Option`,
   say so in its doc comment ("the spec marks it required, but real data
   ..."), and add it to `LOOSER_THAN_SPEC` in `tests/spec_conformance.rs` with
   the evidence. An `Option` that real data always sets stays `Option` if the
   spec allows null; one in `LOOSER_THAN_SPEC` (such as `timestamp_unix`) may
   become required again, removing the entry.
3. An unknown field or enum value: add the field or variant only if the spec
   has it (then bump the spec); otherwise `extra()` / `Unknown` already keep
   it, so note it in an issue.
4. Add a fixture with the shape (fake values) under
   `crates/ouraring/tests/fixtures/`, a row in its `README.md`, and a parse
   test in `tests/fixtures.rs`.
5. A change of a field's type goes under `### Model corrections` in the
   CHANGELOG (see "Stability policy"), with the evidence.

## Conventions

- Code, comments, commit messages and PR text are in English. Comment only where
  the "why" is not obvious.
- TDD for anything with logic. Tests are pure: no network, no clock, no
  `~/.config`. Pass `now` / `today` in as arguments.
- Network tests against the Oura sandbox are `#[ignore]`.
- Zero warnings: `cargo fmt --all --check`,
  `cargo clippy --workspace --all-targets --all-features -- -D warnings` and
  `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps` must pass.
- Never print or log tokens or client secrets. Types holding them redact them in `Debug`.
- `reqwest` / `tokio` types must not appear in the library's public API.
- Public response types are `#[non_exhaustive]`. Unknown enum values and unknown
  fields must not break parsing.
- `spec/openapi-<version>.json` is the source of truth for types. Never edit it by hand.
- One branch and one PR per change. Commit messages explain why.
