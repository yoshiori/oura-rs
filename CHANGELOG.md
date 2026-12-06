# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.4.0] - 2026-12-06

Numbers as Oura spelled them in the CLI, and `DateRange` equality by days.

### Migrating from 0.3

- `DateRange` values that used to compare unequal may now be equal:
  `DateRange::from(a..=b) == DateRange::from(a..c)` when `c` is the day
  after `b`, and all empty ranges are equal. A `HashSet` or `HashMap` keyed
  by `DateRange` keeps one entry for such ranges. Read the bounds
  (`start_bound` / `end_bound`) if you need to tell the spellings apart.

### Added

- `ouraring`: `Raw::get_as` and `Raw::list_as` decode a response (or each
  element of `data`) into any `DeserializeOwned` type instead of
  `serde_json::Value`, with the same path rules, errors and paging as
  `get` / `list`. With serde_json's `RawValue` (its `raw_value` feature,
  enabled by the caller) this keeps the body's text, numbers included.
  The library enables no new serde_json feature.

### Changed

- `ouraring`: two `DateRange`s are equal when they contain the same days,
  however they were written, and `Hash` agrees; before, equality compared
  the bounds as written, so `a..=b != a..c` although both hold the same
  days. The bounds and `Debug` still show the range as written; ranges
  reaching `Date::MIN` or `Date::MAX` compare without panicking.
  `DateTimeRange` keeps comparing its bounds as written, now documented.
- `ouraring`: the crate docs' Stability section, the `webhook` module docs
  and both READMEs say in the same words that webhooks are implemented from
  Oura's spec 1.43, have never been called against the production API, and
  are corrected under the model-correction policy. No code change.
- `ouraring-cli`: `sync`, `list`, `get` and `raw` keep every number exactly
  as Oura spelled it (`1.10`, `1e3`, `-0.0`, integers beyond 64 bits, floats
  with 17 significant digits). 0.3 wrote them as serde_json's `Value` spells
  them, so `1.10` became `1.1`, `1e3` became `1000.0`, and a long float
  could change in its last digit. Object keys are still sorted and lines
  compact, so for any other document the output is byte for byte what 0.3
  wrote. The README's `sync` contract now promises exact values.
- `ouraring-cli`: files written by 0.3 stay valid. A refetched document
  whose stored number spelling differs from Oura's is replaced by Oura's
  spelling once (counted as updated); a document whose spelling agrees
  causes no rewrite, and lines that are not refetched are not touched.
  `sync --full --since <first day>` corrects every stored line.
- `ouraring`: `oauth::parse_redirect` also accepts a redirect copied
  without its start up to and including `code=` (`<code>&state=...`), as
  copying from the address bar can produce; a real login with the sibling
  tool `withings` failed on such a paste. Only a first item without `=` is
  taken as the code, and only when there is no `code` parameter; the
  `state` is still checked first. Such input was an
  `Error::InvalidArgument` before. A repeated-parameter error now names the
  parameter only when it is a known one (`code`, `state`, `error`,
  `error_description`, `iss`), so a pasted code is never echoed.
- `ouraring-cli`: `login --manual` accepts that partial paste too.

## [0.3.0] - 2026-12-06

Fixes from an independent review of the 0.2.0 API before 1.0.

### Migrating from 0.2

- Date ranges need both ends. `list(a..)`, `list(..=b)`, `list(..b)` and
  `list(..)` no longer compile: write the range you mean, for instance
  `list(today.checked_sub(6.days())?..=today)` for the last 7 days, with
  `today` in the user's time zone. `DateRange::new(Bound, Bound)` becomes
  `DateRange::new(start, end)` (half-open, like `DateTimeRange::new`) or
  `DateRange::from(start..=end)`; `DateRange::default()` is gone.
- Patterns on `DecodeReason::InvalidType { expected, found }`,
  `InvalidValue { .. }` and `Syntax { line, column }` need a trailing `..`;
  building these variants (in a test, say) is no longer possible.

### Added

