# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

`ouraring-cli` is not published on crates.io yet; its entries collect here
until its first release.

### Added

- `ouraring-cli`: the `ouraring` command.
  - `login`: OAuth login with PKCE, receiving the redirect on 127.0.0.1 (or
    pasted with `--manual`); `--scopes`, `--port`, `--timeout`.
  - `logout`: revokes the login and deletes the stored tokens, even when Oura
    cannot be reached.
  - `list <endpoint> [--since DATE] [--until DATE]`: JSON Lines with every field
    Oura sent; time series cover whole local days in 30-day windows.
  - `get <endpoint> <id>` and `raw <path> [key=value ...]`: one JSON document.
  - `--sandbox` for Oura's fake-data sandbox.
  - Credentials from `OURA_CLIENT_ID` / `OURA_CLIENT_SECRET` / `OURA_REDIRECT_URI`
    or `~/.config/ouraring/client.env`; tokens in `tokens.json` beside it.
- `ouraring-cli`: `sync --out DIR [--since DATE] [--endpoints ...] [--full] [--quiet]`,
  an incremental local copy as JSON Lines for other tools to read.
  - One file per daily collection and for `ring_configuration` (one line per
    `id`, sorted by day then `id`), one file per UTC day for `heartrate` and
    `ring_battery_level`; directories 0700, files 0600.
  - Later runs refetch the last 7 days (series: 2) and merge; `--since` backfills,
    `--full` refetches from `--since`.
  - Atomic file replacement, an exclusive run lock, per-endpoint failures that
    leave the endpoint's files untouched, and a stop on the rate limit.
  - `personal_info` is never synced.
  - `OURARING_NOW` testing override for the current time.
- `ouraring-cli`: a hidden maintainer command, `verify`, that checks the typed
  models against an account's real responses and prints a shareable report
  without any response value.
- `ouraring`: `Scope::Stress` (`stress`) and `Scope::RingConfiguration`
  (`ring_configuration`). Spec 1.43 does not list them, but the production API
  requires them for `daily_resilience` and for `ring_configuration` /
  `ring_battery_level` (observed 2026-12-06).
- `ouraring`: `Error::InsufficientScope { scope: Option<oauth::Scope>, detail }`
  (`status()` 401). Oura answers a token without the needed scope with HTTP
  401 "Token is not authorized access <scope> scope.", which 0.1.0 reported as
  `Unauthorized` after renewing the token for nothing (spending a single-use
  refresh token). Such a 401 (a `detail` beginning "Token is not authorized"
  that also mentions a scope) is now neither renewed nor retried, and its
  message says to log in again granting the scope. Any other 401 is renewed
  as before.

### Changed

- `ouraring` (breaking): `Collection::list(range)` returns exactly the
  documents whose day is in `range`, with Rust's range semantics (`a..=b`
  includes `b`, `a..b` does not). 0.1.0 sent the bounds as `start_date` /
  `end_date` unchanged, which production treats differently per endpoint (most
  include both days; `daily_activity` and `sleep` are shifted by one day) and
  the sandbox excludes `end_date`. The request now covers one more day on each
  bounded side and the documents outside the range are dropped, so a page can
  be empty while more follow. An empty range sends no request; a bound at
  `Date::MIN` / `Date::MAX` is `Error::InvalidArgument`. `Raw` is unchanged.
- `ouraring` (breaking): `DateRange` holds `Bound`s and implements
  `RangeBounds<Date>`; `DateRange::new(start: Bound<Date>, end: Bound<Date>)`
  replaces `new(Option<Date>, Option<Date>)`, and `start()` / `end()` give way
  to `start_bound()` / `end_bound()`. New conversions from `Range<Date>`,
  `RangeTo<Date>` and `(Bound<Date>, Bound<Date>)`.
- `ouraring`: the sealed `Document` trait has `DAY_FIELD` and
  `fn day(&self) -> Date`, and `EndpointInfo` has
  `day_field: Option<&'static str>`: the field `Collection::list` filters on
  (`day`, or `start_day` for `enhanced_tag` and `rest_mode_period`).
- `ouraring` (breaking): `Series::list(range)` yields the samples whose
  instant is in `range`, each once. Production includes both
  `start_datetime` and `end_datetime`, so 0.1.0 yielded a sample on the
  instant two 30-day windows share twice, and a sample at `end` of `a..end`.
  `DateTimeRange::windows` now partitions the range (`[a, b)`, ..., the last
  ending as the range does) and each window keeps only its own samples, so a
  page can be empty while more follow. `a..=b` is supported:
  `From<RangeInclusive<Timestamp>>`, `DateTimeRange::new_inclusive`,
  `end_included()` and `RangeBounds<Timestamp>`; its end is requested one
  second late. The sealed `Sample` trait has `fn timestamp(&self) -> Timestamp`.
