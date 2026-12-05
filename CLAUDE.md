# CLAUDE.md

Guidance for Claude Code (and other contributors) working in this repository.

`ouraring` is an unofficial, typed async Rust client for the Oura Ring API v2;
`ouraring-cli` is a small command-line tool (binary `ouraring`) built on it.

## Commands

```sh
cargo build --workspace
cargo test --workspace --all-features
cargo test -p ouraring <test_name>            # a single test (substring match)
cargo test --workspace -- --ignored           # live tests against the Oura sandbox (network)
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo fmt --all --check
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --all-features
cargo package --list -p ouraring --allow-dirty  # check what ships to crates.io
```

MSRV is 1.89 (checked in CI); develop on stable. There is no `rust-toolchain.toml`.

## Repository layout

- `Cargo.toml`: workspace root; shared package metadata and lints
- `crates/ouraring/`: the library crate
- `crates/ouraring-cli/`: the CLI crate (binary `ouraring`)
- `spec/openapi-<version>.json`: the Oura OpenAPI spec, the source of truth for types
- `.github/workflows/ci.yml`: fmt, clippy, test (stable and MSRV), doc, package
- `LICENSE-MIT`, `LICENSE-APACHE`: symlinked into each crate so they ship in the package
- `CHANGELOG.md`: Keep a Changelog; add entries under `[Unreleased]`

## Library architecture (`crates/ouraring/src/`)

One small module per concern:

- `client.rs`: `Client` (an `Arc<Inner>`, cheap to clone) and `ClientBuilder`
- `http.rs`: the request pipeline, `Client::get_json`, used by every endpoint
- `auth.rs`: `AccessToken`, `TokenSource`, `StaticToken`, and the private
  `DynTokenSource` that type-erases a source (boxed futures) so `Client` is not generic
- `retry.rs`: `RetryPolicy` (HTTP 429 handling)
- `error.rs`: `Error`, `ValidationIssue`, `Result`
- `pages.rs`: `Pages<T>` / `Page<T>`, the lazy pager that follows `next_token`.
  `next_page` returns items buffered by `next` before requesting more; a
  response that repeats the token just sent ends paging with `Error::InvalidResponse`.
  Paging tests wrap calls in `within_test_timeout` so a looping pager fails instead of hanging
- `endpoint.rs`: `Document` / `Sample` (sealed), `Collection<T>`, `Series<T>`, `Raw`,
  and the allow-lists for document IDs and raw paths
- `range.rs`: `DateRange`, `DateTimeRange`, and the 30-day window split
- `offset_datetime.rs`: `OffsetDateTime` (instant + UTC offset; jiff's
  `ZonedDateTime` cannot parse offset-only strings)
- `models/`: response types; `models/mod.rs` holds the model macros

### Request pipeline (`http.rs`)

1. Get a token from the `TokenSource`.
2. `GET {base_url}{path}?{query}` with `Authorization: Bearer` and `User-Agent`.
3. 401: call `renew(&rejected)` once; a different token is retried once,
   otherwise `Error::Unauthorized`. A second 401 is never renewed again.
4. 429: if `Retry-After` parses as integer seconds, retries remain and the wait
   is at most `max_wait`, sleep and retry; otherwise `Error::RateLimited` with
   all five rate-limit headers.
5. Other non-2xx: 400/403/404 (`{"detail": "..."}`), 422 (detail array) and
   anything else (`Error::Api`, body truncated to 1 KiB).
6. Decode with `serde_path_to_error`. `Error::Decode` carries the JSON path,
   never the body (it is health data).

Typed endpoints build their path as `<prefix>/<T::PATH>`, where the prefix is
`/v2/usercollection` or, in sandbox mode, `/v2/sandbox/usercollection`.
`Raw` sends the path it is given verbatim. `Series::list` splits `[start, end)`
into windows of at most 30 days that share boundaries (`[a,b],[b,c]`); nothing
is deduplicated until real data shows whether Oura's end bound is inclusive.

### Adding an endpoint and its model

1. Read the schema in `spec/openapi-<version>.json` (use `node -e`; there is no python).
2. Add `models/<name>.rs` and re-export the types from `models/mod.rs`.
3. Implement `Document` (date collection) or `Sample` (datetime series) with
   `document!(Type, "path")` / `sample!(Type, "path")`.
4. Add the `Client` method returning `Collection<T>` or `Series<T>`.
5. Record a sandbox fixture (see below) and add a parse test in `tests/fixtures.rs`.

### Model rules

- Name: the schema name without `Public` / `Model` (`PublicDailySleep` -> `DailySleep`).
- Fields follow the spec exactly: required and non-null -> plain type;
  `anyOf [T, null]` or not required -> `Option<T>`; `integer` -> `i64`, `number` -> `f64`.
  Deviations need evidence from real responses and a doc comment saying so
  (`HeartRate::timestamp_unix` is the only one so far).
- Types: `ISODate` -> `jiff::civil::Date`, `UtcDateTime` -> `jiff::Timestamp`,
  `LocalizedDateTime` / `LocalDateTime` -> `OffsetDateTime`.
- Structs: `#[non_exhaustive]`, `#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]`,
  public fields documented with the spec's `description`, plus a private
  `#[serde(flatten)] extra: serde_json::Map<String, Value>` exposed through
  `impl_extra!`. No `skip_serializing_if`. No `Eq`/`Hash` on anything with `f64`,
  no `Default` on response types.
- String enums: the `string_enum!` macro only (adds `Unknown(String)`, `as_str`,
  `Display`, `FromStr`, `From<&str>`, serde through the string). No `#[serde(untagged)]`.

### Fixtures

`crates/ouraring/tests/fixtures/` holds response bodies; its `README.md` says
where each came from. Record sandbox responses with
`curl -A "ouraring-dev/0.1" -H "Authorization: Bearer sandbox" "https://api.ouraring.com/v2/sandbox/usercollection/<path>"`.
The sandbox needs any non-empty bearer token, never paginates, has no
`personal_info`, and (as of 2026-12-05) answers 500 to every get-by-ID.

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
