# ouraring

[![crates.io](https://img.shields.io/crates/v/ouraring.svg)](https://crates.io/crates/ouraring)
[![docs.rs](https://docs.rs/ouraring/badge.svg)](https://docs.rs/ouraring)

Typed async Rust client for the [Oura Ring API v2](https://cloud.ouraring.com/v2/docs).

This is an unofficial project and is not affiliated with Oura Health Oy.

**Status:** 0.x: the API may change before 1.0. The models follow Oura's
OpenAPI spec 1.43 and were checked against its sandbox and one real account's
data (see [Known limitations](#known-limitations)). For a command-line tool
built on this crate, see [`ouraring-cli`](https://crates.io/crates/ouraring-cli).

## Install

```sh
cargo add ouraring
cargo add tokio --features macros,rt-multi-thread
```

## Example

Oura's sandbox serves fake data and needs no account:

```rust,no_run
use ouraring::{Client, jiff::civil::date};

#[tokio::main]
async fn main() -> ouraring::Result<()> {
    let client = Client::sandbox();
    // The documents of 1 to 7 November, both included.
    let mut days = client.daily_sleep().list(date(2026, 11, 1)..=date(2026, 11, 7));
    while let Some(day) = days.next().await? {
        println!("{} {:?}", day.day, day.score);
    }
    Ok(())
}
```

For your own data, log in with OAuth2 and pass the tokens to the client: see
the [`oauth` module](https://docs.rs/ouraring/latest/ouraring/oauth/).

## Features

- A typed method for every `/v2/usercollection` endpoint of the spec (sleep,
  activity, readiness, heart rate, workouts, ...), and untyped `raw` access to
  any path.
- Lists are fetched lazily and follow Oura's `next_token`; datetime series are
  split into the 30-day windows Oura accepts.
- Tolerant models: unknown fields are kept, unknown enum values become `Unknown`.
- OAuth2 login (PKCE), a token file (mode 0600) and token refresh that is safe
  across processes, since Oura's refresh tokens are single-use.
- Webhook subscription management (`webhook::Admin`), not yet verified against
  production (see Stability).
- One token renewal on HTTP 401, `Retry-After` handling on HTTP 429, and errors
  that say what to do.

## Date ranges

Ranges mean what Rust ranges mean. `list(a..=b)` returns the documents whose
day is `a` to `b`, and `list(a..b)` leaves out day `b`. Oura's own
`start_date` / `end_date` differ between endpoints (most include both days,
some leave out the first or the last, the sandbox leaves out the `end_date`
day), so the client asks for one more day on each side and keeps the documents
of the range. Time series (`heartrate().list(start..end)`) yield each sample
of the range once, also on the boundaries of the 30-day windows. `raw()` sends
dates unchanged.

Both ends are required: an open range (`..`, `a..`, `..=b`) does not compile,
because Oura would fill the missing bound with a default of its own. For "the
last 7 days", compute the start from a `today` in the user's time zone:
`list(today.checked_sub(6.days())?..=today)`.

## Stability

This crate follows [Semantic Versioning](https://semver.org) for its own API:
`Client`, `ClientBuilder` and the handles (`Collection`, `Series`, `Listing`,
`Raw`, `Pages`), the ranges (`DateRange`, `DateTimeRange`), `Error` and the
types it carries, `TokenSource`, `RetryPolicy`, `OffsetDateTime`, `ENDPOINTS`
(which grows when an endpoint is added), the `oauth` module, and
`webhook::Admin` with its request types. Before 1.0, a 0.x minor release may
break them, as Cargo allows; every break is listed in the CHANGELOG with
migration notes. Error messages (`Display`) are not part of the API: branch on
variants and fields.

There is one exception, and it is part of the promise. The response models
(`models`, `webhook::Subscription`) mirror Oura's API, which this crate does
not control and whose published spec has disagreed with real responses
before. When Oura's API changes, or real data shows that a model disagrees
with it (a required field that can be null or absent, an integer field that
holds fractions, a value of a new shape), the model is corrected in a minor
release, even where that changes a field's type (`T` to `Option<T>`, `i64` to
`f64`). The alternative would be an `Error::Decode` that no user of this crate
can fix. Such changes are listed under a "Model corrections" heading in the
CHANGELOG. New fields and enum variants are not breaking at all: models are
`#[non_exhaustive]`, and their enums have an `Unknown` variant.

Until a correction is released, the escape hatches are `extra()` (fields a
model does not know), the `Unknown` variant of each enum (values it does not
know), and `Client::raw()` (any response as JSON, or decoded into your own
type with `get_as` / `list_as`).

What the models have been checked against: Oura's OpenAPI spec 1.43, its
sandbox, and on 2026-12-06 one real account (one ring generation, about a year
of data), where every document of every endpoint decoded, with no unknown
field or enum value besides a `producer_timestamp` on heart rate and ring
battery samples, which is kept in `extra()`. That account had no
`rest_mode_period` and no `session` documents, so `RestModePeriod` and
`Session` are checked against the spec and the sandbox only. Other accounts,
rings or features may send what that account did not.

Webhooks (`webhook`) are implemented from Oura's spec 1.43 and have never been
called against the production API: the requests, the status codes and
`webhook::Subscription` are unverified. Corrections follow the
model-correction policy above.

## Known limitations

- A response that disagrees with a model fails with `Error::Decode`; see
  [Stability](#stability) for what the models were checked against and how
  corrections are released.
- Production needs two scopes that spec 1.43 does not list: `stress` (for
  `daily_resilience`) and `ring_configuration` (for `ring_configuration` and
  `ring_battery_level`). Both are in `Scope::ALL`.
- Oura's sandbox answers every get-by-ID with HTTP 500 and has no
  `personal_info`.

## Requirements

- A Tokio 1.x runtime with IO and time enabled. Requests made outside one panic.
- Rust 1.89 or later (checked in CI). The MSRV may be raised in a minor release.
- HTTPS comes from the default `rustls` feature. With `default-features = false`
  and no TLS feature, only plain-`http` base URLs work; see "Features" in the
  crate documentation.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option.