- `ouraring`: a "Stability" section in the crate docs and README. The crate
  follows semver for its own API, with one stated exception: when Oura's API
  changes or real data shows a model disagrees with it, the model is
  corrected in a minor release even where a field's type changes, and such
  changes are listed under a "Model corrections" heading. The section also
  says what the models have been checked against.
- `ouraring-cli`: the README's `sync` section states what readers of the
  `--out` directory can rely on (the file table, one JSON document per line,
  the sort order, atomic replacement), that new endpoints add new files or
  directories, and that names starting with a dot belong to `ouraring` (the
  lock, temporary files, and possibly state files in a later version) and
  must be ignored.

### Changed

- `ouraring` (breaking): `DateRange` is closed, like `DateTimeRange`. It
  converts from `Range<Date>` and `RangeInclusive<Date>` only;
  `From<RangeFrom<Date>>`, `From<RangeTo<Date>>`,
  `From<RangeToInclusive<Date>>`, `From<RangeFull>`,
  `From<(Bound<Date>, Bound<Date>)>` and `Default` are removed, and
  `DateRange::new(start: Date, end: Date)` builds `start..end`. An open side
  sent no parameter, so Oura's default filled it in (the day before
  `end_date` for a missing `start_date`; "today", which some endpoints leave
  out, for a missing `end_date`): in the sandbox `list(..=d)` returned one
  document and `list(d..)` missed today, although the docs promised Rust's
  range semantics. Open ends may come back once their meaning is defined;
  `DateRange` is still read through `RangeBounds` only, so code should not
  assume `start_bound()` / `end_bound()` are never `Unbounded`.
- `ouraring-cli`: `list` without `--since` covers exactly 7 days, today
  (or `--until`) included: `--since` now defaults to 6 days before
  `--until`. It was 7 days before, so the "last 7 days" of the README were
  8 days.
- `ouraring` (breaking): the struct variants `DecodeReason::InvalidType`,
  `InvalidValue` and `Syntax` are `#[non_exhaustive]`, like every `Error`
  variant, so fields can be added in a minor release. Other crates can no
  longer build them; patterns need `..`.

### Fixed

- `ouraring`: `oauth::parse_redirect` checks `state` before the `error`
  parameter. A redirect with `error` and a missing or wrong `state` is now
  `Error::StateMismatch`, no longer `Error::OAuth`: RFC 6749 §10.12 applies
  the state check to error redirects too, so a forged
  `?error=access_denied` could otherwise pass for the user declining. The
  order of the checks is documented. `ouraring login` inherits the fix.
