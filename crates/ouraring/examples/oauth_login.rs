//! Logs in to Oura with OAuth2, saves the tokens, and lists recent daily
//! sleep through a refreshing token source.
//!
//! ```sh
//! export OURA_CLIENT_ID=... OURA_CLIENT_SECRET=... OURA_REDIRECT_URI=http://localhost:8080/callback
//! cargo run -p ouraring --example oauth_login -- ~/.config/ouraring-example/tokens.json
//! ```
//!
//! Open the printed URL, approve access, then paste the URL the browser was
//! redirected to (the page itself may fail to load; only its address
//! matters). Tokens are written to the given file and never printed.

use std::io::{self, BufRead as _, Write as _};
use std::path::PathBuf;

use ouraring::jiff::{Timestamp, tz::TimeZone};
use ouraring::oauth::{
    App, FileTokenStore, RefreshingTokenSource, Scope, TokenStore, parse_redirect,
};
use ouraring::{Client, ClientSecret};

const USER_AGENT: &str = concat!("ouraring-example/", env!("CARGO_PKG_VERSION"));

fn env(name: &str) -> Result<String, Box<dyn std::error::Error>> {
    std::env::var(name).map_err(|_| format!("set {name} (see the top of this example)").into())
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let token_file: PathBuf = std::env::args_os()
        .nth(1)
        .ok_or("pass the token file to create as the first argument")?
        .into();
    let app = App::new(
        env("OURA_CLIENT_ID")?,
        ClientSecret::new(env("OURA_CLIENT_SECRET")?),
        env("OURA_REDIRECT_URI")?,
    )
    .with_user_agent(USER_AGENT);

    let login = app.authorize(&[Scope::Daily])?;
    println!(
        "Open this URL in a browser and approve access:\n\n{}\n",
        login.url()
    );
    print!("Paste the URL you were redirected to: ");
    io::stdout().flush()?;
    let mut redirect = String::new();
    io::stdin().lock().read_line(&mut redirect)?;

    let code = parse_redirect(&redirect, login.state())?;
    let tokens = app.exchange_code(&code, login.pkce_verifier()).await?;
    let store = FileTokenStore::new(&token_file);
    store.save(&tokens).await?;
    println!("Saved the tokens to {}", token_file.display());

    let client = Client::builder()
        .token_source(RefreshingTokenSource::new(app, store))
        .user_agent(USER_AGENT)
        .build()?;
    let today = TimeZone::UTC.to_datetime(Timestamp::now()).date();
    let yesterday = today.yesterday()?;
    // The range is sent as start_date / end_date unchanged. Oura's sandbox
    // excludes the end_date day and production is unverified, so ending at
    // today includes yesterday either way (and today too, if Oura has it).
    let days = client.daily_sleep().list(yesterday..=today).all().await?;
    if days.is_empty() {
        println!("No daily sleep since {yesterday} (UTC) yet.");
    }
    for day in days {
        println!("{}: sleep score {:?}", day.day, day.score);
    }
    Ok(())
}