- `ouraring`: the docs of `HeartRate::timestamp_unix` and
  `RingBatteryLevel::timestamp_unix` say Oura omits them (production: none of
  one account's 241,059 heart rate samples had it), so they stay optional;
  `HeartRate` and `RingBatteryLevel` say that the `producer_timestamp` Oura
  sends outside the spec is in `extra()`.
- `ouraring-cli`: `verify` reports `producer_timestamp` on `heartrate` and
  `ring_battery_level` as a "known field outside the spec", with its
  evidence, instead of an unknown field that fails the verdict.
- `ouraring-cli`: `login --help` and the README say the redirect port (8765
  by default) must be free and that `--manual` needs no local port.
- `ouraring-cli`: `list` of a series prints, and `sync` stores and counts, a
  sample on a 30-day window boundary once.
- `ouraring-cli`: `list --since A --until B` of a daily collection prints the
  documents of days A to B on every endpoint (it asks for one more day on
  each side and leaves out the others; a document without a day is printed).
  `sync` starts daily collections a day earlier, so the first wanted day of
  `daily_activity` and `sleep` is fetched too. `verify` probes `end_date` on
  every daily collection with data, reporting a shift by one day as
  `shifted` instead of `inconclusive`; `probes.end_date` in the JSON report is
  now a list.
- `ouraring-cli`: `sync` and `verify` treat a missing scope as a failure of
  that endpoint and go on with the next one; before, the 401 stopped the whole
  run as if the login were rejected. The message says which login command
  grants the scope, and verify's report names the scope.
- `ouraring`: `Scope::ALL` also holds `Scope::Stress` and
  `Scope::RingConfiguration`, so a login that asks for `ALL` (and `ouraring
  login` without `--scopes`) can read every endpoint.
- `ouraring-cli`: `login --scopes` requests a scope name it does not know as it
  is, with a warning, instead of refusing it, so a scope Oura adds needs no new
  release. An empty name is still a usage error.

## [0.1.0] - 2026-12-06

The first release of the `ouraring` library. Known limitations (see the crate
documentation): date ranges are sent as `start_date` / `end_date` unchanged,
which Oura's sandbox treats as excluding the `end_date` day (production is
unverified, and the conversion may change before 1.0); the models are not yet
verified against production data, and `Client::raw()` is the workaround when a
response fails with `Error::Decode`.

### Added

- `ouraring`: the client.
  - `Client` and `ClientBuilder` (access token or custom `TokenSource`, sandbox
    mode, base URL, user agent, timeouts, rate-limit `RetryPolicy`), and
    `Client::sandbox()` for Oura's fake-data sandbox.
  - A shared request pipeline: one token renewal on HTTP 401, `Retry-After`
    handling on HTTP 429.
  - Lazy pagination with `Pages` / `Page`, following `next_token`; a repeated
    token stops paging with `Error::InvalidResponse`. `Pages::next_page` and
    `next` are cancellation safe, `all` is not.
  - `Collection` (date collections: list by date range, get by ID), `Series`
    (datetime series: list in 30-day windows, latest sample), `Listing`
    (listed without a range) and `Raw` (untyped JSON for any path).
  - `DateRange`, `DateTimeRange` (with `windows`, the 30-day windows
    `Series::list` requests, so a series can be listed through `Raw::list` as
    well), `OffsetDateTime`, `AccessToken`, `StaticToken`.
  - `TokenSource` is implemented for `Arc<T: TokenSource>`, forwarding every
    method. It is not dyn-compatible; its docs show an implementor and how to
    wrap alternatives in an enum.
- `ouraring`: every `/v2/usercollection` endpoint of spec 1.43.
  - Date collections: `daily_activity`, `daily_cardiovascular_age`,
    `daily_readiness`, `daily_resilience`, `daily_sleep`, `daily_spo2`,
    `daily_stress`, `enhanced_tag`, `rest_mode_period`, `session`, `sleep`,
    `sleep_time`, `tag`, `vo2_max` (path `vO2_max`) and `workout`; datetime
    series: `heartrate` and `ring_battery_level`; `ring_configuration`, listed
    without a range.
  - `Client::personal_info`, refused with `Error::InvalidArgument` in sandbox
    mode (the sandbox has no such endpoint). `PersonalInfo`'s `Debug` prints no
    personal data.
  - `ENDPOINTS`, `EndpointInfo` and `EndpointKind`: the endpoints by name, for tools.
  - Their models in `models`, with `TimeSeries` for Oura's sampled values
    (`PublicSample`). `HeartRate::timestamp_unix` and
    `RingBatteryLevel::timestamp_unix` are optional because the sandbox omits them.
  - Tolerant models: unknown fields are kept (`extra()`), and an unknown enum
    value becomes `Unknown(UnknownValue)`. `UnknownValue` (`as_str`,
    `Display`, `AsRef<str>`) only comes from parsing and never holds a value
    that has a named variant; build an enum from a string with `X::from("...")`.
  - Models serialize every declared field, absent ones as `null`, and 1.x will
    keep doing so.
  - A test that checks every model and the endpoint table against the OpenAPI spec.