- `ouraring`: `ParseOffsetDateTimeError`'s message no longer includes jiff's
  parser message, which could quote a character of the input ("expected 0-9
  but got Q") although the docs promised the input is not included. The
  message is now one of five fixed texts plus the input's length in bytes.

- `ouraring`: `webhook::Subscription::expiration_time` also accepts a
  date-time without a UTC offset (`2027-01-01T00:00:00.000000`) and takes it
  as UTC. Oura's spec says only `format: date-time`, and such a value made
  `Admin::create` fail with `Error::Decode` after the subscription had been
  created. The field stays a `jiff::Timestamp` and serializes as before. The
  `webhook` module docs now list which claims come from the spec only (status
  codes, 403 for an unknown ID, the `expiration_time` format, the event
  requests): no subscription has been made against production yet.

## [0.2.0] - 2026-12-06

The first release of the command-line tool `ouraring-cli`, and a library
release after checking every endpoint against one real account's data
(2026-12-06; one ring generation, about a year of data). Every document
decoded into its model; `rest_mode_period` and `session` had no documents, so
those two are checked against the spec and the sandbox only. The checks
showed that Oura's date bounds differ between endpoints, that two scopes are
missing from the spec, and that a missing scope is answered with HTTP 401; the
breaking changes below follow from that.

### Migrating from 0.1

- `Collection::list(range)` now returns exactly the documents whose day is in
  `range`, as Rust ranges mean it. If you ended a range a day late to make up
  for the sandbox leaving out the `end_date` day (`a..=b_plus_one`, as the
  0.1.0 docs suggested), write the range you mean: `a..=b`.
- `DateRange::new(Some(a), Some(b))` becomes `DateRange::from(a..=b)` or
  `DateRange::new(Bound::Included(a), Bound::Included(b))`; `None` becomes
  `Bound::Unbounded`. `DateRange::start()` / `end()` are gone: use
  `RangeBounds::start_bound()` / `end_bound()` (`use std::ops::RangeBounds`).
- `DateTimeRange::start()` / `end()` are gone: match on
  `RangeBounds::start_bound()` / `end_bound()` (today the start is always
  `Included` and the end `Included` or `Excluded`), or use `contains()`.
  `DateTimeRange::windows` shows how to build a `Raw::list` query from them.
- `Series::list(a..b)` no longer yields a sample at `b`; use `a..=b` to
  include it. A sample on the boundary of two 30-day windows is yielded once.
- `DateTimeRange::windows` no longer returns windows that share their
  boundary as an included instant. If you list a series through `Raw::list`
  window by window, keep the samples for which `window.contains(&timestamp)`
  holds, or a boundary sample appears twice.
- A 401 that names a missing scope is `Error::InsufficientScope`, no longer
  `Error::Unauthorized`; match it to tell the user to log in again granting
  the scope.
- `Scope::ALL` has two more scopes, so a login that asks for it shows them on
  Oura's consent screen.

### Added

- `ouraring-cli`: the first release of the `ouraring` command.
  - `login`: OAuth login with PKCE, receiving the redirect on 127.0.0.1 (or
    pasted with `--manual`, which needs no local port); `--scopes` (a scope
    name the CLI does not know is requested as it is, with a warning),
    `--port`, `--timeout`. `login --help` says the redirect port (8765 by
    default) must be free.
  - `logout`: revokes the login and deletes the stored tokens, even when Oura
    cannot be reached.
  - `list <endpoint> [--since DATE] [--until DATE]`: JSON Lines with every
    field Oura sent. Daily collections print the documents of the days
    `--since` to `--until`, both included, on every endpoint (the request
    asks for one more day on each side and leaves out the others; a document
    without a day is printed). Time series cover whole local days in 30-day
    windows and print a sample on a window boundary once.
  - `get <endpoint> <id>` and `raw <path> [key=value ...]`: one JSON document.
  - `sync --out DIR [--since DATE] [--endpoints ...] [--full] [--quiet]`: an
    incremental local copy as JSON Lines for other tools to read. One file
    per daily collection and for `ring_configuration` (one line per `id`,
    sorted by day then `id`), one file per UTC day for `heartrate` and
    `ring_battery_level`; directories 0700, files 0600. Later runs refetch
    the last 7 days (series: 2) and merge; `--since` backfills, `--full`
    refetches from `--since`. Atomic file replacement, an exclusive run lock,
    per-endpoint failures (a missing scope among them) that leave the
    endpoint's files untouched, and a stop on the rate limit or a rejected
    login. `personal_info` is never synced.
  - `--sandbox` for Oura's fake-data sandbox.
  - Credentials from `OURA_CLIENT_ID` / `OURA_CLIENT_SECRET` /
    `OURA_REDIRECT_URI` or `~/.config/ouraring/client.env`; tokens in
    `tokens.json` beside it, refreshed automatically.
  - A hidden maintainer command, `verify`, that checks the typed models
    against an account's real responses and prints a shareable report
    without any response value.
- `ouraring`: `Scope::Stress` (`stress`) and `Scope::RingConfiguration`
  (`ring_configuration`), both in `Scope::ALL`. Spec 1.43 does not list them,
  but the production API requires them for `daily_resilience` and for
  `ring_configuration` / `ring_battery_level`.
- `ouraring`: `Error::InsufficientScope { scope: Option<oauth::Scope>, detail }`
  (`status()` 401). Oura answers a token without the needed scope with HTTP
  401 "Token is not authorized access <scope> scope.", which 0.1.0 reported as
  `Unauthorized` after renewing the token for nothing (spending a single-use
  refresh token). Such a 401 (a `detail` beginning "Token is not authorized"
  that also mentions a scope) is now neither renewed nor retried, and its
  message says to log in again granting the scope. Any other 401 is renewed
  as before.
- `ouraring`: `DateRange` implements `RangeBounds<Date>` and converts from
  `Range<Date>`, `RangeTo<Date>` and `(Bound<Date>, Bound<Date>)` as well.
- `ouraring`: `DateTimeRange` supports `a..=b` (`From<RangeInclusive<Timestamp>>`)
  and implements `RangeBounds<Timestamp>`.
- `ouraring`: usage examples on `Collection::list`, `Series::list`, `Pages`
  and `DateTimeRange::windows` (listing a series through `Raw::list`).
- `ouraring`: the sealed `Document` trait has `DAY_FIELD` and
  `fn day(&self) -> Date`, and `EndpointInfo` has
  `day_field: Option<&'static str>`: the field `Collection::list` filters on
  (`day`, or `start_day` for `enhanced_tag` and `rest_mode_period`). The
  sealed `Sample` trait has `fn timestamp(&self) -> Timestamp`, which
  `Series::list` filters on.

### Changed

- `ouraring` (breaking): `Collection::list(range)` returns exactly the
  documents whose day is in `range`, with Rust's range semantics (`a..=b`
  includes `b`, `a..b` does not). 0.1.0 sent the bounds as `start_date` /
  `end_date` unchanged, which production treats differently per endpoint
  (most include both days; others, `daily_activity` and `sleep` among them,
  leave out the first or the last) and the sandbox treats as excluding
  `end_date`. The request now covers one more day on each bounded side and
  the documents outside the range are dropped, so a page can be empty while
  more follow. An empty range sends no request; a bound at `Date::MIN` /
  `Date::MAX` is `Error::InvalidArgument`. `Raw` is unchanged.
