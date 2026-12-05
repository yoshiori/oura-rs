# oura-rs

A typed Rust client for the [Oura Ring API v2](https://cloud.ouraring.com/v2/docs),
plus a small command-line tool built on it.

This is an unofficial project and is not affiliated with Oura Health Oy.

## Status

Work in progress, not yet published on crates.io.

## Crates

| Crate | Kind | Description |
|---|---|---|
| [`ouraring`](crates/ouraring) | library | Typed async client for the Oura Ring API v2 |
| [`ouraring-cli`](crates/ouraring-cli) | binary (`ouraring`) | Command-line client for the Oura Ring API v2 |

## Planned usage

Not published yet; the API may still change before 1.0. Only `daily_sleep`,
`heartrate` and untyped `raw` access exist so far.

```rust,ignore
use jiff::civil::date;
use ouraring::Client;

// Oura's sandbox serves fake data and needs no token.
let client = Client::sandbox();
// For real data: Client::builder().access_token(token).user_agent("my-app/1.0").build()?

let mut days = client.daily_sleep().list(date(2026, 11, 1)..=date(2026, 11, 7));
while let Some(day) = days.next().await? {
    println!("{} {:?}", day.day, day.score);
}

let start = "2026-11-01T00:00:00Z".parse()?;
let end = "2026-12-01T00:00:00Z".parse()?;
let samples = client.heartrate().list(start..end).all().await?;

let body = client
    .raw()
    .get("/v2/sandbox/usercollection/daily_sleep", &[("start_date", "2026-11-01")])
    .await?;
```

## Building and testing

```sh
cargo build --workspace
cargo test --workspace --all-features
```

## Minimum supported Rust version

The MSRV is Rust 1.89. It is checked in CI. The MSRV may be raised in a minor release.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or <https://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or <https://opensource.org/licenses/MIT>)

at your option.

### Contribution

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in the work by you, as defined in the Apache-2.0 license, shall be
dual licensed as above, without any additional terms or conditions.
