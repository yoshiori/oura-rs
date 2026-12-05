# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

`ouraring-cli` is not published on crates.io yet; its entries collect here
until its first release.

### Changed (breaking since 0.1.0)

- `ouraring`: the `Unknown` variant of every string enum (the models'
  enums, `webhook::Operation` / `DataType`, `oauth::Scope`) holds an opaque
  `UnknownValue` instead of a `String`, so it can only come from parsing and
  never equals a named variant in disguise. Migration: read the value with
  `value.as_str()`; build enums with `X::from("...")` instead of
  `X::Unknown("...".into())`; compare `x.as_str() == "new_value"` instead of
  matching `Unknown(s) if s == "new_value"`.
- `ouraring`: `oauth::App::new` and `webhook::Admin::new` take the client
  secret as a `ClientSecret` instead of `impl Into<String>`, so swapping it with
  the client ID (which puts the secret into the browser's authorization URL)
  no longer compiles. Migration: wrap it, `App::new(id,
  ClientSecret::new(secret), redirect_uri)`; `ClientSecret` is now also
  exported from the crate root.
- `ouraring`: `oauth::App::with_endpoints` and `webhook::Admin::with_base_url`
  return `Result<Self>` and reject an invalid URL right away with
  `Error::InvalidConfig`, instead of storing the error for the first request.
  Migration: add `?` (or handle the error) after the call.
- `ouraring`: TLS is behind the new default feature `rustls`. Builds with
  `default-features = false` now have no TLS backend: plain-http URLs work,
  https requests fail with `Error::Transport`. Migration: with
  `default-features = false`, add `features = ["rustls"]`.
- `ouraring`: `Error::ReauthRequired` carries `reason: ReauthReason`
  (`NoTokensStored`, `NoRefreshToken`, `RefreshTokenRejected`) and the
  human-readable text moved to `message`; `Error::OAuth::error` is an
  `OAuthErrorCode` instead of a `String`. Migration: match
  `ReauthRequired { reason: ReauthReason::NoTokensStored, .. }` or read
  `message` where you read `reason`; match
  `OAuth { error: OAuthErrorCode::InvalidGrant, .. }` instead of comparing
  strings, or use `error.as_str()` for the raw code.
- `ouraring`: `Error::Unauthorized` and `Error::Forbidden` carry
  `credentials: CredentialKind` (`AccessToken` from a `Client`,
  `ClientCredentials` from `webhook::Admin`), and their messages give only the
  advice for that kind instead of both. Migration: code that builds these
  variants or matches them exhaustively adds the field or `..`; code that
  matched the old combined message text should match `credentials` instead.
- `ouraring`: no error message appears twice when the chain is printed (as
  `anyhow`'s `{:#}` does). `Transport`, `TokenSource` and `TokenStore` name the
  wrapped error's message in `Display`, and `source()` now continues with that
  error's own source instead of returning it. `Display` texts are documented
  as not part of the stable API. Migration: to inspect the wrapped error
  itself, match the variant's `source` field instead of calling `source()`.
- `ouraring`: `Error::Decode` no longer stores serde's error, whose message
  quotes the response value that failed (health data, or a token in an OAuth
  response) and so reached `Debug`, the `source()` chain and the public
  `source` field. The field is replaced by `reason: DecodeReason`, a closed
  description (`MissingField`, `InvalidType { expected, found }` with
  `JsonKind`s, `InvalidValue`, `Unparseable`, `Syntax { line, column }`,
  `Truncated`, `Other`); `source()` returns `None`; a missing field's name
  ends the `path`; `Display` reads, for example, "…at `data[3].score`:
  expected an integer, found a string". Migration: match
  `Decode { path, reason, .. }` instead of using `source`.

### Added

- `ouraring`: `UnknownValue` (`as_str`, `Display`, `AsRef<str>`).
- `ouraring`: `ReauthReason` and `OAuthErrorCode` (the RFC 6749 / 6750 / 7009
  codes, with `Unknown` for others), so callers can branch on errors without
  comparing strings; `CredentialKind`; `DecodeReason` and `JsonKind`.
- `ouraring`: `#[must_use]` on `ClientBuilder`, the endpoint handles
  (`Collection`, `Series`, `Listing`, `Raw`), `Pages`, `AuthorizationRequest`,
  the webhook request types and the `with_*` methods of `App`, `Admin` and
  `RefreshingTokenSource`, so discarding one by mistake warns.
- `ouraring`: `# Errors` sections on every fallible public function and trait
  method (enforced with clippy's `missing_errors_doc` / `missing_panics_doc`),
  the errors every request can return listed once on `Error`, and the
  cancellation safety of `Pages::next_page` / `next` (safe) and `all` (not)
  documented and tested.
- `ouraring`: `RefreshingTokenSource` is `Clone`; clones share the cached tokens
  and refresh once between them, even with a store that cannot lock.
  `TokenSource` is implemented for `Arc<T: TokenSource>` and `TokenStore` for
  `Arc<S: TokenStore>`, forwarding every method (`renew` and `lock`
  included). Both traits document an implementor example and that they are
  not dyn-compatible (wrap the alternatives in an enum instead).
- `ouraring`: documented guarantees: models serialize every declared field,
  absent ones as `null`, and 1.x will keep doing so; `Scope::ALL` grows when
  Oura adds scopes (so a login asking for `ALL` changes its consent screen);
  `TokenSet`'s `expires_at` keeps fractional seconds (pinned by a golden test).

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

## [0.1.0] - 2026-12-05

The first release of the `ouraring` library. Known limitations (see the crate
documentation): date ranges are sent as `start_date` / `end_date` unchanged,
which Oura's sandbox treats as excluding the `end_date` day (production is
unverified, and the conversion may change before 1.0); the models are not yet
verified against production data, and `Client::raw()` is the workaround when a
response fails with `Error::Decode`.

### Added

- `ouraring`: the library core.
  - `Client` and `ClientBuilder` (access token or custom `TokenSource`, sandbox
    mode, base URL, user agent, timeouts, rate-limit `RetryPolicy`), and
    `Client::sandbox()` for Oura's fake-data sandbox.
  - A shared request pipeline: one token renewal on HTTP 401, `Retry-After`
    handling on HTTP 429, and typed `Error`s whose messages state cause and remedy.
  - Lazy pagination with `Pages` / `Page`, following `next_token`; a repeated
    token stops paging with `Error::InvalidResponse` instead of looping.
  - `Collection` (date collections: list by date range, get by ID), `Series`
    (datetime series: list in 30-day windows, latest sample) and `Raw`
    (untyped JSON for any path).
  - `DateRange`, `DateTimeRange`, `OffsetDateTime`, `AccessToken`, `StaticToken`.
  - The first endpoints: `daily_sleep` (`DailySleep`, `SleepContributors`) and
    `heartrate` (`HeartRate`, `HeartRateSource`). Models keep unknown fields and
    enum values.
- `ouraring`: every `/v2/usercollection` endpoint of spec 1.43.
  - Date collections: `daily_activity`, `daily_cardiovascular_age`,
    `daily_readiness`, `daily_resilience`, `daily_spo2`, `daily_stress`,
    `enhanced_tag`, `rest_mode_period`, `session`, `sleep`, `sleep_time`, `tag`,
    `vo2_max` (path `vO2_max`) and `workout`; datetime series:
    `ring_battery_level`.
  - `Listing` and the `Record` trait for `ring_configuration`, which is listed
    without a range.
  - `Client::personal_info`, refused with `Error::InvalidArgument` in sandbox
    mode (the sandbox has no such endpoint). `PersonalInfo`'s `Debug` prints no
    personal data.
  - `ENDPOINTS`, `EndpointInfo` and `EndpointKind`: the endpoints by name, for tools.
  - Their models, with `TimeSeries` for Oura's sampled values (`PublicSample`).
    `RingBatteryLevel::timestamp_unix` is optional because the sandbox omits it.
  - A test that checks every model and the endpoint table against the OpenAPI spec.
- `ouraring::oauth`: OAuth2 login and token management.
  - `App` for a registered application: `authorize` (random `state`, PKCE
    `S256`), `exchange_code`, `refresh`, `revoke`; `parse_redirect` checks the
    `state` and extracts the code; `Scope`.
  - `TokenSet` (stable, flat JSON shape), the `TokenStore` trait with a
    cross-process `lock` hook, `MemoryTokenStore`, and `FileTokenStore`
    (atomic writes, mode 0600, sidecar file lock).
  - `RefreshingTokenSource`: refreshes at most once at a time, across
    processes sharing a store, and saves Oura's single-use refresh tokens
    before using them.
  - Secret types `RefreshToken`, `ClientSecret`, `PkceVerifier` with redacted `Debug`.
  - New errors: `Error::OAuth`, `Error::ReauthRequired`, `Error::StateMismatch`,
    `Error::TokenStore` (with `Error::token_store`).
  - The `oauth_login` example.
- `ouraring::webhook`: webhook subscription management (`/v2/webhook/subscription`).
  - `Admin`, authenticated with the application's client ID and secret
    (`x-client-id` / `x-client-secret`): `list`, `create`, `get`, `update`,
    `renew`, `delete`. Subscription IDs are allow-listed before they enter the
    path; HTTP 429 is returned as `Error::RateLimited` without retrying.
  - `Subscription`, the `Operation` and `DataType` enums, and the request types
    `CreateSubscription` / `UpdateSubscription` (verification token redacted in `Debug`).
  - `challenge_response` for the callback URL's verification request.
  - `Error::Unauthorized` and `Error::Forbidden` messages also name the webhook
    causes (wrong client credentials; unknown subscription ID, which Oura
    answers with 403).
  - The spec test also checks the request bodies and the `/v2/webhook` operations.
- `ouraring`: `DateTimeRange::windows`, the 30-day windows `Series::list`
  requests, so that a series can be listed through `Raw::list` as well.
