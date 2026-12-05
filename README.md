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

The library API does not exist yet. This sketch shows the intended shape and will change:

```rust,ignore
use ouraring::Client;

let client = Client::new(token_source);
let mut pages = client.daily_sleep().list(start_date..=end_date);
while let Some(day) = pages.next().await? {
    println!("{} {:?}", day.day, day.score);
}
let me = client.personal_info().await?;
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
