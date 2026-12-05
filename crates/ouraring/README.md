# ouraring

[![crates.io](https://img.shields.io/crates/v/ouraring.svg)](https://crates.io/crates/ouraring)
[![docs.rs](https://docs.rs/ouraring/badge.svg)](https://docs.rs/ouraring)

Typed async Rust client for the [Oura Ring API v2](https://cloud.ouraring.com/v2/docs).

This is an unofficial project and is not affiliated with Oura Health Oy.

**Status:** 0.x: the API may change before 1.0. The models were checked against
Oura's OpenAPI spec 1.43 and its sandbox, not yet against production data.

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
    // Sent as start_date=2026-11-01 and end_date=2026-11-08. The sandbox
    // leaves out the end_date day, so ending a day late covers 1 to 7 November
    // whichever way Oura treats it (see "Known limitations").
    let mut days = client.daily_sleep().list(date(2026, 11, 1)..=date(2026, 11, 8));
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
- Webhook subscription management (`webhook::Admin`).
- One token renewal on HTTP 401, `Retry-After` handling on HTTP 429, and errors
  that say what to do.

## Known limitations of 0.1

- Date ranges: `list(a..=b)` sends `start_date=a` and `end_date=b` unchanged.
  Oura's sandbox excludes the `end_date` day; production behaviour is not yet
  verified, and this conversion may change before 1.0.
- The models are not yet verified against production data. A response that
  disagrees with the spec fails with `Error::Decode`; `Client::raw()` is the
  workaround.

## Requirements

- A Tokio 1.x runtime with IO and time enabled. Requests made outside one panic.
- Rust 1.89 or later (checked in CI). The MSRV may be raised in a minor release.
- HTTPS comes from the default `rustls` feature. With `default-features = false`
  and no TLS feature, only plain-`http` base URLs work; see "Features" in the
  crate documentation.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option.
