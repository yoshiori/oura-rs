# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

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
