# oura-rs

A typed Rust client for the [Oura Ring API v2](https://cloud.ouraring.com/v2/docs),
plus a small command-line tool built on it.

This is an unofficial project and is not affiliated with Oura Health Oy.

## Status

[![crates.io](https://img.shields.io/crates/v/ouraring.svg)](https://crates.io/crates/ouraring)
[![docs.rs](https://docs.rs/ouraring/badge.svg)](https://docs.rs/ouraring)

Releases of the library go to crates.io as `ouraring`, starting with 0.1.0;
the badges show the latest published version. 0.x: the API may change before 1.0,
and the models were checked against Oura's OpenAPI spec 1.43 and its sandbox,
not yet against production data. See the
[known limitations](crates/ouraring#known-limitations-of-01).
The command-line tool `ouraring-cli` is not published yet.

## Crates

| Crate | Kind | Description |
|---|---|---|
| [`ouraring`](crates/ouraring) | library | Typed async client for the Oura Ring API v2 |
| [`ouraring-cli`](crates/ouraring-cli) | binary (`ouraring`) | Command-line client for the Oura Ring API v2 |

## Command-line tool

```sh
cargo install --git https://github.com/yoshiori/oura-rs ouraring-cli   # not on crates.io yet
ouraring --sandbox list daily_sleep   # Oura's fake-data sandbox, no account needed
```

For your own data:

1. Register an application at <https://cloud.ouraring.com/oauth/applications>
   with the redirect URI `http://localhost:8765/callback` (or another
   `http://localhost:<port>/<path>` URI; it must match exactly).
2. Write its credentials to `~/.config/ouraring/client.env` (or
   `$XDG_CONFIG_HOME/ouraring/client.env`) and `chmod 600` it. Environment
   variables of the same names take precedence.

   ```sh
   OURA_CLIENT_ID=your-client-id
   OURA_CLIENT_SECRET=your-client-secret
   # Only if you registered a different redirect URI:
   OURA_REDIRECT_URI=http://localhost:8765/callback
   ```
3. Log in once; the tokens go to `~/.config/ouraring/tokens.json` (mode 0600)
   and are refreshed automatically.

```sh
ouraring login                  # browser login, redirect received on 127.0.0.1:8765
ouraring login --manual         # paste the redirect instead (containers, SSH)
ouraring list daily_sleep --since 2026-11-01 --until 2026-11-07
ouraring list heartrate --since 2026-11-01            # whole local days, 30-day windows
ouraring get daily_sleep 8f9a5221-639e-4a85-81cb-4065ef23f979
ouraring raw /v2/usercollection/daily_sleep start_date=2026-11-01
ouraring logout                 # revoke at Oura and delete tokens.json
ouraring sync --out ~/oura --since 2026-01-01   # local copy as JSON Lines
ouraring sync --out ~/oura --quiet              # later: only what is new
```

`sync` keeps a local copy for other tools to read: `<out>/<endpoint>.jsonl`
for the daily collections and `ring_configuration` (one document per line,
one line per `id`), `<out>/heartrate/YYYY-MM-DD.jsonl` and
`<out>/ring_battery_level/YYYY-MM-DD.jsonl` per UTC day. Later runs refetch
the last 7 days (series: 2 days) and merge. Files are replaced atomically,
runs are locked against each other, and `personal_info` is never written.
See [`crates/ouraring-cli`](crates/ouraring-cli#sync) for the details and a
systemd timer.

Output contract: `list` prints JSON Lines on stdout (one compact JSON document
per line, with every field Oura sent); `get` and `raw` print one JSON document.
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

    // Sent as start_date / end_date unchanged. Oura's sandbox excludes the
    // end_date day (production is unverified), so this ends a day late to
    // cover 1 to 7 November either way.
    let mut days = client.daily_sleep().list(date(2026, 11, 1)..=date(2026, 11, 8));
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