- `ouraring` (breaking): `DateRange` holds `Bound`s;
  `DateRange::new(start: Bound<Date>, end: Bound<Date>)` replaces
  `new(Option<Date>, Option<Date>)`, and `start()` / `end()` give way to
  `start_bound()` / `end_bound()`.
- `ouraring` (breaking): `DateTimeRange` is read through `RangeBounds`
  (`start_bound()`, `end_bound()`, `contains()`) only, like `DateRange`;
  `start()` and `end()` are removed. Both ends are still required, but open
  ends may be accepted later, which accessors returning a `Timestamp` would
  have ruled out.
- `ouraring` (breaking): `Series::list(range)` yields the samples whose
  instant is in `range`, each once. Production includes both
  `start_datetime` and `end_datetime`, so 0.1.0 yielded a sample on the
  instant two 30-day windows share twice, and a sample at `end` of `a..end`.
  `DateTimeRange::windows` now partitions the range (`[a, b)`, ..., the last
  ending as the range does) and each window keeps only its own samples, so a
  page can be empty while more follow. The end of an `a..=b` range is
  requested one second late.
- `ouraring`: `Scope::ALL` also holds `Scope::Stress` and
  `Scope::RingConfiguration`, so a login that asks for `ALL` (and
  `ouraring login` without `--scopes`) can read every endpoint.
- `ouraring`: the docs of `HeartRate::timestamp_unix` and
  `RingBatteryLevel::timestamp_unix` say Oura omits them (production: none of
  one account's 241,059 heart rate samples had it), so they stay optional;
  `HeartRate` and `RingBatteryLevel` say that the `producer_timestamp` Oura
  sends outside the spec is in `extra()`.
- `ouraring`: the crate docs and README state what was verified against real
  data and what was not, instead of the 0.1 limitations.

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

[Unreleased]: https://github.com/yoshiori/oura-rs/compare/v0.4.0...HEAD
[0.4.0]: https://github.com/yoshiori/oura-rs/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/yoshiori/oura-rs/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/yoshiori/oura-rs/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/yoshiori/oura-rs/releases/tag/v0.1.0
