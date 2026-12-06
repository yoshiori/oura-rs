# oura-rs

A typed Rust client for the [Oura Ring API v2](https://cloud.ouraring.com/v2/docs),
plus a small command-line tool built on it.

This is an unofficial project and is not affiliated with Oura Health Oy.

## Status

[![crates.io](https://img.shields.io/crates/v/ouraring.svg)](https://crates.io/crates/ouraring)
[![docs.rs](https://docs.rs/ouraring/badge.svg)](https://docs.rs/ouraring)

Both crates are released on crates.io: the library as `ouraring` and, since
0.2.0, the command-line tool as `ouraring-cli`. 0.x: the API may change before
1.0. The models follow Oura's OpenAPI spec 1.43 and were checked against its
sandbox and, on 2026-12-06, against one real account's year of data; see the
[stability policy](crates/ouraring#stability) and the
[known limitations](crates/ouraring#known-limitations).

## Crates

| Crate | Kind | Description |
|---|---|---|
| [`ouraring`](crates/ouraring) | library | Typed async client for the Oura Ring API v2 |
| [`ouraring-cli`](crates/ouraring-cli) | binary (`ouraring`) | Command-line client for the Oura Ring API v2 |

## Command-line tool

```sh
cargo install ouraring-cli
ouraring --sandbox list daily_sleep   # Oura's fake-data sandbox, no account needed
```

For your own data, register an Oura application with the redirect URI
`http://localhost:8765/callback`, put its client ID and secret in
`~/.config/ouraring/client.env`, and run `ouraring login` once;
[`crates/ouraring-cli`](crates/ouraring-cli#setup-for-your-own-data) walks
through it. Then:

```sh
ouraring list daily_sleep --since 2026-11-01 --until 2026-11-07
ouraring list heartrate --since 2026-11-01            # whole local days, 30-day windows
ouraring get daily_sleep 8f9a5221-639e-4a85-81cb-4065ef23f979
ouraring raw /v2/usercollection/daily_sleep start_date=2026-11-01
ouraring sync --out ~/oura --since 2026-01-01   # local copy as JSON Lines
ouraring sync --out ~/oura --quiet              # later: only what is new
ouraring logout                 # revoke at Oura and delete tokens.json
```

`list` prints JSON Lines on stdout (one compact JSON document per line, with
every field Oura sent); `get` and `raw` print one JSON document; `sync`
writes files for other tools to read and never writes `personal_info`.
Everything else goes to stderr. Exit status is 0 on success, 1 on failure and
2 on invalid arguments. See [`crates/ouraring-cli`](crates/ouraring-cli) and
`ouraring --help` for every option.

## Library usage

See [`crates/ouraring`](crates/ouraring) and the
[API documentation](https://docs.rs/ouraring). Requests need a Tokio 1.x
runtime with IO and time enabled.

```rust,no_run
use ouraring::Client;
use ouraring::jiff::{Timestamp, civil::date};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Oura's sandbox serves fake data and needs no token.
    let client = Client::sandbox();
    // For real data: Client::builder().access_token(token).user_agent("my-app/1.0").build()?

    // The documents of 1 to 7 November, both included.
    let mut days = client.daily_sleep().list(date(2026, 11, 1)..=date(2026, 11, 7));
    while let Some(day) = days.next().await? {
        println!("{} {:?}", day.day, day.score);
    }

    let start: Timestamp = "2026-11-01T00:00:00Z".parse()?;
    let end: Timestamp = "2026-12-01T00:00:00Z".parse()?;
    let samples = client.heartrate().list(start..end).all().await?;
    println!("{} heart rate samples", samples.len());

    let body = client
        .raw()
        .get("/v2/sandbox/usercollection/daily_sleep", &[("start_date", "2026-11-01")])
        .await?;
    println!("{body}");
    Ok(())
}
```

## Authentication

Real data needs an OAuth2 login. Register an application at
<https://cloud.ouraring.com/oauth/applications>, then use `ouraring::oauth`:
`App::authorize` gives the login URL, `parse_redirect` and `App::exchange_code`
turn the redirect into tokens, a `FileTokenStore` keeps them (mode 0600), and a
`RefreshingTokenSource` hands them to the `Client` and refreshes them. Oura's
refresh tokens are single-use, so new tokens are always saved before use, and
processes sharing a token file refresh one at a time. See the module
documentation and `crates/ouraring/examples/oauth_login.rs`:

```sh
export OURA_CLIENT_ID=... OURA_CLIENT_SECRET=... OURA_REDIRECT_URI=http://localhost:8080/callback
cargo run -p ouraring --example oauth_login -- ~/.config/ouraring-example/tokens.json
```

## Webhooks

Oura recommends webhooks over polling. Subscriptions belong to the OAuth
application, so `ouraring::webhook::Admin` authenticates with the client ID and
secret instead of a user token:

```rust,no_run
use ouraring::ClientSecret;
use ouraring::webhook::{Admin, CreateSubscription, DataType, Operation};

async fn subscribe(client_id: &str, client_secret: ClientSecret) -> ouraring::Result<()> {
    let admin = Admin::new(client_id, client_secret).with_user_agent("my-app/1.0");
    let subscription = admin
        .create(&CreateSubscription::new(
            "https://example.com/oura-webhook",
            "a-long-random-verification-token",
            Operation::Update,
            DataType::DailySleep,
        ))
        .await?;
    admin.renew(&subscription.id).await?; // before `expiration_time`
    Ok(())
}
```

`list`, `get`, `update` and `delete` work the same way. Your server has to
answer Oura's verification request (`webhook::challenge_response` builds the
answer); the module documentation describes the event requests it then receives.
Webhooks are implemented from Oura's spec 1.43 and have never been called
against the production API; the module documentation lists what is
unverified, and corrections follow the model-correction policy (see the
crate's Stability section).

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