- `ouraring`: errors.
  - `Error`, whose messages state cause and remedy; the errors every request can
    return are listed once on `Error`, and every fallible public function has an
    `# Errors` section. `Display` texts are not part of the stable API: anything
    to branch on is a field.
  - `Error::Unauthorized` and `Error::Forbidden` carry `credentials:
    CredentialKind` (`AccessToken` from a `Client`, `ClientCredentials` from
    `webhook::Admin`), and their messages give the advice for that kind.
  - `Error::Decode` carries the JSON path that failed (ending in the field name
    when a field is missing) and a `DecodeReason` (`MissingField`,
    `InvalidType { expected, found }` with `JsonKind`s, `InvalidValue`,
    `Unparseable`, `Syntax { line, column }`, `Truncated`, `Other`). It never
    holds a response value (health data, or a token in an OAuth response): not
    in `Display`, `Debug` or the `source()` chain.
  - No message appears twice when the chain is printed (as `anyhow`'s `{:#}`
    does): `Transport`, `TokenSource` and `TokenStore` name the wrapped error's
    message, and `source()` continues with that error's own source.
  - `#[must_use]` on `ClientBuilder`, the endpoint handles, `Pages`,
    `AuthorizationRequest`, the webhook request types and the `with_*` methods
    of `App`, `Admin` and `RefreshingTokenSource`.
- `ouraring`: the default feature `rustls` provides HTTPS (rustls with the
  aws-lc-rs provider and the platform's certificate verifier). With
  `default-features = false` and no TLS feature, plain-http URLs work and https
  requests fail with `Error::Transport`.
- `ouraring::oauth`: OAuth2 login and token management.
  - `App` for a registered application: `authorize` (random `state`, PKCE
    `S256`), `exchange_code`, `refresh`, `revoke`; `parse_redirect` checks the
    `state` and extracts the code; `Scope` (`Scope::ALL` grows when Oura adds
    scopes, which changes the consent screen of a login that asks for it).
    `App::new` takes the client secret as a `ClientSecret` (also exported from
    the crate root), so it cannot be swapped with the client ID by mistake;
    `App::with_endpoints` rejects an invalid URL with `Error::InvalidConfig`.
  - `TokenSet` (stable, flat JSON shape; `expires_at` keeps fractional
    seconds), the `TokenStore` trait with a cross-process `lock` hook (also
    implemented for `Arc<S: TokenStore>`), `MemoryTokenStore`, and
    `FileTokenStore` (atomic writes, mode 0600, sidecar file lock).
  - `RefreshingTokenSource`: refreshes at most once at a time, across clones
    and across processes sharing a store, and saves Oura's single-use refresh
    tokens before using them.
  - Secret types `RefreshToken`, `ClientSecret`, `PkceVerifier` with redacted `Debug`.
  - Errors: `Error::OAuth` with `error: OAuthErrorCode` (the RFC 6749 / 6750 /
    7009 codes, `Unknown` for others), `Error::ReauthRequired` with `reason:
    ReauthReason` (`NoTokensStored`, `NoRefreshToken`, `RefreshTokenRejected`),
    `Error::StateMismatch`, `Error::TokenStore` (with `Error::token_store`).
  - The `oauth_login` example.
- `ouraring::webhook`: webhook subscription management (`/v2/webhook/subscription`).
  - `Admin`, authenticated with the application's client ID and secret
    (`x-client-id` / `x-client-secret`; the secret is a `ClientSecret`):
    `list`, `create`, `get`, `update`, `renew`, `delete`. Subscription IDs are
    allow-listed before they enter the path; HTTP 429 is returned as
    `Error::RateLimited` without retrying. `Admin::with_base_url` rejects an
    invalid URL with `Error::InvalidConfig`.
  - `Subscription`, the `Operation` and `DataType` enums, and the request types
    `CreateSubscription` / `UpdateSubscription` (verification token redacted in `Debug`).
  - `challenge_response` for the callback URL's verification request.
  - The spec test also checks the request bodies and the `/v2/webhook` operations.

[Unreleased]: https://github.com/yoshiori/oura-rs/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/yoshiori/oura-rs/releases/tag/v0.1.0
